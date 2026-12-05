//! La progression : à l'usage, et avec l'XP (REGLES.md section 6).

use thiserror::Error;

use crate::des::Des;
use crate::personnage::{
    CARACTERISTIQUE_MAX, Caracteristique, DefCompetence, PLAFOND_COMPETENCE, Personnage,
};
use crate::reglages::Jalon;
use crate::resolution::Resultat;

/// +5 dans une compétence.
pub const COUT_COMPETENCE: i64 = 1;
/// Une compétence thématique (ou, plus tard, un sort).
pub const COUT_NOUVELLE_COMPETENCE: i64 = 3;
/// +5 dans une caractéristique.
pub const COUT_CARACTERISTIQUE: i64 = 5;
pub const GAIN: i32 = 5;

/// L'XP gagnée par jalon : les montants restent à définir (REGLES.md 10).
pub fn gains_xp(jalon: Jalon) -> i64 {
    match jalon {
        Jalon::Session | Jalon::Objectif | Jalon::Arc | Jalon::Motivation => 0,
    }
}

/// La dépense d'XP demandée n'est pas permise.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct ProgressionImpossible(pub String);

// --- À l'usage ----------------------------------------------------------------------------

/// Coche une compétence réussie pendant la session. Appelé par le moteur à chaque jet.
///
/// Les PNJ ne progressent pas : ils n'ont pas de [`Personnage`], et rien n'est coché pour eux.
pub fn cocher(perso: &mut Personnage, competence: &str, resultat: &Resultat) {
    if resultat.reussi() && perso.competences.contains_key(competence) {
        perso.competences_cochees.insert(competence.to_string());
    }
}

/// Le jet de progression d'une compétence cochée, en fin de session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Amelioration {
    pub competence: String,
    pub jet: u32,
    pub avant: i32,
    /// 0 si le jet n'a pas dépassé la compétence.
    pub gain: i32,
}

impl Amelioration {
    pub fn apres(&self) -> i32 {
        self.avant + self.gain
    }
}

/// Pour chaque compétence cochée : un d100, et +1d10 si le jet dépasse la compétence (plafond 95).
pub fn fin_de_session(des: &mut Des, perso: &mut Personnage) -> Vec<Amelioration> {
    let mut ameliorations = Vec::new();
    // Les cochées sont lues dans l'ordre alphabétique, comme sorted() en Python, puis effacées.
    for competence in std::mem::take(&mut perso.competences_cochees) {
        // Une compétence cochée est toujours connue (cocher le vérifie) ; une fiche abîmée ne fait rien lancer.
        let Some(&avant) = perso.competences.get(&competence) else {
            continue;
        };
        if avant >= PLAFOND_COMPETENCE {
            continue;
        }
        let jet = des.d100();
        let mut gain = 0;
        if i64::from(jet) > i64::from(avant) {
            // Un d10 tient dans un i32.
            gain = (des.lancer(10) as i32).min(PLAFOND_COMPETENCE - avant);
            perso.competences.insert(competence.clone(), avant + gain);
        }
        ameliorations.push(Amelioration {
            competence,
            jet,
            avant,
            gain,
        });
    }
    ameliorations
}

// --- Avec l'XP ------------------------------------------------------------------------------

/// Ajoute l'XP d'un jalon et renvoie le montant gagné.
pub fn gagner_xp(perso: &mut Personnage, jalon: Jalon) -> i64 {
    let gain = gains_xp(jalon);
    perso.xp += gain;
    gain
}

fn payer(perso: &mut Personnage, cout: i64) -> Result<(), ProgressionImpossible> {
    if perso.xp < cout {
        return Err(ProgressionImpossible(format!(
            "{} a {} XP, il en faut {cout}.",
            perso.nom, perso.xp
        )));
    }
    perso.xp -= cout;
    Ok(())
}

/// 1 XP : +5 dans une compétence (plafond 95).
pub fn ameliorer_competence(perso: &mut Personnage, competence: &str) -> Result<(), ProgressionImpossible> {
    let Some(&avant) = perso.competences.get(competence) else {
        return Err(ProgressionImpossible(format!(
            "{} ne connaît pas la compétence « {competence} ».",
            perso.nom
        )));
    };
    if avant >= PLAFOND_COMPETENCE {
        return Err(ProgressionImpossible(format!(
            "« {competence} » est déjà au plafond ({PLAFOND_COMPETENCE})."
        )));
    }
    payer(perso, COUT_COMPETENCE)?;
    perso
        .competences
        .insert(competence.to_string(), PLAFOND_COMPETENCE.min(avant + GAIN));
    Ok(())
}

/// 3 XP : apprendre une nouvelle compétence thématique, à sa valeur de base.
pub fn apprendre_competence(
    perso: &mut Personnage,
    competence: &DefCompetence,
) -> Result<(), ProgressionImpossible> {
    if perso.competences.contains_key(&competence.nom) {
        return Err(ProgressionImpossible(format!(
            "{} connaît déjà « {} ».",
            perso.nom, competence.nom
        )));
    }
    payer(perso, COUT_NOUVELLE_COMPETENCE)?;
    let base = competence.valeur_de_base(&perso.caracteristiques);
    perso.competences.insert(competence.nom.clone(), base);
    Ok(())
}

/// 5 XP : +5 dans une caractéristique (plafond 90). PV, SM et PM suivent leur nouveau maximum.
pub fn ameliorer_caracteristique(
    perso: &mut Personnage,
    caracteristique: Caracteristique,
) -> Result<(), ProgressionImpossible> {
    let avant = perso.carac(caracteristique);
    if avant >= CARACTERISTIQUE_MAX {
        return Err(ProgressionImpossible(format!(
            "{} est déjà au plafond ({CARACTERISTIQUE_MAX}).",
            caracteristique.libelle()
        )));
    }
    payer(perso, COUT_CARACTERISTIQUE)?;
    let maximums_avant = (perso.pv_max(), perso.sm_max(), perso.pm_max());
    perso
        .caracteristiques
        .insert(caracteristique, CARACTERISTIQUE_MAX.min(avant + GAIN));
    // Ce que le maximum gagne, la valeur actuelle le gagne aussi
    perso.pv += perso.pv_max() - maximums_avant.0;
    if !perso.folie {
        perso.sm += perso.sm_max() - maximums_avant.1;
    }
    perso.pm += perso.pm_max() - maximums_avant.2;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use indexmap::IndexMap;

    use super::*;
    use crate::personnage::{Creation, DEBUTANT, creer_personnage};
    use crate::resolution::Degre;
    use Caracteristique::*;

    const REUSSITE: Resultat = Resultat {
        jet: 30,
        valeur: 50,
        degre: Degre::Reussite,
        force: false,
    };
    const ECHEC: Resultat = Resultat {
        jet: 80,
        valeur: 50,
        degre: Degre::Echec,
        force: false,
    };

    fn points(valeurs: &[(&str, i32)]) -> IndexMap<String, i32> {
        valeurs.iter().map(|(n, v)| (n.to_string(), *v)).collect()
    }

    /// L'exemple de REGLES.md 5, en noms de socle (Piratage = Technologie, etc.), comme `netrunner()` des tests
    /// Python de personnage.
    pub(crate) fn netrunner() -> Creation {
        Creation {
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
            parcours: "Netrunner".into(),
            competences_parcours: [
                "Technologie",
                "Investigation",
                "Sécurité",
                "Perception",
                "Discrétion",
                "Artisanat",
                "Tromperie",
                "Esquive",
            ]
            .iter()
            .map(|n| n.to_string())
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
            lien: "Sa petite sœur, sa seule famille".into(),
            defaut: "Fait trop confiance aux machines".into(),
            magie_active: false,
            competences_thematiques: Vec::new(),
            bonus_pv: 0,
            cran: DEBUTANT.into(),
        }
    }

    /// Kaito : Esquive 50, Technologie 75, Volonté 50, Constitution 45, 8 PV.
    fn kaito(xp: i64) -> Personnage {
        let mut perso = creer_personnage(&netrunner()).unwrap();
        perso.xp = xp;
        perso
    }

    fn cochees(perso: &mut Personnage, noms: &[&str]) {
        perso.competences_cochees = noms.iter().map(|n| n.to_string()).collect();
    }

    // --- À l'usage ----------------------------------------------------------------------------------

    #[test]
    fn seules_les_reussites_sont_cochees() {
        let mut perso = kaito(0);
        cocher(&mut perso, "Esquive", &REUSSITE);
        cocher(&mut perso, "Perception", &ECHEC);
        cocher(&mut perso, "Inconnue", &REUSSITE);
        assert_eq!(perso.competences_cochees, ["Esquive".to_string()].into());
    }

    #[test]
    fn fin_de_session_un_d100_puis_un_d10_si_le_jet_depasse() {
        let mut perso = kaito(0);
        cochees(&mut perso, &["Esquive", "Technologie"]);
        // Esquive 50 : 80 > 50, donc +1d10 (7). Technologie 75 : 40 ≤ 75, pas de progrès.
        let mut des = Des::truques(&[80, 7, 40]);
        let ameliorations = fin_de_session(&mut des, &mut perso);
        let vu: Vec<(&str, i32, i32)> = ameliorations
            .iter()
            .map(|a| (a.competence.as_str(), a.gain, a.apres()))
            .collect();
        assert_eq!(vu, [("Esquive", 7, 57), ("Technologie", 0, 75)]);
        assert_eq!(perso.competence("Esquive").unwrap(), 57);
        assert!(perso.competences_cochees.is_empty());
        assert_eq!(des.restantes(), 0);
    }

    #[test]
    fn plafond_de_95_a_l_usage() {
        let mut perso = kaito(0);
        perso.competences.insert("Technologie".into(), 92);
        perso.competences.insert("Esquive".into(), 95);
        cochees(&mut perso, &["Technologie", "Esquive"]);
        // Esquive, déjà à 95, n'est pas lancée
        let mut des = Des::truques(&[99, 8]);
        let ameliorations = fin_de_session(&mut des, &mut perso);
        let noms: Vec<&str> = ameliorations.iter().map(|a| a.competence.as_str()).collect();
        assert_eq!(noms, ["Technologie"]);
        assert_eq!(perso.competence("Technologie").unwrap(), 95);
        assert_eq!(des.restantes(), 0);
    }

    /// Relevé avec le Python de la 0.3 : `fin_de_session(Des(42), kaito)` avec Esquive, Perception et
    /// Technologie cochées donne [('Esquive', 82, 50, 2), ('Perception', 4, 50, 0), ('Technologie', 95, 75, 5)].
    #[test]
    fn fin_de_session_tire_comme_le_python() {
        let mut perso = kaito(0);
        cochees(&mut perso, &["Technologie", "Esquive", "Perception"]);
        let ameliorations = fin_de_session(&mut Des::avec_graine(42), &mut perso);
        let vu: Vec<(&str, u32, i32, i32)> = ameliorations
            .iter()
            .map(|a| (a.competence.as_str(), a.jet, a.avant, a.gain))
            .collect();
        assert_eq!(
            vu,
            [
                ("Esquive", 82, 50, 2),
                ("Perception", 4, 50, 0),
                ("Technologie", 95, 75, 5)
            ]
        );
    }

    // --- Avec l'XP ------------------------------------------------------------------------------------

    #[test]
    fn gains_d_xp_a_definir() {
        let mut perso = kaito(0);
        assert_eq!(gagner_xp(&mut perso, Jalon::Arc), 0); // montants à définir (REGLES.md 10)
    }

    #[test]
    fn ameliorer_une_competence() {
        let mut perso = kaito(0);
        let erreur = ameliorer_competence(&mut perso, "Esquive").unwrap_err(); // pas d'XP
        assert_eq!(erreur.to_string(), "Kaito a 0 XP, il en faut 1.");
        perso.xp = 2;
        ameliorer_competence(&mut perso, "Esquive").unwrap();
        assert_eq!((perso.competence("Esquive").unwrap(), perso.xp), (55, 1));
        perso.competences.insert("Esquive".into(), 93);
        ameliorer_competence(&mut perso, "Esquive").unwrap();
        assert_eq!(perso.competence("Esquive").unwrap(), 95);
        assert!(ameliorer_competence(&mut perso, "Inconnue").is_err());
    }

    #[test]
    fn apprendre_une_competence_thematique() {
        let mut perso = kaito(3);
        let cybernetique = DefCompetence::new("Cybernétique", "Thématique", Some(5));
        apprendre_competence(&mut perso, &cybernetique).unwrap();
        assert_eq!((perso.competence("Cybernétique").unwrap(), perso.xp), (5, 0));
        perso.xp = 3;
        let erreur = apprendre_competence(&mut perso, &cybernetique).unwrap_err();
        assert_eq!(erreur.to_string(), "Kaito connaît déjà « Cybernétique ».");
    }

    #[test]
    fn ameliorer_une_caracteristique_recalcule_les_maximums() {
        let mut perso = kaito(15);
        perso.pv = 5;
        ameliorer_caracteristique(&mut perso, Volonte).unwrap();
        assert_eq!((perso.sm_max(), perso.sm), (55, 55));
        ameliorer_caracteristique(&mut perso, Constitution).unwrap(); // 35 + 50 = 85 : toujours 8 PV
        assert_eq!((perso.pv_max(), perso.pv), (8, 5));
        ameliorer_caracteristique(&mut perso, Constitution).unwrap(); // 35 + 55 = 90 : 9 PV
        assert_eq!((perso.pv_max(), perso.pv), (9, 6));
        assert_eq!(perso.xp, 0);
    }

    #[test]
    fn plafond_de_90_pour_une_caracteristique() {
        let mut perso = kaito(5);
        perso.caracteristiques.insert(Intelligence, 90);
        let erreur = ameliorer_caracteristique(&mut perso, Intelligence).unwrap_err();
        assert_eq!(erreur.to_string(), "Intelligence est déjà au plafond (90).");
        assert_eq!(perso.xp, 5); // rien n'a été dépensé
    }

    // --- Le moteur coche tout seul --------------------------------------------------------------------

    #[test]
    fn le_combat_coche_les_competences_reussies() {
        use crate::combat::{Combat, Combattant, Defense, FichePnj, OptionsAttaque, OptionsCombat, partager};
        use crate::equipement::{ARMES_A_DISTANCE, Arme, CORPS_A_CORPS, Munitions, Portee, Recharge};

        let fiche = partager(kaito(0));
        let pistolet = Arme {
            munitions: Some(Munitions::nouvelles(8, Recharge::Mineure)),
            ..Arme::nouvelle("Pistolet", ARMES_A_DISTANCE, "1d10", Portee::Courte)
        };
        let k = Combattant::nouveau(fiche.clone(), "joueur", Some(pistolet), None);
        let ganger = FichePnj {
            dexterite: 55,
            ..FichePnj::nouvelle("Ganger", 45, 10)
        };
        let couteau = Arme::nouvelle("Couteau", CORPS_A_CORPS, "1d4", Portee::Contact);
        let g = Combattant::nouveau(ganger, "ennemis", Some(couteau), None);
        let mut c = Combat::nouveau(
            Des::truques(&[30, 6, 10, 30, 40]),
            vec![k, g],
            OptionsCombat::default(),
        );
        // tir réussi (30), 6 dégâts, le ganger réussit sa Constitution (10)
        c.attaquer(0, 1, OptionsAttaque::default()).unwrap();
        let esquive = OptionsAttaque {
            defense: Some(Defense::Esquive),
            ..OptionsAttaque::default()
        };
        c.attaquer(1, 0, esquive).unwrap(); // esquive réussie à égalité
        assert_eq!(
            fiche.borrow().competences_cochees,
            ["Armes à distance".to_string(), "Esquive".to_string()].into()
        );
    }

    #[test]
    fn le_soin_coche_la_medecine_du_soigneur() {
        use crate::soins::soigner;
        use crate::temps::{Moment, Periode};

        let (mut soigneur, mut patient) = (kaito(0), kaito(0));
        patient.pv = 3;
        // Médecine 5 : 03 réussit
        soigner(
            &mut Des::truques(&[3, 1]),
            &mut soigneur,
            &mut patient,
            Moment::new(1, Periode::Matin),
        )
        .unwrap();
        assert_eq!(soigneur.competences_cochees, ["Médecine".to_string()].into());
    }
}
