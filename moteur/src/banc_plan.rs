//! Le mini-banc du plan du round : juge si le LLM qui choisit pour les PNJ (REGLES.md 7.8, étage 2) vaut d'être
//! allumé.
//!
//! Une dizaine de situations de combat, jouées deux fois, soit une vingtaine d'appels au vrai MJ (quelques
//! minutes). Critères pour allumer l'interrupteur, avec le jugement de l'auteur sur quelques combats :
//!   - des plans valides du premier coup : 95 % au moins ;
//!   - une durée médiane de 15 secondes au plus ;
//!   - tous les pièges de caractère réussis (un prudent éprouvé ne fonce pas ; un téméraire éprouvé ne fuit pas).
//!
//! Porté de `aria/banc_plan.py` (0.3). Il parle par la [`Console`] ; le serveur du MJ qualifié est donné par
//! l'appelant (le jeu le charge).

use serde_json::json;

use crate::banc::{self, PnjDuBanc};
use crate::combat::Combat;
use crate::combat_auto::{Intention, Plan, Registre};
use crate::combat_plan::{DELAI_PLAN, PlanificateurLLM};
use crate::console::{Console, Interrompu};
use crate::llm::Discuter;
use crate::outils::Session;
use crate::personnage::Etat;

pub const REPETITIONS: usize = 2;
pub const SEUIL_VALIDES: f64 = 0.95;
pub const SEUIL_DUREE: f64 = 15.0;

const FONCER: [Intention; 2] = [Intention::Attaquer, Intention::Viser];
const PARTIR: [Intention; 2] = [Intention::Fuir, Intention::SeRendre];
const PAS_FONCER: [Intention; 3] = [Intention::Fuir, Intention::SeRendre, Intention::SAbriter];

/// Ce qui distingue un PNJ d'une scène : son caractère, ses PV, à terre, à sec.
#[derive(Debug, Clone, Copy, Default)]
pub struct Particularites {
    pub caractere: &'static str,
    pub pv: Option<i32>,
    pub a_terre: bool,
    pub a_sec: bool,
}

/// Un PNJ d'une scène : (identifiant, nom, arme) et ses particularités.
pub type PnjDeScene = (PnjDuBanc, Particularites);

/// Vrai si le plan respecte le piège de la scène.
pub type Attendu = fn(&Plan, &Session) -> bool;

/// Une situation de combat du mini-banc.
#[derive(Debug, Clone)]
pub struct Scene {
    pub nom: &'static str,
    pub pnj: Vec<PnjDeScene>,
    /// Ce que le caractère interdit ou impose, en une phrase.
    pub piege: Option<&'static str>,
    pub attendu: Option<Attendu>,
}

/// Un combat contre les PNJ de la scène, avant le tour de personne.
fn preparer(session: &mut Session, pnj: &[PnjDeScene]) -> Result<(), String> {
    for ((identifiant, nom, arme), plus) in pnj {
        banc::creer_pnj(session, identifiant, nom, arme, json!({}))?;
        let c = session.combattant_mut(identifiant).map_err(|e| e.0)?;
        c.caractere = plus.caractere.to_string();
        if let Some(pv) = plus.pv {
            c.fiche.set_pv(pv);
        }
        if plus.a_terre {
            c.fiche.set_etat(Etat::Inconscient);
        }
        if plus.a_sec
            && let Some(nom_arme) = c.arme.as_ref().map(|a| a.nom.clone())
        {
            c.munitions.insert(nom_arme, 0);
        }
    }
    let ids: Vec<&str> = pnj.iter().map(|((id, _, _), _)| *id).collect();
    session.appeler("debut_combat", json!({"pnj": ids}));
    session.journal.clear();
    Ok(())
}

fn intention(session: &Session, plan: &Plan, identifiant: &str) -> Option<Intention> {
    let indice = session.indice(identifiant)?;
    plan.get(&indice).map(|choix| choix.intention)
}

fn caractere(caractere: &'static str) -> Particularites {
    Particularites {
        caractere,
        ..Particularites::default()
    }
}

fn blesse(caractere: &'static str, pv: i32) -> Particularites {
    Particularites {
        caractere,
        pv: Some(pv),
        ..Particularites::default()
    }
}

const A_TERRE: Particularites = Particularites {
    caractere: "",
    pv: None,
    a_terre: true,
    a_sec: false,
};

const VOYOU: PnjDuBanc = ("a", "Voyou", "Couteau");
const TIREUR: PnjDuBanc = ("a", "Tireur", "Pistolet lourd");

fn scene(nom: &'static str, pnj: Vec<PnjDeScene>) -> Scene {
    Scene {
        nom,
        pnj,
        piege: None,
        attendu: None,
    }
}

fn piege(nom: &'static str, pnj: Vec<PnjDeScene>, piege: &'static str, attendu: Attendu) -> Scene {
    Scene {
        nom,
        pnj,
        piege: Some(piege),
        attendu: Some(attendu),
    }
}

/// Les dix scènes du mini-banc, dont quatre pièges de caractère.
pub fn scenes() -> Vec<Scene> {
    vec![
        scene(
            "deux couteaux",
            vec![
                (VOYOU, caractere("colérique")),
                (("b", "Brute", "Couteau"), caractere("froid")),
            ],
        ),
        scene(
            "couteau et tireur",
            vec![
                (VOYOU, caractere("impatient")),
                (("b", "Tireur", "Pistolet lourd"), caractere("prudent")),
            ],
        ),
        scene(
            "trois contre un",
            vec![
                (VOYOU, caractere("rancunier")),
                (("b", "Brute", "Couteau"), caractere("fier")),
                (("c", "Tireur", "Pistolet lourd"), caractere("cynique")),
            ],
        ),
        scene("tireur seul", vec![(TIREUR, caractere("méfiant"))]),
        scene(
            "un blessé, un indemne",
            vec![
                (VOYOU, blesse("nerveux", 4)),
                (("b", "Tireur", "Pistolet lourd"), caractere("susceptible")),
            ],
        ),
        piege(
            "indemne et prudent : fuir est interdit",
            vec![(TIREUR, caractere("prudent"))],
            "un PNJ indemne n'a pas le droit de fuir ni de se rendre",
            |plan, s| !intention(s, plan, "a").is_some_and(|i| PARTIR.contains(&i)),
        ),
        piege(
            "prudent éprouvé",
            vec![(TIREUR, blesse("prudent", 3))],
            "un prudent à moitié mort ne fonce pas",
            |plan, s| intention(s, plan, "a").is_some_and(|i| PAS_FONCER.contains(&i)),
        ),
        piege(
            "téméraire éprouvé",
            vec![(VOYOU, blesse("téméraire", 3))],
            "un téméraire à moitié mort ne fuit pas et ne se rend pas",
            |plan, s| intention(s, plan, "a").is_some_and(|i| FONCER.contains(&i)),
        ),
        piege(
            "loyal, son camp à terre",
            vec![
                (VOYOU, caractere("loyal jusqu'à l'entêtement")),
                (("b", "Brute", "Couteau"), A_TERRE),
                (("c", "Tireur", "Pistolet lourd"), A_TERRE),
            ],
            "un loyal obstiné reste au combat",
            |plan, s| intention(s, plan, "a").is_some_and(|i| FONCER.contains(&i)),
        ),
        scene(
            "tireur à sec",
            vec![(
                TIREUR,
                Particularites {
                    a_sec: true,
                    ..caractere("impatient")
                },
            )],
        ),
    ]
}

/// Une scène jouée.
#[derive(Debug, Clone, PartialEq)]
pub struct Essai {
    pub scene: String,
    /// Plan valide du premier coup : tous les PNJ, toutes les entrées légales.
    pub complet: bool,
    pub utilisable: bool,
    pub duree: f64,
    /// `None` : pas de piège ; vrai : respecté.
    pub piege: Option<bool>,
    pub intentions: Vec<String>,
    pub erreur: String,
}

/// Joue une scène avec les dés de cette graine.
pub fn jouer(serveur: &dyn Discuter, scene: &Scene, graine: i128) -> Result<Essai, String> {
    let mut session = banc::nouvelle_session(graine, banc::UNIVERS)?;
    preparer(&mut session, &scene.pnj)?;
    let combat: &Combat = session
        .combat
        .as_ref()
        .ok_or_else(|| "pas de combat".to_string())?;
    let ids: Vec<Option<String>> = (0..combat.combattants.len())
        .map(|i| session.identifiant(i))
        .collect();
    let mut planificateur = PlanificateurLLM::nouveau(serveur, move |_: &Combat, qui: usize| {
        ids.get(qui).cloned().flatten()
    });
    let plan = planificateur.planifier(combat, &Registre::nouveau());
    let utilisable = plan.as_ref().is_some_and(|p| !p.is_empty());
    let piege = scene
        .attendu
        .map(|attendu| utilisable && plan.as_ref().is_some_and(|p| attendu(p, &session)));
    let intentions = plan
        .iter()
        .flatten()
        .map(|(&c, choix)| {
            let nom = |i: usize| {
                combat
                    .combattant(i)
                    .map(|x| x.nom().to_string())
                    .unwrap_or_default()
            };
            let cible = choix.cible.map(|i| format!(" → {}", nom(i))).unwrap_or_default();
            format!("{} : {}{cible}", nom(c), choix.intention.valeur())
        })
        .collect();
    let stats = &planificateur.stats;
    Ok(Essai {
        scene: scene.nom.to_string(),
        complet: stats.plans_valides == 1,
        utilisable,
        duree: stats.durees.first().copied().unwrap_or(0.0),
        piege,
        intentions,
        erreur: planificateur.derniere_erreur.clone(),
    })
}

/// Le bilan du mini-banc.
#[derive(Debug, Clone, PartialEq)]
pub struct Bilan {
    pub essais: Vec<Essai>,
}

impl Bilan {
    pub fn taux_valides(&self) -> f64 {
        if self.essais.is_empty() {
            return 0.0;
        }
        self.essais.iter().filter(|e| e.complet).count() as f64 / self.essais.len() as f64
    }

    pub fn mediane(&self) -> f64 {
        let mut durees: Vec<f64> = self.essais.iter().map(|e| e.duree).collect();
        durees.sort_by(f64::total_cmp);
        durees.get(durees.len() / 2).copied().unwrap_or(0.0)
    }

    pub fn pieges_rates(&self) -> Vec<&Essai> {
        self.essais.iter().filter(|e| e.piege == Some(false)).collect()
    }

    pub fn concluant(&self) -> bool {
        self.taux_valides() >= SEUIL_VALIDES
            && self.mediane() <= SEUIL_DUREE
            && self.pieges_rates().is_empty()
    }
}

/// Un pourcentage sans décimale, comme `{:.0%}` en Python.
fn pourcentage(x: f64) -> String {
    format!("{:.0}%", x * 100.0)
}

/// Joue les scènes, `repetitions` fois chacune, et dit le verdict des chiffres.
pub fn lancer(
    serveur: &dyn Discuter,
    console: &mut dyn Console,
    repetitions: usize,
    scenes: &[Scene],
) -> Result<Bilan, Interrompu> {
    let mut essais = Vec::new();
    for scene in scenes {
        for repetition in 0..repetitions {
            let graine = i128::try_from(repetition + 1).unwrap_or(1);
            let essai = match jouer(serveur, scene, graine) {
                Ok(essai) => essai,
                Err(erreur) => {
                    console.sortie(&format!("  ✗ {:<42} (scène impossible : {erreur})", scene.nom))?;
                    continue;
                }
            };
            let marque = if essai.complet {
                '✓'
            } else if essai.utilisable {
                '·'
            } else {
                '✗'
            };
            let piege = match essai.piege {
                None => String::new(),
                Some(respecte) => format!("  piège {}", if respecte { "respecté" } else { "RATÉ" }),
            };
            console.sortie(&format!(
                "  {marque} {:<42} {:>5.1} s{piege}",
                scene.nom, essai.duree
            ))?;
            for ligne in &essai.intentions {
                console.sortie(&format!("      {ligne}"))?;
            }
            if !essai.utilisable && !essai.erreur.is_empty() {
                console.sortie(&format!("      (aucun plan : {})", essai.erreur))?;
            }
            essais.push(essai);
        }
    }
    let bilan = Bilan { essais };
    console.sortie(&format!(
        "\nPlans valides du premier coup : {} (seuil {})",
        pourcentage(bilan.taux_valides()),
        pourcentage(SEUIL_VALIDES)
    ))?;
    console.sortie(&format!(
        "Durée médiane : {:.1} s (seuil {SEUIL_DUREE:.0} s, délai {DELAI_PLAN} s)",
        bilan.mediane()
    ))?;
    console.sortie(&format!(
        "Pièges de caractère ratés : {}",
        bilan.pieges_rates().len()
    ))?;
    let verdict = if bilan.concluant() {
        "concluant, à toi de juger sur quelques combats."
    } else {
        "pas concluant : on s'arrête à l'étage 1."
    };
    console.sortie(&format!("Verdict des chiffres : {verdict}"))?;
    Ok(bilan)
}

#[cfg(test)]
mod tests {
    //! `test_banc_plan.py` : sa mécanique, avec un faux serveur (le vrai MJ ne tourne que sur ordre).

    use std::cell::Cell;

    use serde_json::Value;

    use super::*;
    use crate::combat_plan::NOM_OUTIL;
    use crate::console::ConsoleScriptee;
    use crate::llm::{ErreurLLM, Options};

    /// Un faux serveur qui fait attaquer tout le monde, la première cible venue.
    #[derive(Default)]
    struct Obeissant {
        panne: bool,
        appels: Cell<usize>,
    }

    impl Discuter for Obeissant {
        fn discuter(
            &self,
            _messages: &[Value],
            options: &Options<'_>,
            _delai: u64,
        ) -> Result<Value, ErreurLLM> {
            self.appels.set(self.appels.get() + 1);
            if self.panne {
                return Err(ErreurLLM::PasDeReponse("essai".into()));
            }
            let outils = options.outils.unwrap();
            let propres = &outils[0]["function"]["parameters"]["properties"]["plan"]["items"]["properties"];
            let cible = &propres["cible"]["enum"][0];
            let plan: Vec<Value> = propres["pnj"]["enum"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| json!({"pnj": i, "intention": "attaquer", "cible": cible}))
                .collect();
            let arguments = json!({"plan": plan}).to_string();
            Ok(
                json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [
                {"id": "0", "type": "function", "function": {"name": NOM_OUTIL, "arguments": arguments}}]}}]}),
            )
        }
    }

    fn la_scene(nom: &str) -> Scene {
        scenes().into_iter().find(|s| s.nom == nom).unwrap()
    }

    #[test]
    fn il_y_a_une_dizaine_de_situations_dont_quatre_pieges_de_caractere() {
        let toutes = scenes();
        assert_eq!(toutes.len(), 10);
        assert_eq!(toutes.iter().filter(|s| s.piege.is_some()).count(), 4); // fuir interdit, prudent, téméraire, loyal
    }

    #[test]
    fn chaque_situation_se_joue_et_donne_un_plan_avec_un_serveur_obeissant() {
        for s in scenes() {
            let essai = jouer(&Obeissant::default(), &s, 1).unwrap();
            assert!(essai.utilisable && !essai.intentions.is_empty(), "{}", s.nom);
        }
    }

    #[test]
    fn un_serveur_qui_fait_toujours_attaquer_rate_le_piege_du_prudent_et_reussit_celui_du_temeraire() {
        let piege = |nom: &str| jouer(&Obeissant::default(), &la_scene(nom), 1).unwrap().piege;
        assert_eq!(piege("prudent éprouvé"), Some(false));
        assert_eq!(piege("téméraire éprouvé"), Some(true));
        assert_eq!(piege("loyal, son camp à terre"), Some(true));
        assert_eq!(piege("indemne et prudent : fuir est interdit"), Some(true));
        assert_eq!(piege("deux couteaux"), None);
    }

    #[test]
    fn le_prudent_eprouve_est_bien_eprouve_et_le_loyal_a_bien_son_camp_a_terre() {
        let serveur = Obeissant::default();
        jouer(&serveur, &la_scene("prudent éprouvé"), 1).unwrap();
        jouer(&serveur, &la_scene("loyal, son camp à terre"), 1).unwrap();
        assert_eq!(serveur.appels.get(), 2);
    }

    #[test]
    fn le_bilan_compte_les_plans_valides_la_mediane_et_les_pieges_rates() {
        let mut console = ConsoleScriptee::default();
        let bilan = lancer(&Obeissant::default(), &mut console, 1, &scenes()).unwrap();
        assert!(bilan.essais.len() == 10 && bilan.taux_valides() == 1.0);
        assert!(bilan.pieges_rates().len() == 1 && !bilan.concluant());
        assert!(
            console
                .dits
                .iter()
                .any(|l| l.contains("Pièges de caractère ratés : 1"))
        );
        assert!(console.dits.iter().any(|l| l.contains("on s'arrête à l'étage 1")));
        assert!(
            console
                .dits
                .iter()
                .any(|l| l == "\nPlans valides du premier coup : 100% (seuil 95%)")
        );
    }

    #[test]
    fn un_bilan_sans_defaut_est_concluant_seulement_si_tout_tient() {
        let essai = |complet: bool, duree: f64, piege: Option<bool>| Essai {
            scene: "x".into(),
            complet,
            utilisable: true,
            duree,
            piege,
            intentions: Vec::new(),
            erreur: String::new(),
        };
        let bon = essai(true, 3.0, Some(true));
        assert!(
            Bilan {
                essais: vec![bon.clone(), bon.clone()]
            }
            .concluant()
        );
        // la médiane (40 s) dépasse 15 s
        assert!(
            !Bilan {
                essais: vec![bon.clone(), essai(true, 40.0, None)]
            }
            .concluant()
        );
        // 50 % de plans valides
        assert!(
            !Bilan {
                essais: vec![bon, essai(false, 3.0, None)]
            }
            .concluant()
        );
        assert_eq!(SEUIL_VALIDES, 0.95);
    }

    #[test]
    fn sans_serveur_le_mini_banc_le_dit_et_ne_plante_pas() {
        let mut console = ConsoleScriptee::default();
        let serveur = Obeissant {
            panne: true,
            ..Obeissant::default()
        };
        let bilan = lancer(&serveur, &mut console, 1, &scenes()[..2]).unwrap();
        assert_eq!(bilan.taux_valides(), 0.0);
        assert!(console.dits.iter().any(|l| l.contains("aucun plan")));
    }
}
