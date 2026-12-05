//! Le simulateur de combats : des centaines de combats à pied joués par l'IA des deux côtés, pour régler le moral,
//! le couvert et la maladresse (REGLES.md 7.2, 7.4 et 7.8) et vérifier qu'ils tiennent ce que les règles promettent.
//!
//! Chaque combat a sa propre graine : avec la même graine, les mêmes combats et les mêmes chiffres que la 0.3
//! (`python -m aria.simulateur_combat [nombre de combats] [lieux…]`).

use indexmap::IndexMap;
use thiserror::Error;

use crate::carte_combat::{self, CarteImpossible, RUELLE};
use crate::combat::{Combat, Combattant, Decor, FichePnj, Moral, OptionsCombat, Pion, ReserveCombattant};
use crate::combat_auto::{CombatAuto, Fin};
use crate::demo;
use crate::des::Des;
use crate::equipement::Armure;
use crate::inventaire::ReservePnj;
use crate::personnage::DEBUTANT;
use crate::pnj;
use crate::univers::{CreationImpossible, Introuvable, Univers, UniversInvalide, univers_etalon};

pub const UNIVERS: &str = "cyberpunk.json";
pub const BRETTEUR: &str = "bretteur";
pub const TIREUR: &str = "tireur";
pub const ARME_DU_JOUEUR: &str = "Pistolet lourd Arasaka";
pub const ARMURE_DU_JOUEUR: &str = "Veste renforcée";
/// L'arme de chaque profil d'ennemi.
pub const ARMES: [(&str, &str); 2] = [(BRETTEUR, "Machette"), (TIREUR, "Pistolet lourd")];
pub const GRAINE: i128 = 2026;
/// Le nombre de combats par scénario, par défaut.
pub const COMBATS: usize = 500;

/// Ce qui empêche de simuler : un scénario mal écrit, ou une carte qu'on n'arrive pas à dessiner.
#[derive(Debug, Error)]
pub enum ErreurSimulation {
    #[error("{0}")]
    Scenario(String),
    #[error(transparent)]
    Univers(#[from] UniversInvalide),
    #[error(transparent)]
    Creation(#[from] CreationImpossible),
    #[error(transparent)]
    Introuvable(#[from] Introuvable),
    #[error(transparent)]
    Carte(#[from] CarteImpossible),
}

fn moyenne_des(base: i32, nombre: u32, faces: u32) -> i32 {
    // des petits nombres positifs : la division entière est celle de Python
    base + (nombre * (faces + 1) / 2) as i32
}

/// `str.capitalize` de Python : la première lettre en majuscule, le reste en minuscules.
fn capitaliser(texte: &str) -> String {
    let mut lettres = texte.chars();
    match lettres.next() {
        None => String::new(),
        Some(premiere) => premiere
            .to_uppercase()
            .chain(lettres.flat_map(char::to_lowercase))
            .collect(),
    }
}

/// Un combat type : le joueur débutant (Kaito) contre des ennemis, chacun une menace et un profil.
#[derive(Debug, Clone, PartialEq)]
pub struct Scenario {
    pub nom: String,
    /// (menace, profil).
    pub ennemis: Vec<(String, String)>,
    pub decor: Decor,
    /// La carte du combat (REGLES.md 7.11) ; `None` : sans carte, comme avant.
    pub lieu: Option<String>,
}

impl Scenario {
    /// Un scénario dans une ruelle encombrée (les valeurs par défaut de la 0.3).
    pub fn new(nom: &str, ennemis: &[(&str, &str)]) -> Self {
        Self {
            nom: nom.to_string(),
            ennemis: ennemis
                .iter()
                .map(|(m, p)| (m.to_string(), p.to_string()))
                .collect(),
            decor: Decor::Encombre,
            lieu: Some(RUELLE.to_string()),
        }
    }
}

/// Les scénarios du tableau, dans l'ordre de la 0.3.
pub fn scenarios() -> Vec<Scenario> {
    use pnj::{ELITE, FAIBLE, FORTE, MOYENNE};
    vec![
        Scenario::new("un voyou faible", &[(FAIBLE, BRETTEUR)]),
        Scenario::new(
            "deux voyous moyens, un couteau et un tireur",
            &[(MOYENNE, BRETTEUR), (MOYENNE, TIREUR)],
        ),
        Scenario {
            decor: Decor::Degage,
            ..Scenario::new(
                "deux voyous moyens, à découvert",
                &[(MOYENNE, BRETTEUR), (MOYENNE, TIREUR)],
            )
        },
        Scenario::new(
            "trois voyous faibles",
            &[(FAIBLE, BRETTEUR), (FAIBLE, TIREUR), (FAIBLE, TIREUR)],
        ),
        Scenario::new("un professionnel", &[(FORTE, TIREUR)]),
        Scenario::new(
            "un professionnel et un voyou moyen",
            &[(FORTE, TIREUR), (MOYENNE, BRETTEUR)],
        ),
        Scenario::new("une élite", &[(ELITE, BRETTEUR)]),
    ]
}

/// Un ennemi moyen de sa menace (REGLES.md 15.2) : son combat, ses PV, une armure légère et son arme.
fn ennemi(
    univers: &Univers,
    numero: usize,
    menace: &str,
    profil: &str,
) -> Result<Combattant, ErreurSimulation> {
    let (rang, m) = pnj::MENACES
        .iter()
        .enumerate()
        .find(|(_, m)| m.nom == menace)
        .ok_or_else(|| ErreurSimulation::Scenario(format!("Menace inconnue : « {menace} ».")))?;
    let nom_arme = ARMES
        .iter()
        .find(|(p, _)| *p == profil)
        .map(|(_, a)| *a)
        .ok_or_else(|| ErreurSimulation::Scenario(format!("Profil inconnu : « {profil} ».")))?;
    let (base, nombre, faces) = m.combat;
    let (base_pv, faces_pv) = m.pv;
    let (base_dex, nombre_dex, faces_dex) = pnj::DEXTERITE;
    let fiche = FichePnj {
        dexterite: moyenne_des(base_dex, nombre_dex, faces_dex),
        ..FichePnj::nouvelle(
            &format!("{} {numero}", capitaliser(menace)),
            moyenne_des(base, nombre, faces),
            base_pv + faces_pv.div_ceil(2) as i32,
        )
    };
    let protection = pnj::ARMURES
        .iter()
        .find(|(classe, _)| *classe == "légère")
        .and_then(|(_, protections)| protections.get(rang).copied())
        .unwrap_or(0);
    let arme = univers.arme(nom_arme)?.clone();
    let mut combattant = Combattant::nouveau(
        fiche,
        "ennemis",
        Some(arme.clone()),
        Some(Armure::nouvelle("Armure de voyou", protection)),
    );
    combattant.reserve = Some(ReserveCombattant::Pnj(ReservePnj::nouvelle(Some(&arme), 2)));
    Ok(combattant)
}

fn joueur(univers: &Univers) -> Result<Combattant, ErreurSimulation> {
    let kaito = univers.creer_personnage("Netrunner", &[], DEBUTANT, &demo::fiche_kaito())?;
    let arme = univers.arme(ARME_DU_JOUEUR)?.clone();
    let mut joueur = Combattant::nouveau(
        kaito,
        "joueur",
        Some(arme.clone()),
        Some(univers.armure(ARMURE_DU_JOUEUR)?.clone()),
    );
    joueur.reserve = Some(ReserveCombattant::Pnj(ReservePnj::nouvelle(Some(&arme), 2)));
    Ok(joueur)
}

/// Ce que valent les combats d'un scénario.
#[derive(Debug, Clone, PartialEq)]
pub struct Bilan {
    pub scenario: Scenario,
    /// Combien de combats ont fini de chaque façon.
    pub issues: IndexMap<Fin, usize>,
    pub rounds: Vec<i32>,
    pub pv_perdus: Vec<i32>,
    /// Ce que sont devenus les ennemis, à la fin : « à terre », « parti », « rendu », « debout ».
    pub ennemis: IndexMap<String, usize>,
}

fn moyenne(valeurs: &[i32]) -> f64 {
    valeurs.iter().map(|&v| i64::from(v)).sum::<i64>() as f64 / valeurs.len() as f64
}

/// `format(x, ".0%")` de Python, dans une largeur donnée.
fn pourcent(x: f64, largeur: usize) -> String {
    format!("{:>largeur$}", format!("{:.0}%", x * 100.0))
}

/// `format(x, "g")` de Python, pour une médiane de rounds (un entier ou une demie, petit).
fn general(x: f64) -> String {
    if x.fract() == 0.0 && x.abs() < 1e15 {
        format!("{}", x as i64)
    } else {
        format!("{x}")
    }
}

impl Bilan {
    fn new(scenario: Scenario) -> Self {
        Self {
            scenario,
            issues: IndexMap::new(),
            rounds: Vec::new(),
            pv_perdus: Vec::new(),
            ennemis: IndexMap::new(),
        }
    }

    /// Le nombre de combats joués.
    pub fn combats(&self) -> usize {
        self.rounds.len()
    }

    /// La part des combats qui ont fini ainsi.
    pub fn taux(&self, issue: Fin) -> f64 {
        self.issues.get(&issue).copied().unwrap_or(0) as f64 / self.combats() as f64
    }

    /// La moyenne des rounds (`statistics.mean`).
    pub fn rounds_moyens(&self) -> f64 {
        moyenne(&self.rounds)
    }

    /// La médiane des rounds (`statistics.median`).
    pub fn rounds_mediane(&self) -> f64 {
        let mut tries = self.rounds.clone();
        tries.sort_unstable();
        let n = tries.len();
        if n == 0 {
            return f64::NAN;
        }
        let milieu = |i: usize| tries.get(i).copied().map_or(f64::NAN, f64::from);
        if n % 2 == 1 {
            milieu(n / 2)
        } else {
            (milieu(n / 2 - 1) + milieu(n / 2)) / 2.0
        }
    }

    /// Les PV que perd le joueur, en moyenne.
    pub fn pv_perdus_moyens(&self) -> f64 {
        moyenne(&self.pv_perdus)
    }

    fn ennemis_devenus(&self, devenir: &str) -> usize {
        self.ennemis.get(devenir).copied().unwrap_or(0)
    }

    /// La ligne du tableau.
    pub fn ligne(&self) -> String {
        let total = match self.ennemis.values().sum::<usize>() {
            0 => 1,
            n => n,
        } as f64;
        let part = |devenir: &str| self.ennemis_devenus(devenir) as f64 / total;
        format!(
            "{:<46} victoire {}  défaite {}  rounds {:4.1} (méd. {})  PV perdus {:4.1}  ennemis : à terre {} partis {} \
             rendus {}",
            self.scenario.nom,
            pourcent(self.taux(Fin::Victoire), 4),
            pourcent(self.taux(Fin::Defaite), 4),
            self.rounds_moyens(),
            general(self.rounds_mediane()),
            self.pv_perdus_moyens(),
            pourcent(part("à terre"), 3),
            pourcent(part("parti"), 3),
            pourcent(part("rendu"), 3),
        )
    }
}

fn devenir_de(ennemi: &Combattant) -> &'static str {
    match ennemi.moral {
        Moral::Parti => "parti",
        Moral::Rendu => "rendu",
        _ if !ennemi.conscient() => "à terre",
        _ => "debout",
    }
}

/// Joue `combats` combats du scénario, l'IA menant tout le monde. Le combat n° `i` a la graine `graine + i`.
pub fn simuler(scenario: &Scenario, combats: usize, graine: i128) -> Result<Bilan, ErreurSimulation> {
    let univers = univers_etalon(UNIVERS, false)?;
    let mut bilan = Bilan::new(scenario.clone());
    for numero in 0..combats {
        let mut des = Des::avec_graine(graine + numero as i128);
        let mut combattants = vec![joueur(&univers)?];
        for (i, (menace, profil)) in scenario.ennemis.iter().enumerate() {
            combattants.push(ennemi(&univers, i + 1, menace, profil)?);
        }
        let carte = match &scenario.lieu {
            None => None,
            Some(lieu) => {
                let pions: Vec<Pion> = combattants
                    .iter()
                    .enumerate()
                    .map(|(i, c)| Pion::nouveau(i, c.nom()))
                    .collect();
                let (joueurs, ennemis) = pions.split_at(1);
                Some(carte_combat::ouvrir(
                    lieu,
                    scenario.decor,
                    &mut des,
                    joueurs,
                    ennemis,
                    false,
                )?)
            }
        };
        let options = OptionsCombat {
            curseur: univers.curseur,
            tour_par_tour: true,
            decor: scenario.decor,
            carte,
            ..OptionsCombat::default()
        };
        let pv_depart = combattants.first().map_or(0, |j| j.fiche.pv());
        let mut auto = CombatAuto::nouveau(Combat::nouveau(des, combattants, options)).menant(|_| true);
        let mut dernier_round = 1;
        while auto.fin() == Fin::EnCours {
            let tours = auto.avancer(None);
            let Some(dernier) = tours.last() else {
                break; // garde-fou : plus personne ne peut agir
            };
            dernier_round = dernier.round;
        }
        *bilan.issues.entry(auto.fin()).or_insert(0) += 1;
        bilan.rounds.push(dernier_round);
        let combat = &auto.combat;
        bilan
            .pv_perdus
            .push(pv_depart - combat.combattant(0).map_or(0, |j| j.fiche.pv()));
        for ennemi in combat.combattants.iter().skip(1) {
            *bilan.ennemis.entry(devenir_de(ennemi).to_string()).or_insert(0) += 1;
        }
    }
    Ok(bilan)
}

/// Le tableau de tous les scénarios, lieu par lieu (`main` de la 0.3) : « sans » joue sans carte, pour comparer ;
/// aucun lieu : la ruelle. Chaque ligne va à `sortie` dès qu'elle est prête.
pub fn tableau(combats: usize, lieux: &[&str], sortie: &mut dyn FnMut(&str)) -> Result<(), ErreurSimulation> {
    let lieux = if lieux.is_empty() { &[RUELLE][..] } else { lieux };
    for lieu in lieux {
        sortie(&format!("--- {lieu}"));
        for scenario in scenarios() {
            let scenario = Scenario {
                lieu: if *lieu == "sans" {
                    None
                } else {
                    Some(lieu.to_string())
                },
                ..scenario
            };
            sortie(&simuler(&scenario, combats, GRAINE)?.ligne());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;

    use super::*;
    use crate::pnj::{ELITE, FAIBLE, MOYENNE};

    fn deux_voyous() -> Scenario {
        scenarios()
            .into_iter()
            .find(|s| s.nom.starts_with("deux voyous moyens, un couteau"))
            .unwrap()
    }

    /// Les 300 combats contre deux voyous, joués une fois pour les trois tests qui les lisent.
    fn deux_voyous_300() -> &'static Bilan {
        static BILAN: OnceLock<Bilan> = OnceLock::new();
        BILAN.get_or_init(|| simuler(&deux_voyous(), 300, GRAINE).unwrap())
    }

    // --- test_simulateur_combat.py ---

    #[test]
    fn chaque_scenario_se_termine_et_compte_tous_ses_combats() {
        for scenario in scenarios() {
            let bilan = simuler(&scenario, 20, GRAINE).unwrap();
            assert!(bilan.combats() == 20 && bilan.issues.values().sum::<usize>() == 20);
            assert!(!bilan.issues.contains_key(&Fin::EnCours));
            assert!(bilan.rounds.iter().all(|r| (1..=31).contains(r)));
        }
    }

    #[test]
    fn la_simulation_est_reproductible() {
        let s = deux_voyous();
        assert_eq!(
            simuler(&s, 30, GRAINE).unwrap().rounds,
            simuler(&s, 30, GRAINE).unwrap().rounds
        );
        assert_ne!(
            simuler(&s, 30, 1).unwrap().rounds,
            simuler(&s, 30, 2).unwrap().rounds
        );
    }

    #[test]
    fn le_joueur_debutant_gagne_le_plus_souvent_contre_deux_voyous_mais_pas_toujours() {
        let bilan = deux_voyous_300();
        assert!((0.5..=0.9).contains(&bilan.taux(Fin::Victoire)));
        assert!(bilan.taux(Fin::Defaite) >= 0.1);
    }

    #[test]
    fn un_combat_contre_deux_voyous_dure_de_trois_a_cinq_rounds() {
        assert!((3.0..=5.0).contains(&deux_voyous_300().rounds_moyens()));
    }

    #[test]
    fn un_voyou_faible_ne_tient_pas_tete_a_un_debutant() {
        let bilan = simuler(&Scenario::new("faible", &[(FAIBLE, BRETTEUR)]), 200, GRAINE).unwrap();
        assert!(bilan.taux(Fin::Victoire) >= 0.9);
    }

    #[test]
    fn une_elite_est_plus_dangereuse_qu_un_voyou_moyen() {
        let moyen = simuler(&Scenario::new("moyen", &[(MOYENNE, TIREUR)]), 200, GRAINE).unwrap();
        let elite = simuler(&Scenario::new("élite", &[(ELITE, TIREUR)]), 200, GRAINE).unwrap();
        assert!(elite.taux(Fin::Victoire) < moyen.taux(Fin::Victoire));
    }

    #[test]
    fn le_moral_fait_partir_ou_rendre_des_ennemis() {
        let bilan = deux_voyous_300();
        assert!(bilan.ennemis_devenus("parti") + bilan.ennemis_devenus("rendu") > 0);
    }

    #[test]
    fn la_ligne_du_tableau_se_lit() {
        let ligne = simuler(&deux_voyous(), 10, GRAINE).unwrap().ligne();
        assert!(ligne.contains("victoire") && ligne.contains("rounds"));
    }

    #[test]
    fn les_combats_se_jouent_sur_une_ruelle_par_defaut_et_sans_carte_sur_demande() {
        assert_eq!(deux_voyous().lieu.as_deref(), Some("ruelle"));
        let sans = Scenario {
            lieu: None,
            ..deux_voyous()
        };
        let bilan = simuler(&sans, 20, GRAINE).unwrap();
        assert!(bilan.combats() == 20 && !bilan.issues.contains_key(&Fin::EnCours));
    }

    // --- Les chiffres de la 0.3 ---

    /// Pour chaque scénario (sur la ruelle, puis sans carte) : les rounds, les PV perdus et la ligne du tableau de
    /// la 0.3, sur 20 combats ; puis la ligne des 300 combats contre deux voyous.
    #[test]
    fn avec_la_meme_graine_les_chiffres_sont_ceux_de_la_0_3() {
        let reference = include_str!("../tests/donnees/simulateur_combat/bilans.txt").replace("\r\n", "\n");
        let mut attendu = reference.lines();
        let mut suivante = || attendu.next().unwrap().to_string();
        for sans_carte in [false, true] {
            for scenario in scenarios() {
                let scenario = Scenario {
                    lieu: if sans_carte { None } else { scenario.lieu.clone() },
                    ..scenario
                };
                let bilan = simuler(&scenario, 20, GRAINE).unwrap();
                let rounds: Vec<String> = bilan.rounds.iter().map(i32::to_string).collect();
                let pv: Vec<String> = bilan.pv_perdus.iter().map(i32::to_string).collect();
                assert_eq!(rounds.join(" "), suivante(), "{} : rounds", scenario.nom);
                assert_eq!(pv.join(" "), suivante(), "{} : PV perdus", scenario.nom);
                assert_eq!(bilan.ligne(), suivante(), "{}", scenario.nom);
            }
        }
        assert_eq!(deux_voyous_300().ligne(), suivante());
    }

    #[test]
    fn le_tableau_annonce_chaque_lieu() {
        let mut lignes = Vec::new();
        tableau(2, &["sans"], &mut |l| lignes.push(l.to_string())).unwrap();
        assert_eq!(lignes.len(), 1 + scenarios().len());
        assert!(lignes[0] == "--- sans" && lignes[1].starts_with("un voyou faible "));
    }
}
