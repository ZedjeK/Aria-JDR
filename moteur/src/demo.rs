//! Démo jouable en ligne de commande : une ruelle de Néo-Tokyo.
//!
//! Tu joues Kaito, le Netrunner ; un MJ scripté joue les deux gangers. Elle se joue par une [`Console`] : la 0.3 la
//! lançait avec `python -m aria.demo`, entrée et sortie standard.

use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use indexmap::IndexMap;
use thiserror::Error;

use crate::combat::{
    ActionImpossible, BudgetRound, Combat, Combattant, Couvert, Defense, FichePnj, OptionsAttaque,
    OptionsCombat, Partage, RapportAttaque, TypeAction, laisser_pour_mort, partager, tester_embuscade,
};
use crate::console::{Console, Interrompu};
use crate::des::Des;
use crate::equipement::Recharge;
use crate::personnage::{Caracteristique, CompetenceInconnue, DEBUTANT, Etat, Personnage};
use crate::progression;
use crate::resolution::{Issue, Resultat};
use crate::sante_mentale::{self, Choc};
use crate::sauvegarde::{Partie, sauvegarder};
use crate::soins::{self, Repos, SoinImpossible};
use crate::temps::{Moment, Periode};
use crate::univers::{
    CreationImpossible, FicheCreation, Introuvable, Univers, UniversInvalide, univers_etalon,
};

/// L'univers de la démo, parmi les univers étalons.
pub const UNIVERS: &str = "cyberpunk.json";
/// Le fichier de la sauvegarde, dans le dossier des données.
pub const SAUVEGARDE: &str = "demo_kaito.json";
pub const ROUNDS_MAX: i32 = 30;

/// Les combattants de la ruelle, par leur indice dans le combat (l'ordre où ils y entrent).
const KAITO: usize = 0;
const COUTEAU: usize = 1;
const TIREUR: usize = 2;

/// La fiche de Kaito pour la démo (`KAITO` de la 0.3) : le Netrunner de REGLES.md 5, et sa sœur Yuna.
pub fn fiche_kaito() -> FicheCreation {
    use Caracteristique::*;
    let points = |liste: &[(&str, i32)]| -> IndexMap<String, i32> {
        liste.iter().map(|(n, v)| (n.to_string(), *v)).collect()
    };
    FicheCreation {
        nom: "Kaito".into(),
        caracteristiques: [
            (Force, 35),
            (Constitution, 45),
            (Dexterite, 60),
            (Intelligence, 75),
            (Volonte, 50),
            (Presence, 35),
        ]
        .into_iter()
        .collect(),
        points_parcours: points(&[
            ("Technologie", 70),
            ("Investigation", 45),
            ("Sécurité", 50),
            ("Perception", 25),
            ("Discrétion", 30),
            ("Artisanat", 40),
            ("Tromperie", 25),
            ("Esquive", 15),
        ]),
        points_personnels: points(&[
            ("Armes à distance", 30),
            ("Esquive", 5),
            ("Pilotage", 20),
            ("Perspicacité", 30),
            ("Athlétisme", 15),
        ]),
        motivation: "Effacer sa dette envers une corpo".into(),
        lien: "Sa petite sœur Yuna, sa seule famille".into(),
        defaut: "Fait trop confiance aux machines".into(),
    }
}

/// Un jet raconté : « 07 pour 45 : réussite ».
pub fn jet(resultat: &Resultat) -> String {
    format!(
        "{:02} pour {} : {}",
        resultat.jet,
        resultat.valeur,
        resultat.degre.libelle()
    )
}

/// `str()` d'un entier facultatif de la 0.3 (« None » quand il manque).
fn ou_none(valeur: Option<i64>) -> String {
    valeur.map_or_else(|| "None".to_string(), |v| v.to_string())
}

/// Ce qui arrête la démo : le joueur, ou une règle que la démo n'a pas su respecter (la 0.3 levait l'exception).
#[derive(Debug, Error)]
pub enum ErreurDemo {
    #[error(transparent)]
    Interrompu(#[from] Interrompu),
    #[error(transparent)]
    Action(#[from] ActionImpossible),
    #[error(transparent)]
    Soin(#[from] SoinImpossible),
    #[error(transparent)]
    Univers(#[from] UniversInvalide),
    #[error(transparent)]
    Creation(#[from] CreationImpossible),
    #[error(transparent)]
    Introuvable(#[from] Introuvable),
    #[error(transparent)]
    Competence(#[from] CompetenceInconnue),
    #[error("La sauvegarde a échoué : {0}")]
    Sauvegarde(#[from] io::Error),
}

type R<T = ()> = Result<T, ErreurDemo>;

/// Ce que Kaito peut faire à son tour, dans le menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Geste {
    SeCouvrir,
    Viser,
    Recharger,
    Ramasser,
    Debloquer,
    Tirer(usize),
    Frapper,
}

/// Un groupe du menu : (titre, [(libellé, geste)], raison s'il n'y en a aucun).
type Groupe = (&'static str, Vec<(String, Geste)>, String);

/// La démo : la ruelle, le combat, l'après-combat, la nuit et la fin de session.
pub struct Demo<'c> {
    console: &'c mut dyn Console,
    /// Les dés de la démo, hors combat ; le combat les emprunte et les garde jusqu'à la fin.
    des: Des,
    pub chemin_sauvegarde: PathBuf,
    pub univers: Univers,
    pub kaito: Partage<Personnage>,
    pub moment: Moment,
    pub a_frole_la_mort: bool,
    pub combat: Option<Combat>,
    a_couvert: bool,
    au_contact: bool,
}

impl<'c> Demo<'c> {
    /// Une démo avec ces dés, jouée sur cette console, sauvegardée dans ce fichier.
    pub fn new(des: Des, console: &'c mut dyn Console, chemin_sauvegarde: &Path) -> R<Self> {
        let univers = univers_etalon(UNIVERS, false)?;
        let kaito = univers.creer_personnage("Netrunner", &[], DEBUTANT, &fiche_kaito())?;
        Ok(Self {
            console,
            des,
            chemin_sauvegarde: chemin_sauvegarde.to_path_buf(),
            univers,
            kaito: partager(kaito),
            moment: Moment::new(1, Periode::ApresMidi),
            a_frole_la_mort: false,
            combat: None,
            a_couvert: false,
            au_contact: false,
        })
    }

    // --- Outils ----------------------------------------------------------------------------------------------

    fn dire(&mut self, texte: &str) -> R {
        Ok(self.console.sortie(texte)?)
    }

    fn choisir(&mut self, question: &str, options: &[String]) -> R<usize> {
        self.dire(question)?;
        for (numero, option) in options.iter().enumerate() {
            self.dire(&format!("  {}. {option}", numero + 1))?;
        }
        self.lire_choix(options.len())
    }

    /// Lit un numéro entre 1 et `nombre` et renvoie son indice (à partir de 0).
    fn lire_choix(&mut self, nombre: usize) -> R<usize> {
        loop {
            let reponse = self.console.entree("> ")?;
            let reponse = reponse.trim();
            if !reponse.is_empty()
                && reponse.chars().all(|c| c.is_ascii_digit())
                && let Ok(n) = reponse.parse::<usize>()
                && (1..=nombre).contains(&n)
            {
                return Ok(n - 1);
            }
            self.dire(&format!("Tape un nombre entre 1 et {nombre}."))?;
        }
    }

    fn nom(&self, competence: &str) -> String {
        self.univers.nom_affiche(competence).to_string()
    }

    /// Les dés en jeu : ceux du combat dès qu'il est ouvert.
    fn des(&mut self) -> &mut Des {
        match &mut self.combat {
            Some(combat) => &mut combat.des,
            None => &mut self.des,
        }
    }

    fn combat(&self) -> R<&Combat> {
        self.combat
            .as_ref()
            .ok_or_else(|| ActionImpossible("Pas de combat en cours.".to_string()).into())
    }

    fn combat_mut(&mut self) -> R<&mut Combat> {
        self.combat
            .as_mut()
            .ok_or_else(|| ActionImpossible("Pas de combat en cours.".to_string()).into())
    }

    fn combattant(&self, qui: usize) -> R<&Combattant> {
        self.combat()?
            .combattant(qui)
            .ok_or_else(|| ActionImpossible(format!("Pas de combattant n° {qui} dans ce combat.")).into())
    }

    fn combattant_mut(&mut self, qui: usize) -> R<&mut Combattant> {
        self.combat_mut()?
            .combattant_mut(qui)
            .ok_or_else(|| ActionImpossible(format!("Pas de combattant n° {qui} dans ce combat.")).into())
    }

    fn etat_kaito(&self) -> Etat {
        self.kaito.borrow().etat
    }

    fn raconter(&mut self, rapport: &RapportAttaque) -> R {
        self.dire(&format!(
            "  {} attaque : {}.",
            rapport.attaquant,
            jet(&rapport.attaque)
        ))?;
        if let Some(defense) = &rapport.defense {
            self.dire(&format!("  {} se défend : {}.", rapport.cible, jet(defense)))?;
        }
        if let Some(touche) = &rapport.touche {
            let armure = if rapport.protection != 0 {
                format!(", l'armure en arrête {}", rapport.protection)
            } else {
                String::new()
            };
            let (pv_avant, pv_apres) = rapport
                .blessure
                .as_ref()
                .map_or((0, 0), |b| (b.pv_avant, b.pv_apres));
            self.dire(&format!(
                "  → {touche} est touché : {} dégâts{armure}. PV {pv_avant} → {pv_apres}.",
                rapport.degats_bruts
            ))?;
            if let Some(b) = &rapport.blessure {
                if b.blessure_grave {
                    self.dire("  → BLESSURE GRAVE !")?;
                }
                if let Some(test) = &b.test_constitution {
                    self.dire(&format!("  → Test de Constitution : {}.", jet(test)))?;
                }
                if b.etat != Etat::Actif {
                    self.dire(&format!("  → {touche} est {}.", b.etat.valeur()))?;
                }
            }
        } else if rapport.issue == Issue::Defenseur {
            self.dire("  → Le coup est évité.")?;
        } else {
            self.dire("  → Raté.")?;
        }
        for effet in &rapport.effets {
            self.dire(&format!("  → {effet}"))?;
        }
        Ok(())
    }

    // --- La partie -------------------------------------------------------------------------------------------

    /// Joue la démo de bout en bout.
    pub fn jouer(&mut self) -> R {
        let (nom, cadre) = (self.univers.nom.clone(), self.univers.cadre.clone());
        self.dire(&format!("=== {nom} ==="))?;
        self.dire(&cadre)?;
        let (presentation, fiche) = {
            let k = self.kaito.borrow();
            (
                format!(
                    "\nTu es {}, netrunner. {} PV, {} en Santé mentale, {} points de destin.",
                    k.nom, k.pv, k.sm, k.points_destin
                ),
                format!(
                    "Motivation : {}. Lien : {}. Défaut : {}.",
                    k.motivation, k.lien, k.defaut
                ),
            )
        };
        self.dire(&presentation)?;
        self.dire(&fiche)?;
        self.dire(
            "\nFin d'après-midi. La pluie fait grésiller les néons. Tu coupes par une ruelle pour rentrer à ta \
             planque, ton pistolet Arasaka sous la veste…",
        )?;
        self.combattre()?;
        if self.etat_kaito() == Etat::Mort {
            self.dire("\nKaito est mort dans une ruelle de Néo-Tokyo. Fin de la partie.")?;
            return Ok(());
        }
        self.apres_combat()?;
        self.nuit()?;
        self.fin_de_session()
    }

    // --- Le combat -------------------------------------------------------------------------------------------

    fn combattre(&mut self) -> R {
        let u = &self.univers;
        let k = Combattant::nouveau(
            Rc::clone(&self.kaito),
            "joueur",
            Some(u.arme("Pistolet lourd Arasaka")?.clone()),
            Some(u.armure("Veste renforcée")?.clone()),
        );
        let couteau = Combattant::nouveau(
            FichePnj {
                dexterite: 55,
                ..FichePnj::nouvelle("Le ganger au couteau", 45, 10)
            },
            "ennemis",
            Some(u.arme("Couteau")?.clone()),
            None,
        );
        let tireur = Combattant::nouveau(
            FichePnj {
                dexterite: 50,
                ..FichePnj::nouvelle("Le tireur", 40, 9)
            },
            "ennemis",
            Some(u.arme("Pistolet lourd")?.clone()),
            None,
        );
        let curseur = u.curseur;
        self.a_couvert = false;
        self.au_contact = false;

        let perception = self.kaito.borrow().competence("Perception")?;
        let embuscade = tester_embuscade(&mut self.des, perception, 45);
        let texte = format!(
            "\nDeux silhouettes t'attendaient. Leur discrétion : {}. Ta {} : {}.",
            jet(&embuscade.discretion),
            self.nom("Perception"),
            jet(&embuscade.perception)
        );
        self.dire(&texte)?;
        self.dire(if embuscade.surpris {
            "Ils te tombent dessus par surprise ! Tu perds ton premier round."
        } else {
            "Tu les as repérés à temps : un type avec un couteau, et un tireur derrière une voiture."
        })?;
        let des = std::mem::replace(&mut self.des, Des::truques(&[]));
        let options = OptionsCombat {
            curseur,
            surpris: if embuscade.surpris {
                vec![KAITO]
            } else {
                Vec::new()
            },
            ..OptionsCombat::default()
        };
        self.combat = Some(Combat::nouveau(des, vec![k, couteau, tireur], options));

        while self.combat()?.round <= ROUNDS_MAX {
            let (round, k) = (self.combat()?.round, self.combattant(KAITO)?);
            let balles = if k.arme.is_some() {
                ou_none(k.munitions_restantes())
            } else {
                "0".to_string()
            };
            let (pv, pv_max) = {
                let kaito = self.kaito.borrow();
                (kaito.pv, kaito.pv_max())
            };
            let couvert = if self.a_couvert { ", à couvert" } else { "" };
            self.dire(&format!(
                "\n— Round {round} — Kaito : {pv}/{pv_max} PV, {balles} balles{couvert}"
            ))?;
            for combattant in self.combat()?.ordre.clone() {
                if self.combat_fini()? {
                    break;
                }
                match combattant {
                    KAITO => self.tour_kaito()?,
                    COUTEAU => self.tour_couteau()?,
                    _ => self.tour_tireur()?,
                }
            }
            for (nom, test) in self.combat_mut()?.fin_de_round() {
                self.dire(&format!("  {nom} agonise. Constitution : {}.", jet(&test)))?;
            }
            if self.kaito.borrow().pv == 0 {
                self.a_frole_la_mort = true;
            }
            if self.proposer_destin()? {
                return Ok(());
            }
            if self.combat_fini()? {
                break;
            }
        }
        self.fin_du_combat()
    }

    fn combat_fini(&self) -> R<bool> {
        let c = self.combat()?;
        let ennemis_debout = [COUTEAU, TIREUR].into_iter().any(|g| c.peut_agir(g));
        Ok(!ennemis_debout || !self.combattant(KAITO)?.conscient())
    }

    fn tour_kaito(&mut self) -> R {
        if !self.combat()?.peut_agir(KAITO) {
            if self.combattant(KAITO)?.surpris {
                self.dire("\nTu es pris par surprise et ne peux rien faire ce round.")?;
            }
            return Ok(());
        }
        self.dire(
            "\nC'est ton tour. Rappel : 1 déplacement + 1 action simple + 1 action mineure, ou 2 déplacements + 1 \
             action mineure.",
        )?;
        while !self.combat_fini()? {
            let budget = self.combattant(KAITO)?.budget;
            let restants = [
                (budget.restants(TypeAction::Deplacement), "déplacement"),
                (budget.restants(TypeAction::Mineure), "action mineure"),
                (budget.restants(TypeAction::Simple), "action simple"),
            ];
            let restants: Vec<String> = restants
                .iter()
                .map(|(n, nom)| format!("{n} {nom}{}", if *n > 1 { "s" } else { "" }))
                .collect();
            self.dire(&format!("\nIl te reste : {}", restants.join(", ")))?;
            let mut options: Vec<Option<Geste>> = Vec::new();
            for (titre, actions, raison) in self.actions_possibles()? {
                self.dire(&format!("  [{titre}]"))?;
                if actions.is_empty() {
                    self.dire(&format!("     ({raison})"))?;
                }
                for (libelle, geste) in actions {
                    options.push(Some(geste));
                    self.dire(&format!("  {}. {libelle}", options.len()))?;
                }
            }
            if options.is_empty() {
                self.dire("  Plus rien à faire : ton tour se termine.")?;
                return Ok(());
            }
            options.push(None);
            self.dire(&format!("  {}. Finir ton tour", options.len()))?;
            let choix = self.lire_choix(options.len())?;
            match options.get(choix).copied().flatten() {
                None => return Ok(()),
                Some(geste) => self.faire(geste)?,
            }
        }
        Ok(())
    }

    /// Les actions du tour, rangées par type : (titre, [(libellé, geste)], raison s'il n'y en a aucune).
    fn actions_possibles(&self) -> R<Vec<Groupe>> {
        let c = self.combat()?;
        let k = self.combattant(KAITO)?;
        let budget = k.budget;
        let restantes = k.munitions_restantes().unwrap_or(0);
        let chargeur = k.arme.as_ref().and_then(|a| a.chargeur());
        let recharge_mineure = chargeur.is_some_and(|ch| ch.recharge == Recharge::Mineure);
        let peut_recharger = chargeur.is_some_and(|ch| restantes < ch.capacite);
        let enrayee = k.arme.is_some() && k.arme_enrayee == k.arme;

        let (mut deplacements, mut raison_deplacement) = (Vec::new(), String::new());
        if k.a_vise {
            raison_deplacement = "tu as visé : tu ne peux plus bouger ce round".into();
        } else if !budget.peut(TypeAction::Deplacement) {
            raison_deplacement = "plus de déplacement possible ce round".into();
        } else if self.a_couvert {
            raison_deplacement = "tu es déjà à couvert derrière la benne".into();
        } else {
            deplacements.push((
                "Plonger à couvert derrière une benne (le tireur aura −20)".to_string(),
                Geste::SeCouvrir,
            ));
        }

        let (mut mineures, mut raison_mineure) = (Vec::new(), "rien d'utile pour l'instant".to_string());
        if !budget.peut(TypeAction::Mineure) {
            raison_mineure = "action mineure déjà utilisée".into();
        } else {
            if k.arme.is_some() && restantes != 0 && !k.a_vise {
                if budget.utilise(TypeAction::Deplacement) != 0 {
                    raison_mineure = "viser est impossible : tu t'es déplacé ce round".into();
                } else {
                    mineures.push((
                        "Viser (+20 au tir de ce round, mais tu ne pourras plus bouger)".to_string(),
                        Geste::Viser,
                    ));
                }
            }
            if peut_recharger && recharge_mineure {
                mineures.push((
                    format!("Recharger ({restantes} balles restantes)"),
                    Geste::Recharger,
                ));
            }
            if k.arme_lachee.is_some() {
                mineures.push(("Ramasser ton arme".to_string(), Geste::Ramasser));
            }
            if enrayee {
                mineures.push(("Débloquer ton arme enrayée".to_string(), Geste::Debloquer));
            }
        }

        let (mut simples, mut raison_simple) = (Vec::new(), String::new());
        if !budget.peut(TypeAction::Simple) {
            raison_simple = if budget.utilise(TypeAction::Deplacement) == 2 {
                "tu t'es déplacé deux fois"
            } else {
                "action simple déjà utilisée"
            }
            .into();
        } else if enrayee {
            raison_simple = "ton arme est enrayée : débloque-la d'abord".into();
        } else if k.arme.is_some() && restantes != 0 {
            let bonus = if k.vise { " (+20, tu as visé)" } else { "" };
            for cible in [COUTEAU, TIREUR] {
                if c.peut_agir(cible) {
                    let couvert = if cible == TIREUR {
                        ", il est à couvert : −20"
                    } else {
                        ""
                    };
                    let nom = self.combattant(cible)?.nom().to_lowercase();
                    simples.push((format!("Tirer sur {nom}{bonus}{couvert}"), Geste::Tirer(cible)));
                }
            }
        } else if k.arme.is_some() {
            raison_simple = "chargeur vide : recharge d'abord".into();
        } else if self.au_contact && c.peut_agir(COUTEAU) {
            simples.push((
                "Frapper le ganger au couteau à mains nues".to_string(),
                Geste::Frapper,
            ));
        } else {
            raison_simple = "tu n'as plus d'arme et personne à portée de poing".into();
        }
        if budget.peut(TypeAction::Simple) && peut_recharger && !recharge_mineure {
            simples.push(("Recharger".to_string(), Geste::Recharger));
        }

        Ok(vec![
            ("Déplacement", deplacements, raison_deplacement),
            ("Action mineure", mineures, raison_mineure),
            ("Action simple", simples, raison_simple),
        ])
    }

    fn faire(&mut self, geste: Geste) -> R {
        match geste {
            Geste::SeCouvrir => {
                self.combat_mut()?.deplacer(KAITO, None)?;
                self.a_couvert = true;
                self.dire("  Tu plonges derrière une benne. Le tireur aura du mal à t'atteindre.")
            }
            Geste::Viser => Ok(self.combat_mut()?.viser(KAITO)?),
            Geste::Recharger => {
                self.combat_mut()?.recharger(KAITO)?;
                let balles = ou_none(self.combattant(KAITO)?.munitions_restantes());
                self.dire(&format!("  Tu enclenches un chargeur neuf ({balles} balles)."))
            }
            Geste::Ramasser => {
                let arme = self.combattant(KAITO)?.arme_lachee.clone();
                Ok(self.combat_mut()?.degainer(KAITO, arme, false)?)
            }
            Geste::Debloquer => Ok(self.combat_mut()?.debloquer(KAITO)?),
            Geste::Tirer(cible) => {
                let couvert = if cible == TIREUR {
                    Couvert::Partiel
                } else {
                    Couvert::Aucun
                };
                let options = OptionsAttaque {
                    couvert,
                    ..OptionsAttaque::default()
                };
                let rapport = self.combat_mut()?.attaquer(KAITO, cible, options)?;
                self.raconter(&rapport)
            }
            Geste::Frapper => {
                let rapport = self
                    .combat_mut()?
                    .attaquer(KAITO, COUTEAU, OptionsAttaque::default())?;
                self.raconter(&rapport)
            }
        }
    }

    fn tour_couteau(&mut self) -> R {
        if !self.combat()?.peut_agir(COUTEAU) {
            return Ok(());
        }
        self.remettre_en_etat(COUTEAU)?;
        if !self.au_contact {
            self.combat_mut()?.deplacer(COUTEAU, None)?;
            self.au_contact = true;
            self.dire("\nLe ganger au couteau fonce sur toi, lame en avant !")?;
        } else {
            self.dire("\nLe ganger au couteau frappe encore !")?;
        }
        let mut defense = None;
        let round = self.combat()?.round;
        let k = self.combattant(KAITO)?;
        if k.conscient() && !(k.surpris && round == 1) {
            let options = [
                format!("Esquiver ({} %)", k.valeur("Esquive")?),
                format!("Riposter ({} %)", k.valeur("Corps à corps")?),
            ];
            let choix = self.choisir("Comment réagis-tu ?", &options)?;
            defense = Some(if choix == 0 {
                Defense::Esquive
            } else {
                Defense::Riposte
            });
        }
        let options = OptionsAttaque {
            defense,
            ..OptionsAttaque::default()
        };
        let rapport = self.combat_mut()?.attaquer(COUTEAU, KAITO, options)?;
        self.raconter(&rapport)
    }

    fn tour_tireur(&mut self) -> R {
        if !self.combat()?.peut_agir(TIREUR) {
            return Ok(());
        }
        let g = self.combattant(TIREUR)?;
        if g.arme.is_some() && g.arme_enrayee == g.arme {
            self.combat_mut()?.debloquer(TIREUR)?;
            self.dire("\nLe tireur jure en désenrayant son arme.")?;
        }
        self.remettre_en_etat(TIREUR)?;
        if self.combattant(TIREUR)?.munitions_restantes() == Some(0) {
            self.combat_mut()?.recharger(TIREUR)?;
            self.dire("\nLe tireur recharge.")?;
        }
        self.dire(if self.a_couvert {
            "\nLe tireur fait feu sur ta benne !"
        } else {
            "\nLe tireur fait feu !"
        })?;
        let options = OptionsAttaque {
            couvert: if self.a_couvert {
                Couvert::Partiel
            } else {
                Couvert::Aucun
            },
            ..OptionsAttaque::default()
        };
        let rapport = self.combat_mut()?.attaquer(TIREUR, KAITO, options)?;
        self.raconter(&rapport)
    }

    /// Un ennemi qui a lâché son arme la reprend avant d'attaquer (une action mineure).
    fn remettre_en_etat(&mut self, ennemi: usize) -> R {
        let c = self.combattant(ennemi)?;
        if let Some(arme) = c.arme_lachee.clone() {
            let texte = format!("\n{} ramasse son arme.", c.nom());
            self.dire(&texte)?;
            self.combat_mut()?.degainer(ennemi, Some(arme), false)?;
        }
        Ok(())
    }

    /// Si Kaito vient de mourir, propose un point de destin. Renvoie vrai si la partie s'arrête.
    fn proposer_destin(&mut self) -> R<bool> {
        if self.etat_kaito() != Etat::Mort {
            return Ok(false);
        }
        let points = self.kaito.borrow().points_destin;
        if points <= 0 {
            return Ok(true);
        }
        let choix = self.choisir(
            &format!("\nKaito est mort… Dépenser un point de destin ({points} restants) ?"),
            &[
                "Oui : il est laissé pour mort".to_string(),
                "Non : c'est la fin".to_string(),
            ],
        )?;
        if choix == 1 {
            return Ok(true);
        }
        laisser_pour_mort(self.combattant_mut(KAITO)?)?;
        self.dire("  Le destin s'en mêle : Kaito respire encore, à peine. Il est laissé pour mort.")?;
        Ok(false)
    }

    fn fin_du_combat(&mut self) -> R {
        if !self.combattant(KAITO)?.conscient() && self.etat_kaito() != Etat::Mort {
            self.dire("\nTu t'effondres. Les gangers te fouillent, prennent ton pistolet et filent.")?;
            self.combattant_mut(KAITO)?.arme = None;
            let mut competences = IndexMap::new();
            competences.insert("Médecine".to_string(), 40);
            let fiche = FichePnj {
                competences,
                ..FichePnj::nouvelle("La vendeuse de ramen", 20, 8)
            };
            // Elle n'entre pas dans l'ordre du combat : elle ne fait que soigner (son budget est remis à neuf ici)
            let combat = self.combat_mut()?;
            combat
                .combattants
                .push(Combattant::nouveau(fiche, "passants", None, None));
            let vendeuse = combat.combattants.len() - 1;
            while self.etat_kaito() == Etat::Mourant {
                self.dire("Une vendeuse de ramen accourt et tente d'arrêter l'hémorragie…")?;
                let resultat = self.combat_mut()?.stabiliser(vendeuse, KAITO)?;
                self.dire(&format!("  Médecine : {}.", jet(&resultat)))?;
                for (nom, test) in self.combat_mut()?.fin_de_round() {
                    self.dire(&format!("  {nom} agonise. Constitution : {}.", jet(&test)))?;
                }
                self.combattant_mut(vendeuse)?.budget = BudgetRound::nouveau();
                if self.proposer_destin()? {
                    return Ok(());
                }
            }
            if self.etat_kaito() != Etat::Actif {
                let (moment, curseur) = (self.moment, self.univers.curseur);
                let repos = soins::reposer(
                    &mut self.kaito.borrow_mut(),
                    Repos::Court,
                    moment,
                    curseur,
                    false,
                    false,
                )?;
                self.dire(&format!(
                    "Tu reprends connaissance une demi-heure plus tard, sous la pluie (+{} PV).",
                    repos.gain
                ))?;
            }
        } else if self.combat()?.round > ROUNDS_MAX {
            self.dire("\nDes sirènes au loin : les gangers décrochent et disparaissent.")?;
        } else {
            self.dire(
                "\nLe silence retombe sur la ruelle. Il ne reste que la pluie et l'odeur de la poudre.",
            )?;
        }
        Ok(())
    }

    // --- Après le combat -------------------------------------------------------------------------------------

    fn apres_combat(&mut self) -> R {
        for ganger in [COUTEAU, TIREUR] {
            let g = self.combattant(ganger)?;
            if g.fiche.etat() == Etat::Mourant && self.etat_kaito() == Etat::Actif {
                let question = format!("\n{} agonise dans une flaque.", g.nom());
                let medecine = self.kaito.borrow().valeur("Médecine")?;
                let options = [
                    format!("Tenter de le stabiliser ({} {medecine} %)", self.nom("Médecine")),
                    "Le laisser".to_string(),
                ];
                if self.choisir(&question, &options)? == 0 {
                    // hors combat, chaque blessé a droit à son temps
                    self.combattant_mut(KAITO)?.budget = BudgetRound::nouveau();
                    let resultat = self.combat_mut()?.stabiliser(KAITO, ganger)?;
                    self.dire(&format!("  {}.", jet(&resultat)))?;
                }
                let g = self.combattant_mut(ganger)?;
                if g.fiche.etat() == Etat::Mourant {
                    g.fiche.set_etat(Etat::Mort);
                    self.dire("  Il cesse de respirer.")?;
                } else {
                    self.dire("  Il respire encore. Les secours le trouveront peut-être.")?;
                }
            }
        }

        let reglages = self.univers.reglages_mentaux();
        let mut chocs = Vec::new();
        let mort = |demo: &Self, g: usize| demo.combattant(g).map(|c| c.fiche.etat() == Etat::Mort);
        if mort(self, COUTEAU)? || mort(self, TIREUR)? {
            chocs.push(Choc::PremierMeurtre);
        }
        if self.a_frole_la_mort {
            chocs.push(Choc::FrolerLaMort);
        }
        let kaito = Rc::clone(&self.kaito);
        for choc in chocs {
            let moment = self.moment;
            let r = sante_mentale::subir_choc(
                self.des(),
                &mut kaito.borrow_mut(),
                choc,
                moment,
                &reglages,
                false,
                false,
            );
            if r.gravite.is_none() {
                continue;
            }
            let test = r.test.as_ref().map_or_else(String::new, jet);
            self.dire(&format!(
                "\n{}… Santé mentale : {test}. Tu perds {} (SM {}).",
                choc.description(),
                r.perte,
                r.sm_apres
            ))?;
            if let Some(crise) = r.crise {
                self.dire(&format!(
                    "  Crise : {} pendant {} rounds.",
                    crise.valeur(),
                    r.duree_crise
                ))?;
            }
            if let Some(trouble) = &r.trouble {
                self.dire(&format!(
                    "  Un trouble s'installe : {}.",
                    trouble.type_trouble.valeur()
                ))?;
            }
        }

        if self.kaito.borrow().blessure_grave {
            let mut competences = IndexMap::new();
            competences.insert("Médecine".to_string(), 70);
            let mut charcudoc = FichePnj {
                competences,
                ..FichePnj::nouvelle("Doc Mori, charcudoc", 20, 10)
            };
            let medecine = self.kaito.borrow().valeur("Médecine")?;
            let options = [
                "Aller voir Doc Mori, le charcudoc du quartier (Médecine 70)".to_string(),
                format!("Te recoudre toi-même ({medecine} %)"),
            ];
            let choix = self.choisir("\nTa blessure est grave. Que fais-tu ?", &options)?;
            let moment = self.moment;
            let r = if choix == 0 {
                soins::soigner(self.des(), &mut charcudoc, &mut kaito.borrow_mut(), moment)?
            } else {
                soins::se_soigner(self.des(), &mut kaito.borrow_mut(), moment)?
            };
            let pv_max = self.kaito.borrow().pv_max();
            let soignee = if r.blessure_grave_soignee {
                " La blessure est soignée : elle guérira cette nuit."
            } else {
                ""
            };
            self.dire(&format!(
                "  Médecine : {}. +{} PV ({}/{pv_max}).{soignee}",
                jet(&r.test),
                r.gain,
                r.pv_apres
            ))?;
        }
        Ok(())
    }

    fn nuit(&mut self) -> R {
        self.moment = Moment::new(1, Periode::Nuit);
        self.dire("\nLa nuit tombe sur Néo-Tokyo. Tu rentres à ta planque.")?;
        let options = [
            "Appeler Yuna, ta petite sœur".to_string(),
            "Dormir directement".to_string(),
        ];
        let choix = self.choisir("Avant de dormir :", &options)?;
        let (kaito, moment, curseur) = (Rc::clone(&self.kaito), self.moment, self.univers.curseur);
        if choix == 0 {
            let r = sante_mentale::discussion(self.des(), &mut kaito.borrow_mut(), moment, false)?;
            self.dire(&format!(
                "  Sa voix te fait du bien : +{} SM ({}).",
                r.gain, r.sm_apres
            ))?;
        }
        let r = soins::reposer(
            &mut kaito.borrow_mut(),
            Repos::Long,
            moment,
            curseur,
            false,
            false,
        )?;
        let pv_max = kaito.borrow().pv_max();
        let guerie = if r.blessure_grave_guerie {
            " Ta blessure grave est guérie."
        } else {
            ""
        };
        self.dire(&format!(
            "  Une nuit de sommeil : PV {}/{pv_max}.{guerie}",
            r.pv_apres
        ))
    }

    fn fin_de_session(&mut self) -> R {
        self.dire("\n=== Fin de session ===")?;
        let kaito = Rc::clone(&self.kaito);
        let ameliorations = progression::fin_de_session(self.des(), &mut kaito.borrow_mut());
        if ameliorations.is_empty() {
            self.dire("Aucune compétence réussie à faire progresser.")?;
        }
        for a in &ameliorations {
            let suite = if a.gain != 0 {
                format!("+{}, passe à {} !", a.gain, a.apres())
            } else {
                "pas de progrès.".to_string()
            };
            self.dire(&format!(
                "  {} {} : jet {:02} → {suite}",
                self.nom(&a.competence),
                a.avant,
                a.jet
            ))?;
        }
        let armes: Vec<String> = self
            .combattant(KAITO)?
            .arme
            .as_ref()
            .map(|a| a.nom.clone())
            .into_iter()
            .collect();
        let partie = Partie {
            moment: Moment::new(2, Periode::Matin),
            arme_en_main: armes.first().cloned(),
            armes,
            armure: Some("Veste renforcée".to_string()),
            ..Partie::nouvelle(kaito.borrow().clone(), self.univers.clone())
        };
        sauvegarder(&partie, &self.chemin_sauvegarde)?;
        let chemin = self.chemin_sauvegarde.display().to_string();
        self.dire(&format!("\nPartie sauvegardée : {chemin}"))?;
        let fin = {
            let k = kaito.borrow();
            format!(
                "Kaito : {}/{} PV, {} en Santé mentale, {} points de destin.",
                k.pv,
                k.pv_max(),
                k.sm,
                k.points_destin
            )
        };
        self.dire(&fin)
    }
}

/// Lance la démo avec des dés au hasard, sauvegardée dans le dossier des données (`main` de la 0.3) : si le joueur
/// arrête, « Partie interrompue. ».
pub fn lancer(console: &mut dyn Console, dossier_donnees: &Path) -> Result<(), ErreurDemo> {
    let chemin = dossier_donnees.join(SAUVEGARDE);
    let resultat = Demo::new(Des::nouveaux(), console, &chemin).and_then(|mut demo| demo.jouer());
    match resultat {
        Err(ErreurDemo::Interrompu(_)) => {
            let _ = console.sortie("\nPartie interrompue.");
            Ok(())
        }
        autre => autre,
    }
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::campagne::essai::DossierTemporaire;
    use crate::choix::OptionChoix;
    use crate::hasard::Hasard;
    use crate::sauvegarde::charger;

    /// Un joueur automatique : toujours la 1re option, ou au hasard (y compris des réponses invalides).
    struct Joueur {
        premier: bool,
        hasard: Hasard,
        lignes: Vec<String>,
    }

    impl Joueur {
        fn new(strategie: &str, graine: i128) -> Self {
            Self {
                premier: strategie == "premier",
                hasard: Hasard::avec_graine(graine),
                lignes: Vec::new(),
            }
        }
    }

    impl Console for Joueur {
        fn entree(&mut self, _invite: &str) -> Result<String, Interrompu> {
            if self.premier {
                return Ok("1".to_string());
            }
            let reponses = ["1", "2", "3", "4", "5", "abc", "", "0", "9"];
            Ok(self.hasard.choisir(&reponses).copied().unwrap_or("1").to_string())
        }

        fn sortie(&mut self, texte: &str) -> Result<(), Interrompu> {
            self.lignes.push(texte.to_string());
            Ok(())
        }

        fn choisir(&mut self, _titre: &str, _options: &[OptionChoix]) -> Result<usize, Interrompu> {
            Err(Interrompu) // la démo ne propose que des numéros
        }
    }

    /// Ce qu'a dit la démo, le chemin de la sauvegarde remplacé par « <chemin> », et la sauvegarde existe-t-elle.
    fn jouer(strategie: &str, graine: i128) -> (String, bool) {
        let dossier = DossierTemporaire::new();
        let chemin = dossier.chemin().join("partie.json");
        let mut joueur = Joueur::new(strategie, graine);
        Demo::new(Des::avec_graine(graine), &mut joueur, &chemin)
            .unwrap()
            .jouer()
            .unwrap();
        let texte = joueur
            .lignes
            .join("\n")
            .replace(&chemin.display().to_string(), "<chemin>");
        let existe = chemin.exists();
        if existe {
            assert_eq!(charger(&chemin).unwrap().personnage.nom, "Kaito");
        }
        (texte, existe)
    }

    fn empreinte(texte: &str) -> String {
        Sha256::digest(texte.as_bytes())
            .iter()
            .map(|o| format!("{o:02x}"))
            .collect()
    }

    // --- test_demo.py ---

    #[test]
    fn la_demo_se_joue_jusqu_au_bout() {
        for strategie in ["premier", "hasard"] {
            for graine in 0..25 {
                let (texte, existe) = jouer(strategie, graine);
                assert!(texte.contains("Néo-Tokyo 2087"));
                assert_eq!(
                    existe,
                    !texte.contains("Fin de la partie"),
                    "{strategie} {graine}"
                );
            }
        }
    }

    // --- Les déroulés de la 0.3, à la ligne près ---

    #[test]
    fn avec_la_meme_graine_la_demo_se_deroule_comme_dans_la_0_3() {
        let reference = include_str!("../tests/donnees/demo/empreintes.txt").replace("\r\n", "\n");
        let mut lues = 0;
        for ligne in reference.lines().filter(|l| !l.is_empty()) {
            let mut morceaux = ligne.split(' ');
            let (strategie, graine, attendue) = (
                morceaux.next().unwrap(),
                morceaux.next().unwrap().parse::<i128>().unwrap(),
                morceaux.next().unwrap(),
            );
            let (texte, _) = jouer(strategie, graine);
            assert_eq!(empreinte(&texte), attendue, "{strategie} {graine}");
            lues += 1;
        }
        assert_eq!(lues, 50);
        // un déroulé en entier : la vendeuse de ramen, le point de destin et le charcudoc
        let deroule = include_str!("../tests/donnees/demo/premier-21.txt").replace("\r\n", "\n");
        assert_eq!(jouer("premier", 21).0, deroule);
    }

    #[test]
    fn la_demo_interrompue_le_dit() {
        let dossier = DossierTemporaire::new();
        let mut console = crate::console::ConsoleScriptee::new(&[]);
        lancer(&mut console, dossier.chemin()).unwrap();
        assert!(console.texte().ends_with("\nPartie interrompue."));
    }
}
