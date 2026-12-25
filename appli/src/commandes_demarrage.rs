//! Les commandes qui démarrent un travail dans la partie : reprendre ou commencer une campagne, créer un personnage
//! prêt, qualifier le MJ. Chacune figure aussi dans build.rs et dans capabilities\principale.json. Ce qui se vérifie
//! d'avance (un nom, un genre, un MJ qualifié) est refusé tout de suite, comme la 0.3 ; le travail tourne ensuite
//! dans le fil de la partie, et la page le suit par ses événements.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use aria_coeur::fenetre::Etat;
use aria_moteur::banc::{self, Emplacements};
use aria_moteur::bibliotheque::GENRES;
use aria_moteur::campagne;
use aria_moteur::choix::OptionChoix;
use aria_moteur::combat_partie::ReglagesDeCombat;
use aria_moteur::console::{Console, Interrompu};
use aria_moteur::demo::{self, ErreurDemo};
use aria_moteur::jeu::{self, ErreurJeu, NouvelleCampagne};
use aria_moteur::personnage::{CRANS, DEBUTANT};
use aria_moteur::personnages;
use aria_moteur::trame::NomDeType;
use serde::Deserialize;
use serde_json::{Value, json};
use tauri::State;

use crate::gestion;
use crate::options_creation::identifiant;
use crate::partie::{Fin, Partie};
use crate::reglages_jeu;

const DEJA: &str = "Une partie ou un banc est déjà en cours : termine-le d'abord.";

/// Où le jeu trouve ses données, le serveur du MJ et les modèles.
fn emplacements_du_jeu(donnees: &Path) -> Emplacements {
    emplacements_avec(donnees, gestion::modele_retenu(donnees).as_deref())
}

/// [`emplacements_du_jeu`] avec le modèle à garder sous la main, ou aucun pour qualifier.
fn emplacements_avec(donnees: &Path, retenu: Option<&str>) -> Emplacements {
    let e = gestion::emplacements(retenu);
    Emplacements {
        donnees: donnees.to_path_buf(),
        moteur: e.moteur,
        modeles: e.modeles,
    }
}

fn verifier_le_moteur(e: &Emplacements) -> Result<(), String> {
    if e.moteur.is_file() {
        return Ok(());
    }
    Err(format!(
        "Le serveur du MJ est introuvable : {}. Range-le dans %USERPROFILE%\\.Aria\\moteurs\\llama-prism\\<version>\\, \
         ou dans %USERPROFILE%\\Aria-LLM\\llama-prism\\.",
        e.moteur.display()
    ))
}

/// Sans serveur llama ni MJ qualifié, rien ne démarre : on le dit avant de lancer le fil.
fn verifier_le_mj(e: &Emplacements) -> Result<(), String> {
    verifier_le_moteur(e)?;
    if banc::profil_valide(e).is_none() {
        return Err(
            "Pas encore de MJ qualifié sur ce PC : lance la qualification dans la page « MJ de ce PC »."
                .into(),
        );
    }
    Ok(())
}

/// Les réglages du combat à pied, tels que le joueur les a enregistrés.
fn reglages_de_combat(etat: &Etat) -> ReglagesDeCombat {
    let c = reglages_jeu::lire(&etat.dossier).combat;
    ReglagesDeCombat::depuis_json(&json!({
        "recit": c.recit,
        "pv_exacts": c.pv_exacts,
        "choisir_sa_defense": c.choisir_sa_defense,
        "pnj_par_le_llm": c.pnj_par_le_llm,
    }))
}

/// Ce qu'une erreur du jeu devient pour la partie : l'arrêt demandé par le joueur n'en est pas une.
fn fin_du_jeu(resultat: Result<(), ErreurJeu>) -> Fin {
    match resultat {
        Ok(()) => Fin::Terminee,
        Err(ErreurJeu::Interrompu(_)) => Fin::Interrompue,
        Err(erreur) => Fin::Erreur(erreur.to_string()),
    }
}

/// La console de la partie, prêtée au jeu qui la veut partagée (le combat et la table s'en servent ensemble).
struct Pretee<'a>(&'a mut dyn Console);

impl Console for Pretee<'_> {
    fn sortie(&mut self, texte: &str) -> Result<(), Interrompu> {
        self.0.sortie(texte)
    }
    fn entree(&mut self, invite: &str) -> Result<String, Interrompu> {
        self.0.entree(invite)
    }
    fn sait_choisir(&self) -> bool {
        self.0.sait_choisir()
    }
    fn choisir(&mut self, titre: &str, options: &[OptionChoix]) -> Result<usize, Interrompu> {
        self.0.choisir(titre, options)
    }
    fn poser_la_carte(&mut self, vue: Option<Value>) {
        self.0.poser_la_carte(vue);
    }
    fn poser_le_combat(&mut self, vue: Option<Value>) {
        self.0.poser_le_combat(vue);
    }
    fn noter(&mut self, genre: &str, bilan: &str) {
        self.0.noter(genre, bilan);
    }
}

fn jouer<F>(console: &mut dyn Console, travail: F) -> Fin
where
    F: FnOnce(Rc<RefCell<dyn Console + '_>>) -> Result<(), ErreurJeu>,
{
    let partagee: Rc<RefCell<dyn Console + '_>> = Rc::new(RefCell::new(Pretee(console)));
    fin_du_jeu(travail(partagee))
}

#[tauri::command]
pub fn reprendre_campagne(
    etat: State<'_, Etat>,
    partie: State<'_, Arc<Partie>>,
    nom: String,
) -> Result<(), String> {
    let donnees = etat.dossier.racine().to_path_buf();
    // un nom n'est jamais un chemin : seulement un élément de la liste du moteur
    let noms = campagne::noms(&donnees).map_err(|e| format!("lecture des campagnes impossible : {e}"))?;
    if !noms.contains(&nom) {
        return Err("Cette campagne n'existe pas.".to_string());
    }
    if partie.active() {
        return Err(DEJA.to_string());
    }
    let emplacements = emplacements_du_jeu(&donnees);
    verifier_le_mj(&emplacements)?;
    let reglages = reglages_de_combat(&etat);
    let titre = format!("Campagne « {nom} »");
    partie
        .demarrer("campagne", &titre, Some(nom.clone()), move |console| {
            jouer(console, |c| jeu::reprendre(&emplacements, &nom, reglages, c))
        })
        .map_err(|_| DEJA.to_string())
}

/// Ce que le joueur choisit pour une nouvelle campagne (le formulaire de la 0.3).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DemandeNouvelle {
    pub nom: String,
    pub genre: String,
    #[serde(default)]
    pub univers: String,
    #[serde(default)]
    pub cadre: String,
    #[serde(default)]
    pub annee: Option<i64>,
    #[serde(default)]
    pub surprends_moi: bool,
    #[serde(default)]
    pub ton: String,
    #[serde(default)]
    pub magie: bool,
    #[serde(default)]
    pub r#type: String,
    /// L'identifiant d'un personnage prêt ; vide : le créer pour cette campagne.
    #[serde(default)]
    pub personnage: String,
    #[serde(default)]
    pub cran: String,
}

/// La demande, vérifiée et traduite pour le jeu : tout ce qui se refuse d'avance l'est ici.
pub fn preparer_nouvelle(donnees: &Path, d: &DemandeNouvelle) -> Result<NouvelleCampagne, String> {
    let nom = campagne::nom_valide(&d.nom).ok_or_else(|| {
        "Le nom : 40 caractères au plus, des lettres sans accent, des chiffres et des tirets.".to_string()
    })?;
    if campagne::nom_pris(donnees, &nom) {
        return Err(format!("La campagne « {nom} » existe déjà."));
    }
    if !GENRES.contains(&d.genre.as_str()) {
        return Err("Ce genre n'existe pas.".to_string());
    }
    let type_ = if d.r#type.is_empty() {
        NomDeType::Standard
    } else {
        NomDeType::depuis_valeur(&d.r#type).ok_or_else(|| "Ce type de campagne n'existe pas.".to_string())?
    };
    let mut nouvelle = NouvelleCampagne::new(&nom, &d.genre);
    nouvelle.surprends_moi = d.surprends_moi;
    nouvelle.univers = d.univers.trim().to_string();
    nouvelle.cadre = d.cadre.trim().to_string();
    nouvelle.annee = d.annee;
    nouvelle.ton = (!d.ton.is_empty()).then(|| d.ton.clone());
    nouvelle.magie = Some(d.magie);
    nouvelle.type_ = type_;
    if d.personnage.is_empty() {
        if !d.cran.is_empty() {
            if !CRANS.iter().any(|c| c.nom == d.cran) {
                return Err("Cette expérience n'existe pas.".to_string());
            }
            nouvelle.cran = Some(d.cran.clone());
        }
    } else {
        let pret = personnages::lister(donnees, Some(&d.genre))
            .into_iter()
            .find(|p| identifiant(p) == d.personnage)
            .ok_or_else(|| "Ce personnage n'existe pas pour ce genre.".to_string())?;
        nouvelle.predefini = Some(pret);
    }
    jeu::choix_de(&nouvelle).map_err(|e| e.to_string())?;
    Ok(nouvelle)
}

#[tauri::command]
pub fn nouvelle_campagne(
    etat: State<'_, Etat>,
    partie: State<'_, Arc<Partie>>,
    demande: DemandeNouvelle,
) -> Result<(), String> {
    if partie.active() {
        return Err(DEJA.to_string());
    }
    let donnees = etat.dossier.racine().to_path_buf();
    let nouvelle = preparer_nouvelle(&donnees, &demande)?;
    let emplacements = emplacements_du_jeu(&donnees);
    verifier_le_mj(&emplacements)?;
    let reglages = reglages_de_combat(&etat);
    let titre = format!("Nouvelle campagne « {} »", nouvelle.nom);
    partie
        .demarrer("campagne", &titre, Some(nouvelle.nom.clone()), move |console| {
            jouer(console, |c| {
                jeu::nouvelle_campagne(&emplacements, &nouvelle, reglages, c)
            })
        })
        .map_err(|_| DEJA.to_string())
}

/// Vérifie le genre et l'expérience demandés ; l'expérience vide vaut « débutant », comme la 0.3.
pub fn verifier_personnage(genre: &str, cran: &str) -> Result<String, String> {
    if !GENRES.contains(&genre) {
        return Err("Ce genre n'existe pas.".to_string());
    }
    let cran = if cran.is_empty() { DEBUTANT } else { cran };
    if !CRANS.iter().any(|c| c.nom == cran) {
        return Err("Cette expérience n'existe pas.".to_string());
    }
    Ok(cran.to_string())
}

/// Crée un personnage prêt pour un genre, dans la page Partie. `avec_mj` : le MJ propose le nom et la personnalité
/// (il faut alors un MJ qualifié).
#[tauri::command]
pub fn nouveau_personnage(
    etat: State<'_, Etat>,
    partie: State<'_, Arc<Partie>>,
    genre: String,
    cran: String,
    avec_mj: bool,
) -> Result<(), String> {
    let cran = verifier_personnage(&genre, &cran)?;
    if partie.active() {
        return Err(DEJA.to_string());
    }
    let emplacements = emplacements_du_jeu(etat.dossier.racine());
    if avec_mj {
        verifier_le_mj(&emplacements)?;
    }
    let titre = format!("Nouveau personnage ({genre})");
    partie
        .demarrer("personnage", &titre, None, move |console| {
            fin_du_jeu(jeu::creer_un_personnage(&emplacements, &genre, &cran, avec_mj, console).map(|_| ()))
        })
        .map_err(|_| DEJA.to_string())
}

/// Qualifie le MJ de ce PC (le banc, puis celui du générateur d'univers) : plus d'une heure. Le profil actuel n'est
/// remplacé que si un modèle passe ; interrompre le banc le laisse tel quel.
#[tauri::command]
pub fn qualifier_mj(etat: State<'_, Etat>, partie: State<'_, Arc<Partie>>) -> Result<(), String> {
    if partie.active() {
        return Err(DEJA.to_string());
    }
    // Pour qualifier, le catalogue décide : un modèle posé dans le dossier commun passe devant celui déjà retenu.
    let emplacements = emplacements_avec(etat.dossier.racine(), None);
    verifier_le_moteur(&emplacements)?;
    partie
        .demarrer("banc", "Qualification du MJ", None, move |console| {
            fin_du_jeu(jeu::qualifier_le_mj(&emplacements, console, gestion::heure_locale()).map(|_| ()))
        })
        .map_err(|_| DEJA.to_string())
}

/// La démo de la 0.3, sans MJ : Kaito contre deux gangers dans une ruelle de Néo-Tokyo, avec de vrais dés. Sa
/// sauvegarde va dans le dossier des données (`demo_kaito.json`).
#[tauri::command]
pub fn jouer_demo(etat: State<'_, Etat>, partie: State<'_, Arc<Partie>>) -> Result<(), String> {
    if partie.active() {
        return Err(DEJA.to_string());
    }
    let donnees = etat.dossier.racine().to_path_buf();
    partie
        .demarrer(
            "demo",
            "Démo : une ruelle de Néo-Tokyo",
            None,
            move |console| match demo::lancer(console, &donnees) {
                Ok(()) => Fin::Terminee,
                Err(ErreurDemo::Interrompu(_)) => Fin::Interrompue,
                Err(erreur) => Fin::Erreur(erreur.to_string()),
            },
        )
        .map_err(|_| DEJA.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dossier(std::path::PathBuf);

    impl Dossier {
        fn nouveau(nom: &str) -> Self {
            let d = std::env::temp_dir().join(format!("aria-appli-demarrage-{nom}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Self(d)
        }
    }

    impl Drop for Dossier {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn demande(nom: &str) -> DemandeNouvelle {
        DemandeNouvelle {
            nom: nom.to_string(),
            genre: "Cyberpunk".to_string(),
            univers: String::new(),
            cadre: String::new(),
            annee: None,
            surprends_moi: false,
            ton: "standard".to_string(),
            magie: false,
            r#type: "courte".to_string(),
            personnage: String::new(),
            cran: "aguerri".to_string(),
        }
    }

    #[test]
    fn le_genre_et_l_experience_sont_verifies() {
        assert_eq!(verifier_personnage("Cyberpunk", "").unwrap(), "débutant");
        assert_eq!(verifier_personnage("Cyberpunk", "vétéran").unwrap(), "vétéran");
        assert!(verifier_personnage("Western spatial", "").is_err());
        assert!(verifier_personnage("Cyberpunk", "légende").is_err());
    }

    #[test]
    fn l_arret_du_joueur_n_est_pas_une_erreur() {
        assert_eq!(fin_du_jeu(Ok(())), Fin::Terminee);
        assert_eq!(
            fin_du_jeu(Err(ErreurJeu::Interrompu(Interrompu))),
            Fin::Interrompue
        );
        assert_eq!(
            fin_du_jeu(Err(ErreurJeu::Refus("non".to_string()))),
            Fin::Erreur("non".to_string())
        );
    }

    #[test]
    fn une_demande_valide_devient_une_nouvelle_campagne() {
        let d = Dossier::nouveau("valide");
        let n = preparer_nouvelle(&d.0, &demande("osaka")).unwrap();
        assert_eq!(n.nom, "osaka");
        assert_eq!(n.type_, NomDeType::Courte);
        assert_eq!(n.cran.as_deref(), Some("aguerri"));
        assert!(n.predefini.is_none());
    }

    #[test]
    fn un_personnage_pret_se_prend_par_son_identifiant() {
        let d = Dossier::nouveau("pret");
        let n = preparer_nouvelle(
            &d.0,
            &DemandeNouvelle {
                personnage: "livre".to_string(),
                ..demande("kobe")
            },
        )
        .unwrap();
        assert!(n.predefini.is_some());
        let refus = preparer_nouvelle(
            &d.0,
            &DemandeNouvelle {
                personnage: r"..\x.json".to_string(),
                ..demande("kobe")
            },
        );
        assert_eq!(refus.unwrap_err(), "Ce personnage n'existe pas pour ce genre.");
    }

    #[test]
    fn ce_qui_se_refuse_d_avance_l_est() {
        let d = Dossier::nouveau("refus");
        assert!(
            preparer_nouvelle(&d.0, &demande("Ôsaka"))
                .unwrap_err()
                .starts_with("Le nom")
        );
        // Une création arrêtée avant son univers ne bloque pas son nom
        let osaka = campagne::racine(&d.0).join("osaka");
        std::fs::create_dir_all(&osaka).unwrap();
        std::fs::write(osaka.join("campagne.json"), "{}").unwrap();
        assert!(preparer_nouvelle(&d.0, &demande("osaka")).is_ok());
        std::fs::write(osaka.join("univers.json"), "{}").unwrap();
        assert!(
            preparer_nouvelle(&d.0, &demande("osaka"))
                .unwrap_err()
                .contains("existe déjà")
        );
        let genre = DemandeNouvelle {
            genre: "Western".to_string(),
            ..demande("a")
        };
        assert_eq!(
            preparer_nouvelle(&d.0, &genre).unwrap_err(),
            "Ce genre n'existe pas."
        );
        let type_ = DemandeNouvelle {
            r#type: "éternelle".to_string(),
            ..demande("a")
        };
        assert_eq!(
            preparer_nouvelle(&d.0, &type_).unwrap_err(),
            "Ce type de campagne n'existe pas."
        );
        let cran = DemandeNouvelle {
            cran: "légende".to_string(),
            ..demande("a")
        };
        assert_eq!(
            preparer_nouvelle(&d.0, &cran).unwrap_err(),
            "Cette expérience n'existe pas."
        );
        let ton = DemandeNouvelle {
            ton: "grotesque".to_string(),
            ..demande("a")
        };
        assert!(preparer_nouvelle(&d.0, &ton).is_err());
    }

    #[test]
    fn sans_serveur_ni_mj_rien_ne_demarre() {
        let d = Dossier::nouveau("mj");
        let e = Emplacements {
            donnees: d.0.clone(),
            moteur: d.0.join("absent.exe"),
            modeles: d.0.clone(),
        };
        assert!(verifier_le_moteur(&e).unwrap_err().contains("introuvable"));
        let e = Emplacements {
            moteur: std::env::current_exe().unwrap(),
            ..e
        };
        assert!(
            verifier_le_mj(&e)
                .unwrap_err()
                .contains("Pas encore de MJ qualifié")
        );
    }
}
