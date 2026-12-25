//! La partie : le joueur écrit ce que fait son personnage ; le MJ (le modèle qualifié par le banc) appelle le
//! moteur et raconte. Chaque jet s'affiche avant la narration : le joueur voit toujours ce que disent les dés.
//! Commandes : « etat » pour la fiche, « inventaire », « carte », « monde », « pistes », et « quitter » pour finir
//! la session.
//!
//! Tout ce qui concerne la campagne (sauvegarde, mémoire, fiche du combat en cours) est rangé dans son dossier. Au
//! lancement suivant, la campagne reprend là où on l'a laissée. Une nouvelle campagne crée son univers (adapté au
//! cadre par le LLM), le personnage du joueur (créé sur place, ou un personnage prêt), et son amorce.
//!
//! Porté de `aria/jeu.py` (0.3). Le jeu parle par la [`Console`] ; quand le joueur arrête la partie, la console rend
//! [`Interrompu`] : le jeu sauvegarde alors la partie, et le serveur du MJ est arrêté en sortant de [`lancer`]. Le
//! dossier des données et les emplacements du serveur et des modèles sont donnés par l'appelant ([`Emplacements`]).
//! Le prompt système du MJ est [`prompt_du_mj`], qu'on donne à la table et au banc.
//!
//! Du lanceur de la 0.3 (`aria/__main__.py`, le menu en console), seul ce que l'appli reprend est ici : reprendre
//! une campagne ([`reprendre`]), en créer une ([`nouvelle_campagne`]), créer un personnage prêt
//! ([`creer_un_personnage`]) et qualifier le MJ ([`qualifier_le_mj`]). Le menu lui-même est remplacé par
//! l'interface.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::Value;
use thiserror::Error;

use crate::amorce::{self, AmorcesInvalides, ErreurAmorce, PLAN_MAX};
use crate::banc::{self, Emplacements, Profil};
use crate::banc_generateur;
use crate::bibliotheque::{self, BibliothequeInvalide};
use crate::campagne::{self, Campagne, Horodatage, strip_python};
use crate::choix::OptionChoix;
use crate::combat_auto::ModeCombat;
use crate::combat_joueur::ArretDuCombat;
use crate::combat_partie::{CombatDePartie, JouerTour, ReglagesDeCombat};
use crate::compte_rendu::{decrire, decrire_monde};
use crate::console::{Console, Interrompu};
use crate::creation::EtapeInvalide;
use crate::creation_texte::{ErreurGuide, Guide, resume};
use crate::des::Des;
use crate::economie;
use crate::generateur::{self, Adaptation, Choix, ChoixInvalide, ErreurGenerateur, texte_python};
use crate::hasard::Hasard;
use crate::llm::{Discuter, Relance, Relancer, Serveur, ServeurRelance};
use crate::mj::{self, Situation};
use crate::monde::{self, Monde, MondeImpossible};
use crate::noms::{self, NomImpossible};
use crate::optimiseur::{self, CONTEXTE_CIBLE};
use crate::outils::{self, Arguments, ErreurOutil, OptionsSession, Session, VehiculeDeDepart};
use crate::personnage::{CRANS, DEBUTANT, Dict, Etat, Personnage, cran};
use crate::personnages::{self, ErreurPersonnages, Predefini};
use crate::sauvegarde::{self, Partie, SauvegardeInvalide};
use crate::table::{ArgumentsDuPrompt, OptionsTable, PromptSysteme, Table, Tour, bilan_des_coupures};
use crate::temps::{Moment, Periode};
use crate::trame::{self, Format, NomDeType, TrameImpossible};
use crate::univers::{ChoixDepart, CreationImpossible, Depart, Univers, UniversInvalide, univers_etalon};
use crate::{carte, habillages, lieux, meteo, pnj, progression, rencontres};

/// La campagne de la démo : Kaito à Néo-Tokyo.
pub const CAMPAGNE: &str = "neo-tokyo-kaito";
/// Le journal du serveur du MJ pendant une partie, dans le dossier des données.
pub const JOURNAL_SERVEUR: &str = "serveur_jeu.log";
/// Les plans d'amorce déjà piochés, à côté des campagnes.
pub const PLANS_VUS: &str = "plans_vus.json";
pub const QUITTER: [&str; 2] = ["quitter", "/quitter"];
pub const ETAT: [&str; 3] = ["etat", "état", "/etat"];
pub const INVENTAIRE: [&str; 3] = ["inventaire", "inv", "/inventaire"];
pub const CARTE: [&str; 2] = ["carte", "/carte"];
pub const MONDE: [&str; 3] = ["monde", "/monde", "nouvelles"];
pub const PISTES: [&str; 3] = ["pistes", "/pistes", "indices"];
/// Ce que le MJ sait de la scène. Le joueur, lui, ne voit que la narration. La ruelle de la démo v1 ouvre la
/// campagne ; le quartier reste, d'une session à l'autre.
pub const EMBUSCADE: &str = "Jour 1, fin d'après-midi. La pluie fait grésiller les néons. Kaito coupe par une ruelle \
                             pour rentrer à sa planque, son pistolet lourd Arasaka sous sa veste renforcée.\n\n\
                             Deux gangers l'attendent, cachés, pour le dépouiller (leur Discrétion : 45) :\n\
                             - un ganger au couteau, nerveux (combat 45, 10 PV, Couteau, dextérité 55) ;\n\
                             - un tireur, planqué derrière une voiture (combat 40, 9 PV, Pistolet lourd, \
                             dextérité 50).\n\
                             Ils ne se battent pas jusqu'à la mort : blessés ou en mauvaise posture, ils fuient ou \
                             se rendent.\n\n";
pub const QUARTIER: &str = "Dans le quartier : une vendeuse de ramen au coin de la rue (Médecine 40), Doc Mori, le \
                            charcudoc (Médecine 70), et la planque de Kaito, où il peut appeler Hana.";
/// À « quitter », le MJ range la scène en cours dans la mémoire avant la sauvegarde.
pub const FIN_DE_SESSION: &str = "[Fin de session] Le joueur s'arrête là. Si un combat est en cours, termine-le avec \
                                  fin_combat. Sinon, si la scène en cours a compté, appelle fin_scene. Mets à jour \
                                  les PNJ et les fils si besoin. Ne raconte rien.";
/// La consigne de l'épilogue d'une mort ; `{faits}` : les faits du code, écrits comme un `dict` de Python.
pub const EPILOGUE_DE_MORT: &str = "[Épilogue] Le personnage est mort : la campagne se termine ici. Écris l'épilogue \
                                    en quelques lignes, d'après ces faits, sans en changer aucun et sans appeler \
                                    d'outil : {faits}";
/// Le parcours de Kaito, gardé dans tout univers généré pour une campagne sans création de personnage.
pub const NETRUNNER: &str = "Netrunner";
/// Ce qui s'affiche pendant que le MJ joue un tour.
pub const ATTENTE: &str = "… le MJ réfléchit";
/// Quand le MJ ne dit rien.
pub const MUET: &str = "(Le MJ reste muet… Reformule ton action.)";

/// La scène d'ouverture de la démo : l'embuscade, puis le quartier.
pub fn scene() -> String {
    format!("{EMBUSCADE}{QUARTIER}")
}

// --- Les erreurs --------------------------------------------------------------------------------------------------

/// Ce qui empêche une partie de commencer ou de continuer.
#[derive(Debug, Error)]
pub enum ErreurJeu {
    /// Pas de création de personnage pour cette campagne, et pas de Netrunner pour Kaito dans son univers.
    #[error("{0}")]
    SansPersonnage(String),
    /// Le joueur a quitté la création de son personnage.
    #[error("Création abandonnée.")]
    Abandon,
    #[error(transparent)]
    Interrompu(#[from] Interrompu),
    #[error(transparent)]
    Generateur(#[from] ErreurGenerateur),
    #[error(transparent)]
    Sauvegarde(#[from] SauvegardeInvalide),
    #[error(transparent)]
    Univers(#[from] UniversInvalide),
    #[error(transparent)]
    Io(#[from] io::Error),
    /// Ce que la demande de l'appli ne permet pas (un nom de campagne pris…) : le message est dit au joueur.
    #[error("{0}")]
    Refus(String),
    /// Une règle du moteur refuse ce que le jeu lui demande (ne devrait pas arriver).
    #[error("{0}")]
    Moteur(String),
}

impl From<ChoixInvalide> for ErreurJeu {
    fn from(erreur: ChoixInvalide) -> Self {
        Self::Generateur(erreur.into())
    }
}

impl From<BibliothequeInvalide> for ErreurJeu {
    fn from(erreur: BibliothequeInvalide) -> Self {
        Self::Generateur(erreur.into())
    }
}

impl From<ErreurGuide> for ErreurJeu {
    fn from(erreur: ErreurGuide) -> Self {
        match erreur {
            ErreurGuide::Abandon => Self::Abandon,
            ErreurGuide::Interrompu(i) => Self::Interrompu(i),
            autre => Self::Moteur(autre.to_string()),
        }
    }
}

impl From<ErreurPersonnages> for ErreurJeu {
    fn from(erreur: ErreurPersonnages) -> Self {
        match erreur {
            ErreurPersonnages::Generateur(e) => Self::Generateur(e),
            ErreurPersonnages::Guide(e) => e.into(),
            ErreurPersonnages::Io(e) => Self::Io(e),
            autre => Self::Moteur(autre.to_string()),
        }
    }
}

impl From<ArretDuCombat> for ErreurJeu {
    fn from(erreur: ArretDuCombat) -> Self {
        match erreur {
            ArretDuCombat::Interrompu(i) => Self::Interrompu(i),
            autre => Self::Moteur(autre.to_string()),
        }
    }
}

macro_rules! erreur_du_moteur {
    ($($type:ty),*) => {
        $(impl From<$type> for ErreurJeu {
            fn from(erreur: $type) -> Self {
                Self::Moteur(erreur.to_string())
            }
        })*
    };
}

erreur_du_moteur!(
    ErreurOutil,
    CreationImpossible,
    MondeImpossible,
    TrameImpossible,
    NomImpossible,
    AmorcesInvalides,
    ErreurAmorce,
    EtapeInvalide
);

// --- Le prompt du MJ ---------------------------------------------------------------------------------------------

/// Le prompt système du MJ (`mj::prompt_systeme`), rempli avec ce que la table lui donne : c'est lui qu'on passe à
/// la table et au banc. Un domaine de magie du personnage que l'univers ne connaît pas (la 0.3 s'arrêtait sur un
/// `KeyError`) est laissé de côté.
pub fn prompt_du_mj(a: &ArgumentsDuPrompt<'_>) -> String {
    let situation = Situation {
        scene: a.scene,
        memoire: a.memoire,
        fil: a.fil,
        monde: a.monde,
        aleatoire: a.aleatoire,
        familles: a
            .familles
            .as_ref()
            .map(|(ouvertes, fermees)| (ouvertes.as_slice(), fermees)),
        combat_classique: a.combat_classique,
    };
    match mj::prompt_systeme(a.univers, a.personnage, &situation) {
        Ok(prompt) => prompt,
        Err(_) => {
            let mut connu = a.personnage.clone();
            connu.domaines.retain(|d| a.univers.domaine(d).is_ok());
            mj::prompt_systeme(a.univers, &connu, &situation).unwrap_or_default()
        }
    }
}

// --- La console ----------------------------------------------------------------------------------------------------

/// Relaie une console : le jeu garde la sienne, et peut habiller la carte du combat qu'il publie.
struct Relais<'c> {
    console: Rc<RefCell<dyn Console + 'c>>,
    /// L'habillage ajouté à la carte du combat (`aria.habillages`).
    habillage: Option<&'static str>,
}

/// Ajoute à une carte l'habillage du genre de la campagne : la page en a besoin pour la dessiner.
fn habiller(vue: Option<Value>, habillage: &str) -> Option<Value> {
    vue.map(|mut v| {
        if let Some(objet) = v.as_object_mut() {
            objet.insert("habillage".into(), Value::from(habillage));
        }
        v
    })
}

impl Console for Relais<'_> {
    fn entree(&mut self, invite: &str) -> Result<String, Interrompu> {
        self.console.borrow_mut().entree(invite)
    }

    fn sortie(&mut self, texte: &str) -> Result<(), Interrompu> {
        self.console.borrow_mut().sortie(texte)
    }

    fn choisir(&mut self, titre: &str, options: &[OptionChoix]) -> Result<usize, Interrompu> {
        self.console.borrow_mut().choisir(titre, options)
    }

    fn sait_choisir(&self) -> bool {
        self.console.borrow().sait_choisir()
    }

    fn poser_la_carte(&mut self, vue: Option<Value>) {
        self.console.borrow_mut().poser_la_carte(vue);
    }

    fn poser_le_combat(&mut self, vue: Option<Value>) {
        let vue = match self.habillage {
            Some(h) => habiller(vue, h),
            None => vue,
        };
        self.console.borrow_mut().poser_le_combat(vue);
    }

    fn noter(&mut self, genre: &str, bilan: &str) {
        self.console.borrow_mut().noter(genre, bilan);
    }
}

fn dire(console: &Rc<RefCell<dyn Console + '_>>, texte: &str) -> Result<(), Interrompu> {
    console.borrow_mut().sortie(texte)
}

fn demander(console: &Rc<RefCell<dyn Console + '_>>, invite: &str) -> Result<String, Interrompu> {
    console.borrow_mut().entree(invite)
}

/// La vérité d'une valeur pour Python : `None`, faux, zéro et les vides sont faux.
fn vrai(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(l)) => !l.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// `str(valeur)` de Python, pour une valeur du JSON.
fn texte(v: Option<&Value>) -> String {
    texte_python(v)
}

/// `str.capitalize()` de Python : la première lettre en majuscule, le reste en minuscules.
fn capitaliser(texte: &str) -> String {
    let mut lettres = texte.chars();
    match lettres.next() {
        Some(premiere) => premiere
            .to_uppercase()
            .chain(lettres.flat_map(char::to_lowercase))
            .collect(),
        None => String::new(),
    }
}

/// Le libellé d'une catégorie d'objets (`generateur.CATEGORIES`).
fn categorie(cle: &str) -> &str {
    generateur::CATEGORIES
        .iter()
        .find(|(c, _)| *c == cle)
        .map_or(cle, |(_, libelle)| *libelle)
}

/// Un tour du MJ : « … le MJ réfléchit », puis les lignes du moteur (jets, dégâts, monde), puis la narration. Une
/// panne du serveur ne l'arrête pas : le joueur réessaie.
fn raconter_avec<'a>(
    console: &Rc<RefCell<dyn Console + 'a>>,
    table: &mut Table<'a>,
    jouer: &mut JouerTour<'_, 'a>,
    attente: &str,
    narrer: bool,
) -> Result<(), Interrompu> {
    dire(console, &format!("\n{attente}"))?;
    let tour: Tour = match jouer(table) {
        Ok(tour) => tour,
        Err(erreur) => {
            dire(console, &format!("Le MJ n'a pas répondu ({erreur}). Réessaie."))?;
            return Ok(());
        }
    };
    for appel in &tour.appels {
        let mut lignes = decrire(&appel.outil, &appel.arguments, &appel.resultat, &table.session);
        lignes.extend(decrire_monde(&appel.outil, &appel.arguments, &appel.resultat));
        for ligne in lignes {
            dire(console, &ligne)?;
        }
    }
    if narrer {
        let narration = strip_python(&tour.narration);
        dire(
            console,
            &format!("\n{}", if narration.is_empty() { MUET } else { narration }),
        )?;
    }
    Ok(())
}

// --- La sauvegarde -------------------------------------------------------------------------------------------------

/// La partie de la session, telle qu'elle se sauvegarde : l'arme en main, l'armure, le véhicule, le monde.
fn partie_de(session: &mut Session) -> Result<Partie, ErreurJeu> {
    session.noter_les_charges()?;
    let joueur = session.joueur()?;
    let arme = joueur.arme.as_ref().map(|a| a.nom.clone());
    let armure = joueur.armure.as_ref().map(|a| a.nom.clone());
    let vehicule = session
        .vehicule
        .as_ref()
        .and_then(|v| v.vers_json().as_object().cloned());
    let monde = session
        .monde
        .as_ref()
        .and_then(|m| m.vers_json().as_object().cloned());
    // Pendant un combat à pied, la partie garde le combat et la fiche du personnage pris au début de son dernier
    // tour : la reprise ne trouve jamais une action à moitié jouée (REGLES.md 7.8)
    let photo = session
        .photo_du_combat
        .as_ref()
        .filter(|_| session.combat.is_some() && session.mode_combat == Some(ModeCombat::APied));
    let (personnage, combat) = match photo {
        Some(p) => (p.personnage.clone(), Some(p.combat.clone())),
        None => (session.personnage.borrow().clone(), None),
    };
    Ok(Partie {
        personnage,
        univers: session.univers.clone(),
        moment: session.moment,
        armes: arme.iter().cloned().collect(),
        arme_en_main: arme,
        armure,
        vehicule,
        monde,
        combat,
    })
}

/// Sauvegarde la partie dans le dossier de la campagne.
fn sauvegarder_session(session: &mut Session, campagne: &Campagne) -> Result<(), ErreurJeu> {
    let partie = partie_de(session)?;
    sauvegarde::sauvegarder(&partie, &campagne.sauvegarde())?;
    Ok(())
}

// --- Le jeu --------------------------------------------------------------------------------------------------------

/// Ce qu'un jeu reçoit à sa création, en plus du serveur, du prompt et de la console (les arguments nommés de
/// `Jeu` dans la 0.3).
#[derive(Debug, Clone)]
pub struct OptionsJeu {
    /// Le dossier des données : un personnage d'une campagne finie y rejoint les personnages prêts.
    pub donnees: PathBuf,
    pub campagne: Campagne,
    /// Le budget de réflexion du MJ.
    pub budget: Option<u32>,
    /// La taille du contexte du modèle, en jetons.
    pub contexte: i64,
    /// Les dés de la partie ; `None` : au hasard.
    pub des: Option<Des>,
    /// Pour une nouvelle campagne : l'univers à générer. Sans choix, une campagne qui n'a pas encore d'univers prend
    /// Néo-Tokyo, l'univers étalon du banc.
    pub choix: Option<Choix>,
    /// Le budget de réflexion pour créer l'univers, le personnage et l'amorce ; `None` : celui du MJ.
    pub budget_generation: Option<u32>,
    /// Le joueur crée son personnage (sinon, c'est Kaito, le Netrunner de la démo).
    pub creer: bool,
    /// Avec `creer` : ce personnage préparé à l'avance, dont le métier est gardé dans l'univers.
    pub predefini: Option<Predefini>,
    pub reglages_combat: ReglagesDeCombat,
    /// Le hasard du jeu (le plan d'amorce, le personnage prêt, celui qu'on garde) ; `None` : celui du système.
    pub hasard: Option<Hasard>,
    /// Le hasard de la création guidée du personnage ; `None` : celui du système.
    pub hasard_du_guide: Option<Hasard>,
}

impl OptionsJeu {
    /// Les options par défaut, pour cette campagne : Kaito, des dés au hasard, sans budget de réflexion.
    pub fn new(donnees: &Path, campagne: Campagne) -> Self {
        Self {
            donnees: donnees.to_path_buf(),
            campagne,
            budget: None,
            contexte: CONTEXTE_CIBLE,
            des: None,
            choix: None,
            budget_generation: None,
            creer: false,
            predefini: None,
            reglages_combat: ReglagesDeCombat::default(),
            hasard: None,
            hasard_du_guide: None,
        }
    }
}

/// Une partie : la table (la session et le MJ), la campagne, et la console du joueur.
pub struct Jeu<'a> {
    console: Rc<RefCell<dyn Console + 'a>>,
    pub table: Table<'a>,
    pub campagne: Campagne,
    /// Le type de la campagne et l'expérience de départ.
    pub format: Format,
    /// La campagne continue (elle avait une sauvegarde).
    pub reprise: bool,
    pub hasard: Hasard,
    pub reglages_combat: ReglagesDeCombat,
    donnees: PathBuf,
    /// Une courte pause entre les actions des PNJ d'un combat à pied (éteinte dans les tests).
    pub pauses: bool,
}

/// Ce qui prépare une partie avant que sa table existe.
struct Preparation<'a> {
    console: Rc<RefCell<dyn Console + 'a>>,
    serveur: &'a dyn Discuter,
    campagne: Campagne,
    format: Format,
    hasard: Hasard,
    hasard_du_guide: Option<Hasard>,
}

impl<'a> Preparation<'a> {
    fn dire(&self, texte: &str) -> Result<(), Interrompu> {
        dire(&self.console, texte)
    }

    /// Ce que le MJ a adapté au cadre, avant la première scène.
    fn montrer_adaptation(
        &self,
        univers: &Univers,
        adaptation: Option<&Adaptation>,
    ) -> Result<(), Interrompu> {
        let cadre = if univers.cadre.is_empty() {
            String::new()
        } else {
            format!(" — {}", univers.cadre)
        };
        self.dire(&format!("\nUnivers créé : {}{cadre}", univers.nom))?;
        let Some(a) = adaptation else {
            return Ok(());
        };
        let annee = a.annee.map_or_else(|| "None".to_string(), |n| n.to_string());
        for (cle, retires) in &a.retraits_epoque {
            self.dire(&format!(
                "  Apparus après {annee}, {} : {}",
                categorie(cle),
                retires.join(", ")
            ))?;
        }
        for (cle, retires) in &a.retraits {
            self.dire(&format!("  Retirés, {} : {}", categorie(cle), retires.join(", ")))?;
        }
        for (cle, renommages) in &a.renommages {
            let liste: Vec<String> = renommages.iter().map(|(x, n)| format!("{x} → {n}")).collect();
            self.dire(&format!(
                "  {} : {}",
                capitaliser(categorie(cle)),
                liste.join(", ")
            ))?;
        }
        if !a.parcours_retires.is_empty() {
            self.dire(&format!("  Parcours retirés : {}", a.parcours_retires.join(", ")))?;
        }
        if !a.parcours_renommes.is_empty() {
            let liste: Vec<String> = a
                .parcours_renommes
                .iter()
                .map(|(x, n)| format!("{x} → {n}"))
                .collect();
            self.dire(&format!("  Parcours renommés : {}", liste.join(", ")))?;
        }
        for p in &a.parcours_ajoutes {
            self.dire(&format!(
                "  Nouveau parcours : {} — {}",
                texte(p.get("nom")),
                texte(p.get("description"))
            ))?;
        }
        if a.retraits_epoque.is_empty()
            && a.retraits.is_empty()
            && a.renommages.is_empty()
            && a.parcours_retires.is_empty()
            && a.parcours_renommes.is_empty()
            && a.parcours_ajoutes.is_empty()
        {
            self.dire("  La bibliothèque colle au cadre : rien n'a changé.")?;
        }
        for refus in &a.refus {
            self.dire(&format!("  (écarté : {refus})"))?;
        }
        Ok(())
    }

    /// Le personnage prédéfini s'il peut vivre dans cet univers ; sinon, la création guidée.
    fn personnage_du_joueur(
        &mut self,
        univers: &Univers,
        predefini: Option<&Predefini>,
        budget: Option<u32>,
    ) -> Result<(Personnage, Option<Depart>), ErreurJeu> {
        if let Some(predefini) = predefini {
            match personnages::brouillon_dans(univers, predefini, &mut self.hasard) {
                Ok((brouillon, notes)) => {
                    self.dire(&format!(
                        "\n=== Ton personnage ===\n{}",
                        resume(&brouillon).join("\n")
                    ))?;
                    for note in &notes {
                        self.dire(&format!("  ({note})"))?;
                    }
                    return Ok(brouillon.finaliser()?);
                }
                Err(erreur) => self.dire(&format!(
                    "\n{} ne peut pas vivre dans cet univers ({}) : on crée un personnage sur place.",
                    predefini.nom(),
                    erreur.erreurs.join(" ")
                ))?,
            }
        }
        let console = Rc::clone(&self.console);
        let mut console = console.borrow_mut();
        let mut guide = Guide::new(univers, &mut *console);
        guide.serveur = Some(self.serveur);
        guide.budget = budget;
        guide.cran = self.format.cran.clone();
        if let Some(hasard) = self.hasard_du_guide.take() {
            guide.hasard = hasard;
        }
        Ok(guide.creer()?)
    }

    /// L'amorce de la campagne, d'après l'idée du joueur ou un plan tiré dans la bibliothèque. Gardée, elle est
    /// rangée dans la mémoire. Renvoie la scène d'ouverture pour le MJ (vide s'il doit l'inventer seul).
    fn amorcer(&mut self, s: &mut Session, budget: Option<u32>) -> Result<String, ErreurJeu> {
        // à côté des campagnes : il vaut pour toutes
        let vus = self
            .campagne
            .dossier
            .parent()
            .map_or_else(|| PathBuf::from(PLANS_VUS), |d| d.join(PLANS_VUS));
        self.dire("\n=== Le début de ta campagne ===")?;
        let mut idee = strip_python(&demander(
            &self.console,
            "Ton idée de départ en une phrase, ou Entrée pour que je pioche un plan : ",
        )?)
        .to_string();
        loop {
            let debut: String = idee.chars().take(PLAN_MAX).collect();
            let plan = if debut.is_empty() {
                let tire = amorce::tirer_plan(&s.univers.genre, &mut self.hasard, Some(&vus))?;
                let complication = amorce::tirer_complication(&mut self.hasard)?;
                format!("{tire} Complication : {complication}")
            } else {
                debut
            };
            self.dire(&format!(
                "\nPlan : {plan}\n… le MJ prépare le début de la campagne"
            ))?;
            let la_trame = s.monde.as_ref().and_then(trame::trame_de);
            let antagoniste = match (&la_trame, &s.monde) {
                (Some(t), Some(m)) => {
                    let type_ = m
                        .factions
                        .get(&t.antagoniste)
                        .map(|f| f.type_.clone())
                        .unwrap_or_default();
                    format!(
                        "L'antagoniste de la campagne : {} ({type_}) ; derrière, {}. Il veut {}.",
                        t.antagoniste, t.visage, t.but
                    )
                }
                _ => String::new(),
            };
            let proposee = {
                let personnage = s.personnage.borrow();
                amorce::proposer_amorce(
                    self.serveur,
                    &s.univers,
                    &personnage,
                    &plan,
                    budget,
                    self.format.type_.fiche().consigne(),
                    &antagoniste,
                )
            };
            let proposee = match proposee {
                Ok(amorce::Proposition::Valide(amorce)) => amorce,
                Ok(amorce::Proposition::Refusee(raisons)) => {
                    let pourquoi = if raisons.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", raisons.join(" ; "))
                    };
                    self.dire(&format!(
                        "Le MJ n'a rien proposé de valide{pourquoi} : il ouvrira la campagne lui-même, sur ton plan."
                    ))?;
                    return Ok(scene_de_secours(&plan, s));
                }
                Err(erreur) => {
                    self.dire(&format!(
                        "Le MJ n'a pas répondu ({erreur}) : il ouvrira la campagne lui-même, sur ton plan."
                    ))?;
                    return Ok(scene_de_secours(&plan, s));
                }
            };
            self.dire(&format!("\n{}", proposee.lignes().join("\n")))?;
            let reponse = strip_python(&demander(
                &self.console,
                "Entrée pour garder, « r » pour une autre, ou écris une autre idée : ",
            )?)
            .to_string();
            if reponse.is_empty() {
                let moment = s.moment;
                proposee.ranger(&mut s.memoire, &moment)?;
                if let (Some(mut t), Some(m)) = (la_trame, s.monde.as_mut()) {
                    trame::poser_le_secret(&mut t, &proposee.couches());
                    trame::ranger(m, &t);
                }
                return Ok(proposee.scene());
            }
            if reponse.to_lowercase() != "r" {
                idee = reponse;
            }
        }
    }
}

/// La scène d'ouverture quand l'amorce a échoué : le plan, et ce qui existe vraiment autour du personnage (le
/// quartier, ses lieux et qui les tient), pour que le MJ n'ouvre pas la campagne sur des lieux et des PNJ que la
/// mémoire ne connaît pas (#109).
fn scene_de_secours(plan: &str, s: &Session) -> String {
    let mut scene = format!("Le plan de départ de la campagne : {plan}");
    let Some(m) = s.monde.as_ref().filter(|m| !m.ici.is_empty()) else {
        return scene;
    };
    scene += &format!("\n\nLe personnage est dans le quartier {}.", m.ici);
    let vus: Vec<String> = lieux::decrire(m)
        .into_iter()
        .map(|v| format!("- {} : {}, {}", v.lieu, v.tenancier, v.role))
        .collect();
    if vus.is_empty() {
        scene += " Ouvre la campagne dans la rue : n'y nomme aucun lieu.";
    } else {
        scene += &format!(
            " Les lieux de ce quartier, et qui les tient :\n{}\nOuvre la campagne dans l'un d'eux ou dans la rue : \
             ne nomme aucun autre lieu.",
            vus.join("\n")
        );
    }
    scene + " Un PNJ que tu introduis et qui compte se crée par `noter_pnj`, à la rencontre."
}

/// Le monde d'une campagne neuve, tiré avec les dés de la session : la carte et les factions, la trame, les noms,
/// les PNJ, la météo, les lieux et les rencontres.
fn installer_le_monde(s: &mut Session, format: &Format) -> Result<(), ErreurJeu> {
    let Some(mut m) = s.monde.take() else {
        return Ok(());
    };
    let (genre, cadre) = (s.univers.genre.clone(), s.univers.cadre.clone());
    let cran_du_perso = s.personnage.borrow().cran.clone();
    let installe = (|| -> Result<(), ErreurJeu> {
        trame::creer_dans(&mut m, s.des(), format.type_, &cran_du_perso, 1)?;
        noms::installer(&mut m, &genre, &cadre);
        pnj::installer(&mut m, &genre);
        meteo::installer(&mut m, s.des(), &genre, &cadre, 1);
        lieux::installer(&mut m, s.des(), &genre)?;
        rencontres::installer(&mut m, &genre);
        Ok(())
    })();
    s.monde = Some(m);
    installe
}

impl<'a> Jeu<'a> {
    /// Prépare la partie : reprend la campagne si elle a une sauvegarde ; sinon crée son univers (avec `choix`), le
    /// personnage du joueur (avec `creer`) et son amorce, puis la sauvegarde aussitôt. Sans création, c'est Kaito.
    pub fn nouveau<'c: 'a>(
        serveur: &'a dyn Discuter,
        prompt: &'a PromptSysteme<'a>,
        console: Rc<RefCell<dyn Console + 'c>>,
        options: OptionsJeu,
    ) -> Result<Self, ErreurJeu> {
        let console: Rc<RefCell<dyn Console + 'a>> = Rc::new(RefCell::new(Relais {
            console,
            habillage: None,
        }));
        let campagne = options.campagne.clone();
        campagne.ouvrir()?;
        let mut prep = Preparation {
            console: Rc::clone(&console),
            serveur,
            campagne: campagne.clone(),
            format: trame::lire_format(&campagne),
            hasard: options.hasard.unwrap_or_else(Hasard::du_systeme),
            hasard_du_guide: options.hasard_du_guide,
        };
        let reprise = campagne.sauvegarde().is_file();
        let generation = options.budget_generation.or(options.budget);
        let table_options = |scene: String| OptionsTable {
            scene,
            historique: Vec::new(),
            contexte: options.contexte,
        };
        let session = if reprise {
            // La campagne continue : le personnage tel qu'on l'a laissé, et le quartier sans l'embuscade
            let partie = sauvegarde::charger(&campagne.sauvegarde())?;
            let monde = match partie.monde {
                Some(d) => Some(
                    Monde::depuis_json(&Value::Object(d))
                        .map_err(|e| SauvegardeInvalide(format!("Sauvegarde illisible : monde : {e}")))?,
                ),
                None => None,
            };
            let vehicule = partie
                .vehicule
                .map(|v| VehiculeDeDepart::Sauvegarde(Value::Object(v)));
            let combat = partie.combat;
            let mut session = Session::nouvelle(
                partie.univers,
                partie.personnage,
                options.des.unwrap_or_else(Des::nouveaux),
                OptionsSession {
                    moment: partie.moment,
                    arme: partie.arme_en_main,
                    armure: partie.armure,
                    vehicule,
                    campagne: Some(campagne.clone()),
                    monde,
                    familles: false,
                },
            )?;
            // Le combat à pied interrompu se rouvre tel qu'au début du dernier tour du joueur
            if let Some(garde) = combat
                && let Err(e) = session.reprendre_le_combat(&garde)
            {
                prep.dire(&format!("\n{e} : la partie reprend sans lui."))?;
            }
            session
        } else {
            let univers = if campagne.univers().is_file() {
                crate::univers::charger_univers(&campagne.univers(), false)?
            } else if let Some(choix) = &options.choix {
                prep.dire(
                    "\n… le MJ crée l'univers et l'adapte au cadre (de une à une dizaine de minutes, sans autre \
                     message)",
                )?;
                let gardes: BTreeSet<String> = match (&options.predefini, options.creer) {
                    (Some(p), _) => BTreeSet::from([p.parcours.clone()]),
                    (None, true) => BTreeSet::new(),
                    (None, false) => BTreeSet::from([NETRUNNER.to_string()]),
                };
                let (univers, adaptation) =
                    generateur::creer_campagne(&campagne, choix, None, Some(serveur), generation, &gardes)?;
                prep.montrer_adaptation(&univers, adaptation.as_ref())?;
                univers
            } else {
                univers_etalon("cyberpunk.json", false)?
            };
            if options.creer {
                let (perso, depart) =
                    prep.personnage_du_joueur(&univers, options.predefini.as_ref(), generation)?;
                let mut des = options.des.unwrap_or_else(Des::nouveaux);
                let monde = monde::creer(&mut des, &univers.genre, None)?;
                let (arme, armure, vehicule) = match depart {
                    Some(d) => (d.arme, d.armure, d.vehicule),
                    None => (None, None, None),
                };
                let mut session = Session::nouvelle(
                    univers,
                    perso,
                    des,
                    OptionsSession {
                        moment: Moment::new(1, Periode::ApresMidi),
                        arme,
                        armure,
                        vehicule: vehicule.map(VehiculeDeDepart::Nom),
                        campagne: Some(campagne.clone()),
                        monde: Some(monde),
                        familles: false,
                    },
                )?;
                installer_le_monde(&mut session, &prep.format)?;
                let scene = prep.amorcer(&mut session, generation)?;
                // Comme dans la 0.3, la toute première session d'une campagne créée garde tous les outils sous la
                // main : les familles ne s'allument qu'à la reprise.
                let table = Table::nouvelle(serveur, session, options.budget, prompt, table_options(scene));
                let mut jeu = Self {
                    console,
                    table,
                    campagne,
                    format: prep.format,
                    reprise,
                    hasard: prep.hasard,
                    reglages_combat: options.reglages_combat,
                    donnees: options.donnees,
                    pauses: true,
                };
                jeu.sauvegarder()?; // le personnage et son amorce existent : une coupure ne les fait pas perdre
                return Ok(jeu);
            }
            // le parcours et l'équipement de Kaito, sous les noms de cet univers
            let local = |nom: &str| univers.nom_local(nom).to_string();
            if !univers.parcours.contains_key(&local(NETRUNNER)) {
                return Err(ErreurJeu::SansPersonnage(format!(
                    "{} n'a pas de Netrunner pour Kaito : la création de personnage arrive à l'étape suivante.",
                    univers.nom
                )));
            }
            let mut kaito =
                univers.creer_personnage(&local(NETRUNNER), &[], DEBUTANT, &banc::fiche_kaito())?;
            let equipement = banc::equipement_kaito();
            let depart = ChoixDepart {
                arme: equipement.arme.as_deref().map(local),
                armure: equipement.armure.as_deref().map(local),
                implant: equipement.implant.as_deref().map(local),
                vehicule: equipement.vehicule.as_deref().map(local),
                ..equipement.clone()
            };
            univers.equiper(&mut kaito, &depart)?;
            let (arme, armure) = (local("Pistolet lourd Arasaka"), local("Veste renforcée"));
            Session::nouvelle(
                univers,
                kaito,
                options.des.unwrap_or_else(Des::nouveaux),
                OptionsSession {
                    moment: Moment::new(1, Periode::ApresMidi),
                    arme: Some(arme),
                    armure: Some(armure),
                    campagne: Some(campagne.clone()),
                    ..OptionsSession::default()
                },
            )?
        };
        let mut session = session;
        // Le MJ n'a d'office que le socle de ses outils, et ouvre les familles au besoin (`familles`). Rien n'est
        // écrit dans la sauvegarde : cela vaut aussi pour une campagne qui reprend.
        session.familles = true;
        // Le quartier de Kaito ne vaut que pour Néo-Tokyo ; ailleurs, la mémoire de la campagne dit où on en est
        let quartier = if campagne.univers().is_file() {
            ""
        } else {
            QUARTIER
        };
        let scene = if reprise { quartier.to_string() } else { scene() };
        let table = Table::nouvelle(serveur, session, options.budget, prompt, table_options(scene));
        Ok(Self {
            console,
            table,
            campagne,
            format: prep.format,
            reprise,
            hasard: prep.hasard,
            reglages_combat: options.reglages_combat,
            donnees: options.donnees,
            pauses: true,
        })
    }

    /// La session de la partie.
    pub fn session(&self) -> &Session {
        &self.table.session
    }

    /// La session de la partie, à modifier.
    pub fn session_mut(&mut self) -> &mut Session {
        &mut self.table.session
    }

    fn dire(&self, texte: &str) -> Result<(), Interrompu> {
        dire(&self.console, texte)
    }

    fn demander(&self, invite: &str) -> Result<String, Interrompu> {
        demander(&self.console, invite)
    }

    /// Le personnage est mort, sans point de destin pour l'en sortir.
    pub fn mort(&self) -> bool {
        let k = self.session().personnage.borrow();
        k.etat == Etat::Mort && k.points_destin == 0
    }

    /// Joue la partie jusqu'à « quitter », la mort du personnage, ou la fin de la campagne. Quand le joueur arrête la
    /// partie (la console rend [`Interrompu`]), elle est sauvegardée avant de rendre l'erreur.
    pub fn jouer(&mut self) -> Result<(), ErreurJeu> {
        match self.jouer_la_partie() {
            Err(ErreurJeu::Interrompu(i)) => {
                // une sauvegarde impossible ne doit pas cacher l'arrêt du joueur
                let _ = self.sauvegarder();
                Err(ErreurJeu::Interrompu(i))
            }
            autre => autre,
        }
    }

    fn jouer_la_partie(&mut self) -> Result<(), ErreurJeu> {
        let (nom, mort) = {
            let k = self.session().personnage.borrow();
            (k.nom.clone(), if k.sexe == "femme" { "morte" } else { "mort" })
        };
        if self.mort() {
            self.dire(&format!(
                "{nom} est {mort}. Pour une nouvelle campagne, supprime le dossier {}.",
                self.campagne.dossier.display()
            ))?;
            return Ok(());
        }
        let la_trame = self.session().monde.as_ref().and_then(trame::trame_de);
        if trame::arretee(la_trame.as_ref()) {
            let fin = la_trame
                .and_then(|t| t.fin)
                .and_then(|f| f.nom)
                .unwrap_or_else(|| "terminée".to_string());
            self.dire(&format!(
                "Cette campagne est terminée ({fin}). {nom} attend dans le menu Personnages."
            ))?;
            return Ok(());
        }
        let presentation = {
            let s = self.session();
            let (u, k) = (&s.univers, s.personnage.borrow());
            let mut lignes = vec![format!("=== {} ===\n{}", u.nom, u.cadre)];
            if self.reprise {
                lignes.push(format!("\nReprise de la campagne : {}.", s.moment));
            }
            lignes.push(format!(
                "\nTu es {}, {}. {}/{} PV, {} en Santé mentale, {} points de destin.",
                k.nom,
                k.parcours.to_lowercase(),
                k.pv,
                k.pv_max(),
                k.sm,
                k.points_destin
            ));
            lignes.push(format!(
                "Motivation : {}. Lien : {}. Défaut : {}.",
                k.motivation, k.lien, k.defaut
            ));
            let commandes = if s.monde.is_some() {
                "« carte » : qui tient quoi ; « monde » : les nouvelles ; « pistes » : tes indices ; "
            } else {
                ""
            };
            lignes.push(format!(
                "Écris ce que fait {}. « etat » : ta fiche ; « inventaire » : ce que tu portes ; {commandes}« quitter \
                 » : fin de la session.",
                k.nom
            ));
            lignes
        };
        for ligne in &presentation {
            self.dire(ligne)?;
        }
        // sans menu à poser, le MJ mène le combat
        let sait_choisir = self.console.borrow().sait_choisir();
        self.session_mut().combat_par_le_code = sait_choisir;
        let reprise = self.reprise;
        if reprise && self.session().combat.is_some() {
            // Un combat à pied interrompu : il reprend d'abord, là où il s'était arrêté
            if self.session().a_pied() {
                let round = self.session().combat.as_ref().map_or(1, |c| c.round);
                self.dire(&format!(
                    "\nLe combat reprend là où tu l'avais laissé (round {round})."
                ))?;
                self.combattre_a_pied()?;
                self.sauvegarder()?;
                if self.fin_apres_une_action(&nom, mort)? {
                    return Ok(());
                }
            } else {
                // sans menu à poser, le code ne peut pas mener ce combat : il se ferme
                self.session_mut().fermer_combat();
                self.session_mut().mode_combat = None;
                self.dire("\nLe combat interrompu ne peut pas reprendre ici : la partie reprend sans lui.")?;
                self.raconter(&mut |t| t.ouvrir(reprise), ATTENTE, true)?;
            }
        } else {
            self.raconter(&mut |t| t.ouvrir(reprise), ATTENTE, true)?;
        }
        loop {
            self.publier();
            let phrase = strip_python(&self.demander("\n> ")?).to_string();
            if phrase.is_empty() {
                continue;
            }
            let commande = phrase.to_lowercase();
            let est = |liste: &[&str]| liste.contains(&commande.as_str());
            if est(&QUITTER) {
                break;
            }
            if est(&ETAT) {
                self.afficher_etat()?;
                continue;
            }
            if est(&INVENTAIRE) {
                self.afficher_inventaire()?;
                continue;
            }
            if est(&CARTE) {
                self.afficher_carte()?;
                continue;
            }
            if est(&MONDE) {
                self.afficher_monde()?;
                continue;
            }
            if est(&PISTES) {
                let la_trame = self.session().monde.as_ref().and_then(trame::trame_de);
                self.dire(&format!("\n{}", trame::pistes(la_trame.as_ref()).join("\n")))?;
                continue;
            }
            self.raconter(&mut |t| t.tour(&phrase), ATTENTE, true)?;
            self.combattre_a_pied()?;
            self.sauvegarder()?; // à chaque action : une coupure ne fait jamais perdre la partie
            if self.fin_apres_une_action(&nom, mort)? {
                return Ok(());
            }
        }
        self.fin_de_session()
    }

    /// Après une action : la mort du personnage, ou la fin de la campagne, arrêtent la partie (vrai).
    fn fin_apres_une_action(&mut self, nom: &str, mort: &str) -> Result<bool, ErreurJeu> {
        if self.mort() {
            self.epilogue_de_mort()?;
            self.dire(&format!("\n{nom} est {mort}. Fin de la partie."))?;
            return Ok(true);
        }
        self.apres_la_fin()
    }

    /// Donne la carte à jour à la console, qui l'affiche.
    pub fn publier(&mut self) {
        let vue = carte::vue(self.session().monde.as_ref());
        let habillage = habillages::du_genre(Some(&self.session().univers.genre));
        self.console.borrow_mut().poser_la_carte(habiller(vue, habillage));
    }

    /// Le MJ vient d'ouvrir un combat à pied : le code le mène, le joueur par son menu, le MJ en fait le récit.
    pub fn combattre_a_pied(&mut self) -> Result<(), ErreurJeu> {
        if !self.session().a_pied() {
            return Ok(());
        }
        let habillage = habillages::du_genre(Some(&self.session().univers.genre));
        let console: Rc<RefCell<dyn Console + 'a>> = Rc::new(RefCell::new(Relais {
            console: Rc::clone(&self.console),
            habillage: Some(habillage),
        }));
        let voix = Rc::clone(&self.console);
        let mut raconter = move |t: &mut Table<'a>, jouer: &mut JouerTour<'_, 'a>| {
            raconter_avec(&voix, t, jouer, ATTENTE, true)
        };
        let mut combat =
            CombatDePartie::nouveau(&mut self.table, console, &mut raconter, self.reglages_combat);
        if !self.pauses {
            combat.ecran.pause = Box::new(|_| {});
        }
        let resultat = combat.jouer();
        drop(combat);
        self.noter_les_coupures(); // les récits du combat aussi
        Ok(resultat?)
    }

    /// Un tour du MJ, montré au joueur : les lignes du moteur, puis la narration (`narrer`).
    pub fn raconter(
        &mut self,
        jouer: &mut JouerTour<'_, 'a>,
        attente: &str,
        narrer: bool,
    ) -> Result<(), Interrompu> {
        let resultat = raconter_avec(&self.console, &mut self.table, jouer, attente, narrer);
        self.noter_les_coupures();
        resultat
    }

    /// Note au journal les narrations redemandées depuis le dernier relevé, la réflexion du MJ coupée par son
    /// budget : une fuite de son raisonnement dans le texte se diagnostique ainsi après la partie (#108).
    fn noter_les_coupures(&mut self) {
        let nombre = std::mem::take(&mut self.table.reflexions_coupees);
        if nombre > 0 {
            self.console.borrow_mut().noter("mj", &bilan_des_coupures(nombre));
        }
    }

    fn afficher_inventaire(&mut self) -> Result<(), ErreurJeu> {
        if !self.session().a_un_inventaire() {
            self.dire("Pas d'inventaire dans cette campagne (elle date d'avant l'économie).")?;
            return Ok(());
        }
        self.session_mut().noter_les_charges()?;
        let i = self.session().avec_inventaire(|inv| Ok(inv.resume()))?;
        let ou_rien = |liste: &[String]| {
            if liste.is_empty() {
                "rien".to_string()
            } else {
                liste.join(", ")
            }
        };
        self.dire(&format!("\nInventaire — {} emplacements", i.emplacements))?;
        self.dire(&format!("  Sous la main : {}", ou_rien(&i.prets)))?;
        self.dire(&format!("  Dans le sac : {}", ou_rien(&i.ranges)))?;
        if !i.portes.is_empty() {
            self.dire(&format!("  Sur le dos : {}", i.portes.join(", ")))?;
        }
        if !i.portage.is_empty() {
            self.dire(&format!("  Portage : {}", i.portage.join(", ")))?;
        }
        for chargeur in &i.chargeurs {
            self.dire(&format!("  Chargeur — {chargeur}"))?;
        }
        if !i.vrac.is_empty() {
            let vrac: Vec<String> = i
                .vrac
                .iter()
                .map(|(calibre, n)| format!("{n} × {calibre}"))
                .collect();
            self.dire(&format!("  En vrac : {}", vrac.join(", ")))?;
        }
        Ok(())
    }

    /// La mort est la cinquième fin (REGLES.md 14.11) : le MJ écrit l'épilogue d'après les faits du code.
    pub fn epilogue_de_mort(&mut self) -> Result<(), ErreurJeu> {
        let jour = self.session().moment.jour;
        let Some(m) = self.session_mut().monde.as_mut() else {
            return Ok(());
        };
        match trame::trame_de(m) {
            Some(t) if !trame::finie(&t) => {}
            _ => return Ok(()),
        }
        let faits = trame::mourir(m, jour);
        let demande = EPILOGUE_DE_MORT.replace("{faits}", &outils::repr(&Value::Object(faits)));
        self.raconter(&mut |t| t.tour(&demande), "… le MJ écrit l'épilogue", true)?;
        self.sauvegarder()
    }

    /// La trame vient de se terminer : le joueur arrête ou continue dans le même monde (une campagne sans fin
    /// continue d'office). Renvoie vrai s'il arrête : la partie se ferme, son personnage est gardé.
    pub fn apres_la_fin(&mut self) -> Result<bool, ErreurJeu> {
        let Some(t) = self.session().monde.as_ref().and_then(trame::trame_de) else {
            return Ok(false);
        };
        if !trame::finie(&t) || trame::suite_decidee(&t) {
            return Ok(false);
        }
        let mut continuer = t.type_.fiche().sans_fin;
        if !continuer {
            let fin = t.fin.as_ref().and_then(|f| f.nom.clone()).unwrap_or_default();
            self.dire(&format!("\n=== Fin de la campagne : {fin} ==="))?;
            let reponse = self.demander(
                "Continuer dans ce monde, avec un nouvel adversaire ? (o : continuer, n : arrêter) ",
            )?;
            continuer = matches!(strip_python(&reponse).to_lowercase().as_str(), "o" | "oui");
        }
        let s = self.session_mut();
        let jour = s.moment.jour;
        let mut m = s.monde.take();
        let suite = match m.as_mut() {
            Some(m) => trame::decider_la_suite(m, s.des(), jour, continuer),
            None => Err(TrameImpossible("Cette campagne n'a pas de trame.".into())),
        };
        s.monde = m;
        if suite? == trame::SUITE {
            self.dire("Le monde continue : un nouvel adversaire se prépare, quelque part.")?;
            self.sauvegarder()?;
            return Ok(false);
        }
        let s = &self.table.session;
        let perso = s.personnage.borrow().clone();
        let suivant = trame::cran_suivant(&perso.cran).unwrap_or(DEBUTANT);
        let garde = personnages::garder(&perso, &s.univers, suivant, &mut self.hasard, &self.donnees)?;
        self.sauvegarder()?;
        if garde.is_some() {
            let c = cran(suivant).unwrap_or(&CRANS[0]);
            self.dire(&format!(
                "La campagne est archivée. {} est gardé dans le menu Personnages : il repartira {suivant} ({} \
                 points personnels, {} pièce(s) en plus).",
                perso.nom, c.points_personnels, c.pieces
            ))?;
        } else {
            self.dire(
                "La campagne est archivée. Son métier n'existe que dans ce cadre : il n'a pas pu être gardé parmi les \
                 personnages prêts.",
            )?;
        }
        Ok(true)
    }

    fn afficher_carte(&mut self) -> Result<(), ErreurJeu> {
        let Some(m) = self.session().monde.as_ref() else {
            self.dire("Pas de carte dans cette campagne (elle date d'avant le monde vivant).")?;
            return Ok(());
        };
        let lignes = monde::carte(m);
        let endroits = if lieux::actifs(Some(m)) {
            Some(lieux::carte(m))
        } else {
            None
        };
        self.dire(&format!("\n{}", lignes.join("\n")))?;
        if let Some(endroits) = endroits {
            self.dire(&endroits.join("\n"))?;
        }
        Ok(())
    }

    fn afficher_monde(&mut self) -> Result<(), ErreurJeu> {
        let s = self.session();
        let Some(m) = s.monde.as_ref() else {
            self.dire("Pas de journal du monde dans cette campagne (elle date d'avant le monde vivant).")?;
            return Ok(());
        };
        let temps = if meteo::actif(Some(m)) {
            let nom_affiche = |nom: &str| s.univers.nom_affiche(nom).to_string();
            Some(meteo::phrase(m, &nom_affiche).unwrap_or_default())
        } else {
            None
        };
        let journal = monde::journal(m, monde::JOURNAL_DU_JOUEUR);
        if let Some(temps) = temps {
            self.dire(&format!("\n☁ {temps}"))?;
        }
        self.dire(&format!("\n{}", journal.join("\n")))?;
        Ok(())
    }

    /// Sauvegarde la partie dans le dossier de la campagne.
    pub fn sauvegarder(&mut self) -> Result<(), ErreurJeu> {
        sauvegarder_session(&mut self.table.session, &self.campagne)
    }

    fn afficher_etat(&mut self) -> Result<(), ErreurJeu> {
        // appelé en direct : ni le MJ ni le journal ne le voient
        let outil = outils::outil("etat").ok_or_else(|| ErreurJeu::Moteur("Outil inconnu : etat.".into()))?;
        let e = (outil.fonction)(self.session_mut(), &Arguments(Dict::new()))?;
        let vide = Dict::new();
        let j = e.get("joueur").and_then(Value::as_object).unwrap_or(&vide);
        let champ = |cle: &str| texte(j.get(cle));
        self.dire(&format!("\n{} — {}", champ("nom"), texte(e.get("moment"))))?;
        let grave = if vrai(j.get("blessure_grave")) {
            ", blessure grave"
        } else {
            ""
        };
        self.dire(&format!(
            "  {}/{} PV ({}{grave}), Santé mentale {}/{}, {} points de destin, {} XP",
            champ("pv"),
            champ("pv_max"),
            champ("etat"),
            champ("sante_mentale"),
            champ("sm_max"),
            champ("points_destin"),
            champ("xp")
        ))?;
        let argent = j.get("argent").and_then(Value::as_i64).unwrap_or(0);
        self.dire(&format!(
            "  {}, niveau de vie {} (prochaine échéance : {})",
            economie::montant(argent, &champ("monnaie")),
            champ("niveau_de_vie"),
            champ("prochaine_echeance")
        ))?;
        let arme = if vrai(j.get("arme")) {
            champ("arme")
        } else {
            "aucune arme".to_string()
        };
        let balles = if j.contains_key("munitions") {
            format!(" ({} balles)", champ("munitions"))
        } else {
            String::new()
        };
        let armure = if vrai(j.get("armure")) {
            champ("armure")
        } else {
            "sans armure".to_string()
        };
        self.dire(&format!("  {arme}{balles}, {armure}"))?;
        if vrai(j.get("troubles")) {
            let troubles: Vec<String> = j
                .get("troubles")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|t| texte(Some(t)))
                .collect();
            self.dire(&format!("  Troubles : {}", troubles.join(", ")))?;
        }
        if let Some(combat) = e.get("combat") {
            self.dire(&format!("  En combat, round {}", texte(combat.get("round"))))?;
        }
        Ok(())
    }

    /// « quitter » : le MJ range ses souvenirs, les compétences réussies tentent de progresser, et la partie est
    /// sauvegardée.
    pub fn fin_de_session(&mut self) -> Result<(), ErreurJeu> {
        self.raconter(
            &mut |t| t.tour(FIN_DE_SESSION),
            "… le MJ range ses souvenirs",
            false,
        )?;
        self.dire("\n=== Fin de session ===")?;
        let ameliorations = {
            let s = self.session_mut();
            let perso = Rc::clone(&s.personnage);
            let mut k = perso.borrow_mut();
            progression::fin_de_session(s.des(), &mut k)
        };
        if ameliorations.is_empty() {
            self.dire("Aucune compétence réussie à faire progresser.")?;
        }
        for a in &ameliorations {
            let suite = if a.gain != 0 {
                format!("+{}, passe à {} !", a.gain, a.apres())
            } else {
                "pas de progrès.".to_string()
            };
            let nom = self.session().univers.nom_affiche(&a.competence).to_string();
            self.dire(&format!("  {nom} {} : jet {:02} → {suite}", a.avant, a.jet))?;
        }
        self.sauvegarder()?;
        self.dire(&format!(
            "\nPartie sauvegardée : {}",
            self.campagne.sauvegarde().display()
        ))?;
        let bilan = {
            let k = self.session().personnage.borrow();
            format!(
                "{} : {}/{} PV, {} en Santé mentale, {} points de destin.",
                k.nom,
                k.pv,
                k.pv_max(),
                k.sm,
                k.points_destin
            )
        };
        self.dire(&bilan)?;
        Ok(())
    }
}

// --- Le MJ chargé ----------------------------------------------------------------------------------------------------

/// Le serveur du MJ qualifié, démarré : il s'arrête quand on le lâche.
pub struct MjCharge {
    pub serveur: Serveur,
    pub profil: Profil,
}

/// Démarre le serveur du MJ qualifié sur ce PC. `None` s'il ne peut pas tourner : la raison est dite au joueur.
pub fn mj_charge(
    emplacements: &Emplacements,
    console: &mut dyn Console,
) -> Result<Option<MjCharge>, Interrompu> {
    let Some(profil) = banc::profil_valide(emplacements) else {
        console.sortie(
            "Pas de MJ qualifié sur ce PC. Lance d'abord sa qualification, dans la page « MJ de ce PC ».",
        )?;
        return Ok(None);
    };
    mj_charge_avec(emplacements, profil, console)
}

/// [`mj_charge`], avec ce profil.
fn mj_charge_avec(
    emplacements: &Emplacements,
    profil: Profil,
    console: &mut dyn Console,
) -> Result<Option<MjCharge>, Interrompu> {
    let Some(modele) = optimiseur::decrire(&emplacements.modeles.join(&profil.fichier), Some(&profil.modele))
    else {
        console.sortie(&format!(
            "Le modèle {} est illisible. Relance le banc.",
            profil.fichier
        ))?;
        return Ok(None);
    };
    console.sortie(&format!(
        "Chargement du MJ : {} ({}), réflexion {} jetons…",
        modele.nom, profil.reglages, profil.budget_reflexion
    ))?;
    let journal = emplacements.donnees.join(JOURNAL_SERVEUR);
    let mut serveur = Serveur::new(
        modele,
        profil.reglages.clone(),
        &emplacements.moteur,
        Some(journal.clone()),
    );
    if serveur.demarrer().unwrap_or(false) {
        return Ok(Some(MjCharge { serveur, profil }));
    }
    console.sortie(&format!(
        "Le serveur du MJ ne démarre pas (détails : {}). La carte graphique est peut-être occupée : ferme ce qui \
         l'utilise, ou relance le banc.",
        journal.display()
    ))?;
    Ok(None)
}

/// Le serveur du MJ, relancé s'il s'arrête en pleine partie : le joueur le lit, le journal le note.
fn relance_dite<'c, S: Relancer>(
    serveur: S,
    console: &Rc<RefCell<dyn Console + 'c>>,
) -> ServeurRelance<'c, S> {
    let console = Rc::clone(console);
    ServeurRelance::new(serveur, move |etape| {
        // La console peut être prise par la question en cours (« Surprends-moi ») : la relance se fait sans le dire.
        let Ok(mut console) = console.try_borrow_mut() else {
            return;
        };
        match etape {
            Relance::Commence => {
                // le joueur a pu fermer la console : il n'y a plus personne à qui le dire
                let _ = console.sortie("Le serveur du MJ s'est arrêté : le jeu le relance…");
            }
            Relance::Reussie => console.noter("mj", "Serveur du MJ arrêté en pleine partie : relancé."),
            Relance::Ratee => {
                console.noter(
                    "mj",
                    "Serveur du MJ arrêté en pleine partie : il ne redémarre pas.",
                );
            }
        }
    })
}

// --- Lancer une partie ---------------------------------------------------------------------------------------------

/// Ce que l'appli demande : la campagne, et pour une nouvelle, ses choix.
#[derive(Debug, Clone)]
pub struct Lancement {
    pub campagne: Campagne,
    /// Une nouvelle campagne : l'univers à générer ; `None` : la campagne reprend.
    pub choix: Option<Choix>,
    /// Le MJ propose le nom et le cadre.
    pub surprends_moi: bool,
    /// Un personnage prêt, pour une nouvelle campagne.
    pub predefini: Option<Predefini>,
    pub reglages_combat: ReglagesDeCombat,
}

impl Lancement {
    /// Reprendre cette campagne.
    pub fn reprise(campagne: Campagne) -> Self {
        Self {
            campagne,
            choix: None,
            surprends_moi: false,
            predefini: None,
            reglages_combat: ReglagesDeCombat::default(),
        }
    }
}

/// « Surprends-moi » : le MJ propose un cadre ; le joueur le garde, ou en demande un autre. `None` s'il abandonne.
pub fn surprendre(
    serveur: &dyn Discuter,
    choix: &Choix,
    budget: Option<u32>,
    console: &mut dyn Console,
) -> Result<Option<Choix>, ErreurJeu> {
    let mut refuses = Vec::new();
    loop {
        let propose = generateur::proposer_cadre(serveur, choix, budget, &refuses)?;
        console.sortie(&format!("\n{} — {}", propose.nom, propose.cadre))?;
        let reponse = console.entree("On garde ? (o : oui, n : un autre, q : abandonner) ")?;
        let reponse = strip_python(&reponse).to_lowercase();
        if matches!(reponse.as_str(), "o" | "oui" | "") {
            return Ok(Some(propose));
        }
        if matches!(reponse.as_str(), "q" | "quitter") {
            return Ok(None);
        }
        refuses.push(propose.cadre);
    }
}

/// Charge le MJ et joue la campagne : nouvelle si `choix` est donné, reprise sinon. Le serveur du MJ est arrêté en
/// sortant. Ce qui arrête la partie sans être une panne (pas de personnage, création abandonnée, partie
/// interrompue) est dit au joueur ; le reste est rendu.
pub fn lancer<'c>(
    emplacements: &Emplacements,
    lancement: Lancement,
    console: Rc<RefCell<dyn Console + 'c>>,
) -> Result<(), ErreurJeu> {
    let charge = match mj_charge(emplacements, &mut *console.borrow_mut()) {
        Ok(charge) => charge,
        Err(i) => return dire_l_arret(&console, ErreurJeu::Interrompu(i)),
    };
    let Some(mj) = charge else {
        return Ok(());
    };
    let serveur = relance_dite(mj.serveur, &console);
    lancer_avec(&serveur, &mj.profil, &emplacements.donnees, lancement, console)
    // le serveur s'arrête ici
}

/// Ce qui arrête la partie sans être une panne est dit au joueur ; le reste est rendu.
fn dire_l_arret(console: &Rc<RefCell<dyn Console + '_>>, erreur: ErreurJeu) -> Result<(), ErreurJeu> {
    let texte = match &erreur {
        ErreurJeu::SansPersonnage(message) => message.clone(),
        ErreurJeu::Abandon => {
            "\nCréation abandonnée. Reprends cette campagne pour créer ton personnage.".to_string()
        }
        ErreurJeu::Interrompu(_) => "\nPartie interrompue.".to_string(),
        _ => return Err(erreur),
    };
    // le joueur a pu fermer la console : il n'y a plus personne à qui le dire
    let _ = dire(console, &texte);
    Ok(())
}

/// [`lancer`], avec le serveur du MJ déjà démarré et son profil.
pub fn lancer_avec<'c>(
    serveur: &dyn Discuter,
    profil: &Profil,
    donnees: &Path,
    lancement: Lancement,
    console: Rc<RefCell<dyn Console + 'c>>,
) -> Result<(), ErreurJeu> {
    // Un univers généré mais pas encore de sauvegarde : la création du personnage n'a pas été finie
    let campagne = &lancement.campagne;
    let a_creer = campagne.univers().is_file() && !campagne.sauvegarde().is_file();
    let budget_generation = banc_generateur::budget_generateur(&Value::Object(profil.brut.clone()));
    let partie = (|| -> Result<(), ErreurJeu> {
        let mut choix = lancement.choix.clone();
        if let Some(c) = &choix
            && lancement.surprends_moi
        {
            choix = surprendre(serveur, c, budget_generation, &mut *console.borrow_mut())?;
            if choix.is_none() {
                return Ok(());
            }
        }
        let nouvelle = choix.is_some();
        let options = OptionsJeu {
            budget: Some(profil.budget_reflexion),
            contexte: profil.reglages.contexte,
            choix,
            budget_generation,
            creer: nouvelle || a_creer,
            predefini: if nouvelle {
                lancement.predefini.clone()
            } else {
                None
            },
            reglages_combat: lancement.reglages_combat,
            ..OptionsJeu::new(donnees, campagne.clone())
        };
        Jeu::nouveau(serveur, &prompt_du_mj, Rc::clone(&console), options)?.jouer()
    })();
    match partie {
        Ok(()) => Ok(()),
        Err(erreur) => dire_l_arret(&console, erreur),
    }
}

// --- Ce que l'appli appelle (le lanceur de la 0.3) -----------------------------------------------------------------

/// Reprendre la campagne de ce nom : le MJ est chargé, la partie se joue, puis le serveur s'arrête.
pub fn reprendre<'c>(
    emplacements: &Emplacements,
    nom: &str,
    reglages_combat: ReglagesDeCombat,
    console: Rc<RefCell<dyn Console + 'c>>,
) -> Result<(), ErreurJeu> {
    let lancement = Lancement {
        reglages_combat,
        ..Lancement::reprise(Campagne::nommee(&emplacements.donnees, nom))
    };
    lancer(emplacements, lancement, console)
}

/// Les choix d'une nouvelle campagne, tels que le joueur les donne (les questions du lanceur de la 0.3).
#[derive(Debug, Clone)]
pub struct NouvelleCampagne {
    /// Le nom de la campagne (son dossier) : lettres, chiffres, tirets.
    pub nom: String,
    pub genre: String,
    /// Le nom de l'univers ; vide : celui du genre.
    pub univers: String,
    /// Le cadre, en une phrase ; vide : aucun.
    pub cadre: String,
    /// L'année du cadre ; `None` : le MJ la déduit.
    pub annee: Option<i64>,
    /// Le ton (la valeur d'un `Curseur`) ; `None` : celui du genre.
    pub ton: Option<String>,
    /// La magie, pour un genre où elle est en option ; ailleurs, le genre décide.
    pub magie: Option<bool>,
    /// Le type de campagne (REGLES.md 14.1).
    pub type_: NomDeType,
    /// L'expérience de départ ; `None` : celle que le type conseille. Un personnage prêt garde la sienne.
    pub cran: Option<String>,
    /// Un personnage prêt pour ce genre ; `None` : le créer pour cette campagne.
    pub predefini: Option<Predefini>,
    /// Le MJ propose le nom et le cadre (le nom et le cadre donnés sont alors ignorés).
    pub surprends_moi: bool,
}

impl NouvelleCampagne {
    /// Une campagne standard de ce genre, avec les réglages du genre.
    pub fn new(nom: &str, genre: &str) -> Self {
        Self {
            nom: nom.to_string(),
            genre: genre.to_string(),
            univers: String::new(),
            cadre: String::new(),
            annee: None,
            ton: None,
            magie: None,
            type_: NomDeType::Standard,
            cran: None,
            predefini: None,
            surprends_moi: false,
        }
    }
}

/// Les choix de l'univers d'une nouvelle campagne, vérifiés (les réglages du genre, puis ceux du joueur).
pub fn choix_de(nouvelle: &NouvelleCampagne) -> Result<Choix, ErreurJeu> {
    let bibliotheque = bibliotheque::charger()?;
    let mut choix = generateur::choix_par_defaut(bibliotheque, &nouvelle.genre, "", "", None)?;
    if !nouvelle.surprends_moi {
        // Sans nom, l'univers garde celui du genre ; le cadre et l'année écrits par le joueur valent quand même
        if !nouvelle.univers.is_empty() {
            choix.nom = nouvelle.univers.clone();
        }
        choix.cadre = strip_python(&nouvelle.cadre).to_string();
        choix.annee = nouvelle.annee;
    }
    if let Some(ton) = &nouvelle.ton {
        choix.curseur = ton.clone();
    }
    let statut = bibliotheque
        .genres
        .get(&nouvelle.genre)
        .and_then(|g| g.get("magie"))
        .and_then(|m| m.get("statut"))
        .and_then(Value::as_str);
    if let Some(magie) = nouvelle.magie
        && statut == Some(generateur::OPTION)
    {
        choix.magie = magie;
    }
    let erreurs = generateur::verifier_choix(bibliotheque, &choix);
    if !erreurs.is_empty() {
        return Err(ChoixInvalide::new(erreurs).into());
    }
    Ok(choix)
}

/// Crée une campagne : son nom et ses choix sont vérifiés, le MJ est chargé, le format de la campagne est écrit,
/// puis l'univers, le personnage et l'amorce sont créés et la partie se joue. Rien n'est écrit si le MJ ne peut pas
/// tourner.
pub fn nouvelle_campagne<'c>(
    emplacements: &Emplacements,
    nouvelle: &NouvelleCampagne,
    reglages_combat: ReglagesDeCombat,
    console: Rc<RefCell<dyn Console + 'c>>,
) -> Result<(), ErreurJeu> {
    let Some(nom) = campagne::nom_valide(&nouvelle.nom) else {
        return Err(ErreurJeu::Refus(
            "40 caractères au plus : des lettres sans accent, des chiffres et des tirets.".to_string(),
        ));
    };
    if campagne::nom_pris(&emplacements.donnees, &nom) {
        return Err(ErreurJeu::Refus(format!("La campagne « {nom} » existe déjà.")));
    }
    let choix = choix_de(nouvelle)?;
    // un personnage prêt garde l'expérience qu'on lui a donnée
    let cran_de_depart = match (&nouvelle.predefini, &nouvelle.cran) {
        (Some(p), _) => p.cran(),
        (None, Some(c)) => c.clone(),
        (None, None) => nouvelle.type_.fiche().depart.to_string(),
    };
    let charge = match mj_charge(emplacements, &mut *console.borrow_mut()) {
        Ok(charge) => charge,
        Err(i) => return dire_l_arret(&console, ErreurJeu::Interrompu(i)),
    };
    let Some(mj) = charge else {
        return Ok(());
    };
    let campagne = Campagne::nommee(&emplacements.donnees, &nom);
    trame::ecrire_format(
        &campagne,
        &Format {
            type_: nouvelle.type_,
            cran: cran_de_depart,
        },
    )?;
    let lancement = Lancement {
        campagne,
        choix: Some(choix),
        surprends_moi: nouvelle.surprends_moi,
        predefini: nouvelle.predefini.clone(),
        reglages_combat,
    };
    let serveur = relance_dite(mj.serveur, &console);
    lancer_avec(&serveur, &mj.profil, &emplacements.donnees, lancement, console)
}

/// Crée un personnage prêt dans l'univers de base d'un genre, puis le range. `avec_mj` : le MJ est chargé pour
/// proposer le nom et la personnalité. `None` si la création est abandonnée ou si le MJ ne peut pas tourner (la
/// raison est dite au joueur).
pub fn creer_un_personnage(
    emplacements: &Emplacements,
    genre: &str,
    cran_de_depart: &str,
    avec_mj: bool,
    console: &mut dyn Console,
) -> Result<Option<Predefini>, ErreurJeu> {
    if !avec_mj {
        return Ok(personnages::creer(
            &emplacements.donnees,
            genre,
            cran_de_depart,
            None,
            console,
        )?);
    }
    let Some(mj) = mj_charge(emplacements, console)? else {
        return Ok(None);
    };
    let budget = banc_generateur::budget_generateur(&Value::Object(mj.profil.brut.clone()));
    // La console est à la création du personnage : une relance se fait sans le dire.
    let serveur = ServeurRelance::new(mj.serveur, |_| {});
    let pret = personnages::creer(
        &emplacements.donnees,
        genre,
        cran_de_depart,
        Some((&serveur, budget)),
        console,
    )?;
    Ok(pret)
}

/// Le serveur du MJ est-il là ? Sinon, dit où le mettre.
pub fn moteur_present(emplacements: &Emplacements, console: &mut dyn Console) -> Result<bool, Interrompu> {
    if emplacements.moteur.is_file() {
        return Ok(true);
    }
    let maison = emplacements.donnees.parent().unwrap_or(&emplacements.donnees);
    console.sortie(&format!(
        "Le serveur du MJ est introuvable : {}\nPlace le dossier Aria-LLM à côté de l'exe, ou dans {}.",
        emplacements.moteur.display(),
        maison.display()
    ))?;
    Ok(false)
}

/// Requalifie le MJ de ce PC (le banc, environ 15 minutes), puis, si un modèle est retenu, le générateur
/// d'univers avec ce modèle. `maintenant` : l'heure locale, qui date le profil. Rend vrai si un MJ est retenu.
pub fn qualifier_le_mj(
    emplacements: &Emplacements,
    console: &mut dyn Console,
    maintenant: Horodatage,
) -> Result<bool, ErreurJeu> {
    if !moteur_present(emplacements, console)? {
        return Ok(false);
    }
    let profil = banc::qualifier(
        emplacements,
        None,
        false,
        console,
        &banc::BUDGETS,
        &prompt_du_mj,
        maintenant,
    )
    .map_err(|e| match e {
        banc::ErreurBanc::Interrompu(i) => ErreurJeu::Interrompu(i),
        autre => ErreurJeu::Moteur(autre.to_string()),
    })?;
    if profil.is_none() {
        return Ok(false);
    }
    lancer_banc_generateur(emplacements, &banc_generateur::BUDGETS, console, maintenant)?;
    Ok(true)
}

/// Le banc du générateur (`banc_generateur.lancer` de la 0.3) : qualifie le générateur avec le MJ retenu sur ce PC,
/// et range le budget dans son profil.
pub fn lancer_banc_generateur(
    emplacements: &Emplacements,
    budgets: &[u32],
    console: &mut dyn Console,
    maintenant: Horodatage,
) -> Result<(), ErreurJeu> {
    let Some(profil) = banc::profil_valide(emplacements) else {
        console.sortie("Pas de MJ qualifié sur ce PC : lance d'abord le banc du MJ.")?;
        return Ok(());
    };
    let Some(modele) = optimiseur::decrire(&emplacements.modeles.join(&profil.fichier), Some(&profil.modele))
    else {
        console.sortie(&format!(
            "Le modèle {} est illisible. Relance le banc.",
            profil.fichier
        ))?;
        return Ok(());
    };
    console.sortie(&format!("{} ({})", modele.nom, profil.reglages))?;
    let (budget, essais) = {
        let mut serveur = Serveur::new(modele, profil.reglages.clone(), &emplacements.moteur, None);
        if !serveur.demarrer().unwrap_or(false) {
            console.sortie("Le serveur ne démarre pas : la carte graphique est peut-être occupée.")?;
            return Ok(());
        }
        let mut interrompu = false;
        let mut afficher = |ligne: &str| {
            if !interrompu && console.sortie(ligne).is_err() {
                interrompu = true;
            }
        };
        let resultat = banc_generateur::qualifier(
            &serveur,
            budgets,
            &banc_generateur::CADRES,
            banc_generateur::REPETITIONS,
            &mut afficher,
            bibliotheque::charger()?,
        )?;
        if interrompu {
            return Err(Interrompu.into());
        }
        resultat
        // le serveur s'arrête ici
    };
    banc_generateur::enregistrer(&emplacements.donnees, budget, &essais, &maintenant)
        .map_err(|e| ErreurJeu::Moteur(e.to_string()))?;
    console.sortie(&format!(
        "Détail : {}",
        emplacements.donnees.join(banc_generateur::DETAIL).display()
    ))?;
    console.sortie(&match budget {
        Some(b) => format!("Générateur retenu : réflexion {b} jetons."),
        None => "Aucun budget ne passe : le jeu gardera celui du MJ pour créer les campagnes.".to_string(),
    })?;
    Ok(())
}

#[cfg(test)]
mod tests;
