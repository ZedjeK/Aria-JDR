//! Les soins et les repos (REGLES.md section 8).

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::des::Des;
use crate::personnage::{CompetenceInconnue, Etat, Personnage};
use crate::progression::cocher;
use crate::reglages::Curseur;
use crate::resolution::{Degre, Difficulte, Resultat, tester};
use crate::temps::{Moment, Periode};

const MEDECINE: &str = "Médecine";

/// « Quelques jours » pour une blessure grave soignée en Réaliste.
pub const NUITS_GUERISON_REALISTE: i32 = 3;

/// Ce que rend un jet de soin selon son degré (même table pour les PV et la Santé mentale) : (nombre, faces).
fn des_de_gain(degre: Degre) -> Option<(u32, u32)> {
    match degre {
        Degre::Critique => Some((2, 6)),
        Degre::Majeure => Some((1, 6)),
        Degre::Reussite => Some((1, 3)),
        // hors combat, une réussite avec complication reste une réussite
        Degre::Complication => Some((1, 3)),
        Degre::Echec | Degre::Maladresse => None,
    }
}

/// Le soin ou le repos demandé n'est pas permis par les règles à ce moment-là.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct SoinImpossible(pub String);

impl From<CompetenceInconnue> for SoinImpossible {
    fn from(erreur: CompetenceInconnue) -> Self {
        SoinImpossible(erreur.to_string())
    }
}

/// La durée d'un repos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Repos {
    /// 30 minutes.
    #[serde(rename = "court")]
    Court,
    /// 1 à 2 heures.
    #[serde(rename = "moyen")]
    Moyen,
    /// Une nuit complète.
    #[serde(rename = "long")]
    Long,
}

impl Repos {
    pub const TOUS: [Repos; 3] = [Repos::Court, Repos::Moyen, Repos::Long];

    pub fn valeur(self) -> &'static str {
        match self {
            Repos::Court => "court",
            Repos::Moyen => "moyen",
            Repos::Long => "long",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUS.into_iter().find(|r| r.valeur() == valeur)
    }
}

/// La part des PV max rendue par chaque repos, selon le curseur (REGLES.md 8.2), en (numérateur, dénominateur).
pub fn fraction_repos(curseur: Curseur, repos: Repos) -> (i32, i32) {
    match (curseur, repos) {
        (Curseur::Heroique | Curseur::Standard, Repos::Court) => (1, 4),
        (Curseur::Heroique | Curseur::Standard, Repos::Moyen) => (1, 2),
        (Curseur::Heroique | Curseur::Standard, Repos::Long) => (1, 1),
        (Curseur::Realiste, Repos::Court) => (0, 1),
        (Curseur::Realiste, Repos::Moyen) => (1, 4),
        (Curseur::Realiste, Repos::Long) => (1, 2),
    }
}

/// `int(valeur * fraction)` du Python : la fraction appliquée, tronquée vers zéro.
fn appliquer(valeur: i32, (numerateur, denominateur): (i32, i32)) -> i32 {
    valeur * numerateur / denominateur.max(1)
}

/// Le gain d'un jet de soin : 2d6, 1d6, 1d3, rien, ou −1 sur une maladresse.
pub fn gain_selon_degre(des: &mut Des, degre: Degre) -> i32 {
    if degre == Degre::Maladresse {
        return -1;
    }
    match des_de_gain(degre) {
        // Des dés à 6 faces au plus : la somme tient dans un i32.
        Some((nombre, faces)) => (0..nombre).map(|_| des.lancer(faces) as i32).sum(),
        None => 0,
    }
}

fn modifier_pv(patient: &mut Personnage, gain: i32) {
    patient.pv = 0.max(patient.pv_max().min(patient.pv + gain));
    if patient.pv == 0 && patient.etat == Etat::Actif {
        patient.etat = Etat::Mourant;
    } else if patient.pv > 0 && matches!(patient.etat, Etat::Inconscient | Etat::Stable | Etat::Mourant) {
        patient.etat = Etat::Actif; // soigné, il reprend connaissance
    }
}

/// Celui qui soigne : un personnage, ou la fiche d'un PNJ ([`crate::combat::FichePnj`]).
pub trait Soigneur {
    fn nom(&self) -> &str;
    /// La compétence avec ses malus et bonus (blessure grave, implants).
    fn valeur(&self, competence: &str) -> Result<i32, CompetenceInconnue>;
    /// Coche une compétence réussie pour la progression. Les PNJ ne progressent pas : rien par défaut.
    fn cocher(&mut self, _competence: &str, _resultat: &Resultat) {}
}

impl Soigneur for Personnage {
    fn nom(&self) -> &str {
        &self.nom
    }

    fn valeur(&self, competence: &str) -> Result<i32, CompetenceInconnue> {
        Personnage::valeur(self, competence)
    }

    fn cocher(&mut self, competence: &str, resultat: &Resultat) {
        cocher(self, competence, resultat);
    }
}

/// Ce qu'a donné un soin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RapportSoin {
    pub patient: String,
    pub test: Resultat,
    pub gain: i32,
    pub pv_apres: i32,
    pub blessure_grave_soignee: bool,
}

/// Un jet de Médecine sur un patient : un soin réussi par patient et par demi-journée (REGLES.md 8.1).
/// Après un échec, un autre soigneur peut tenter ; celui qui a échoué ne retente pas.
///
/// Le soigneur peut être un personnage ou un PNJ. Pour qu'un personnage se soigne lui-même, voir [`se_soigner`].
pub fn soigner(
    des: &mut Des,
    soigneur: &mut dyn Soigneur,
    patient: &mut Personnage,
    moment: Moment,
) -> Result<RapportSoin, SoinImpossible> {
    soigner_par(des, Some(soigneur), patient, moment)
}

/// Le patient se soigne lui-même, avec sa propre Médecine : `soigner(des, perso, perso, moment)` du Python, que
/// Rust ne permet pas d'écrire avec deux emprunts de la même fiche.
pub fn se_soigner(
    des: &mut Des,
    patient: &mut Personnage,
    moment: Moment,
) -> Result<RapportSoin, SoinImpossible> {
    soigner_par(des, None, patient, moment)
}

/// Le soin, par un autre (`Some`) ou par le patient lui-même (`None`).
fn soigner_par(
    des: &mut Des,
    soigneur: Option<&mut dyn Soigneur>,
    patient: &mut Personnage,
    moment: Moment,
) -> Result<RapportSoin, SoinImpossible> {
    if patient.etat == Etat::Mort {
        return Err(SoinImpossible(format!("{} est mort.", patient.nom)));
    }
    if !moment.periode.demi_journee() {
        return Err(SoinImpossible(
            "Les soins se font le matin ou l'après-midi, pas pendant la nuit.".to_string(),
        ));
    }
    if patient.dernier_soin_recu == Some(moment) {
        return Err(SoinImpossible(format!(
            "{} a déjà été soigné cette demi-journée.",
            patient.nom
        )));
    }
    if patient.moment_echecs_soin != Some(moment) {
        patient.soigneurs_en_echec.clear();
        patient.moment_echecs_soin = Some(moment);
    }
    let nom_soigneur = match soigneur.as_deref() {
        Some(s) => s.nom().to_string(),
        None => patient.nom.clone(),
    };
    if patient.soigneurs_en_echec.contains(&nom_soigneur) {
        return Err(SoinImpossible(format!(
            "{nom_soigneur} a déjà échoué sur {} cette demi-journée : un autre soigneur peut tenter.",
            patient.nom
        )));
    }
    let valeur = match soigneur.as_deref() {
        Some(s) => s.valeur(MEDECINE)?,
        None => patient.valeur(MEDECINE)?,
    };
    let test = tester(des, valeur, Difficulte::Normale, false, 0);
    match soigneur {
        Some(s) => s.cocher(MEDECINE, &test),
        None => cocher(patient, MEDECINE, &test),
    }
    if test.reussi() {
        patient.dernier_soin_recu = Some(moment);
    } else {
        patient.soigneurs_en_echec.push(nom_soigneur);
    }
    let gain = gain_selon_degre(des, test.degre);
    if test.reussi() && patient.blessure_grave {
        patient.blessure_grave_soignee = true;
    }
    modifier_pv(patient, gain);
    Ok(RapportSoin {
        patient: patient.nom.clone(),
        test,
        gain,
        pv_apres: patient.pv,
        blessure_grave_soignee: patient.blessure_grave_soignee,
    })
}

/// Ce qu'a donné un repos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RapportRepos {
    pub perso: String,
    pub repos: Repos,
    pub gain: i32,
    pub pv_apres: i32,
    pub blessure_grave_guerie: bool,
    pub pm_gagnes: i32,
    pub pm_apres: i32,
}

/// Un repos : court ou moyen une fois par demi-journée, long la nuit (REGLES.md 8.2).
///
/// Un repos interrompu ne rapporte rien, mais le temps est passé : il compte comme pris.
/// `sans_abri` : le personnage vit à la rue, et son repos long ne vaut qu'un repos moyen (REGLES.md 13.2).
/// Le curseur vaut `Curseur::Standard` par défaut en Python.
pub fn reposer(
    perso: &mut Personnage,
    repos: Repos,
    moment: Moment,
    curseur: Curseur,
    interrompu: bool,
    sans_abri: bool,
) -> Result<RapportRepos, SoinImpossible> {
    if matches!(perso.etat, Etat::Mort | Etat::Mourant) {
        return Err(SoinImpossible(format!(
            "{} ne peut pas se reposer : il est {}.",
            perso.nom,
            perso.etat.valeur()
        )));
    }
    if repos == Repos::Long && moment.periode != Periode::Nuit {
        return Err(SoinImpossible("Le repos long se prend la nuit.".to_string()));
    }
    if repos != Repos::Long && moment.periode == Periode::Nuit {
        return Err(SoinImpossible("La nuit, c'est le repos long.".to_string()));
    }
    if perso.dernier_repos == Some(moment) {
        return Err(SoinImpossible(format!(
            "{} s'est déjà reposé ({moment}).",
            perso.nom
        )));
    }
    perso.dernier_repos = Some(moment);
    if interrompu {
        return Ok(RapportRepos {
            perso: perso.nom.clone(),
            repos,
            gain: 0,
            pv_apres: perso.pv,
            blessure_grave_guerie: false,
            pm_gagnes: 0,
            pm_apres: perso.pm,
        });
    }

    let mut guerie = false;
    if repos == Repos::Long && perso.blessure_grave && !sans_abri {
        guerie = guerir_pendant_la_nuit(perso, curseur);
    }

    let compte_pour = if repos == Repos::Long && sans_abri {
        Repos::Moyen
    } else {
        repos
    };
    let fraction = fraction_repos(curseur, compte_pour);
    let rend = fraction.0 != 0;
    let gain = if rend {
        1.max(appliquer(perso.pv_max(), fraction))
    } else {
        0
    };
    let avant = perso.pv;
    modifier_pv(perso, gain);
    // Les PM se récupèrent comme les PV (REGLES.md 10.8)
    let pm_avant = perso.pm;
    let pm_max = perso.pm_max();
    if rend && pm_max != 0 {
        perso.pm = pm_max.min(perso.pm + 1.max(appliquer(pm_max, fraction)));
    }
    Ok(RapportRepos {
        perso: perso.nom.clone(),
        repos,
        gain: perso.pv - avant,
        pv_apres: perso.pv,
        blessure_grave_guerie: guerie,
        pm_gagnes: perso.pm - pm_avant,
        pm_apres: perso.pm,
    })
}

/// Héroïque : toujours. Standard : si elle a été soignée. Réaliste : soignée, et après quelques nuits.
fn guerir_pendant_la_nuit(perso: &mut Personnage, curseur: Curseur) -> bool {
    let guerit = if curseur == Curseur::Heroique {
        true
    } else if !perso.blessure_grave_soignee {
        false
    } else if curseur == Curseur::Standard {
        true
    } else {
        perso.nuits_depuis_soin += 1;
        perso.nuits_depuis_soin >= NUITS_GUERISON_REALISTE
    };
    if guerit {
        perso.blessure_grave = false;
        perso.blessure_grave_soignee = false;
        perso.nuits_depuis_soin = 0;
    }
    guerit
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::FichePnj;
    use crate::personnage::creer_personnage;
    use crate::progression::tests::netrunner;

    const MATIN: Moment = Moment {
        jour: 1,
        periode: Periode::Matin,
    };
    const APRES_MIDI: Moment = Moment {
        jour: 1,
        periode: Periode::ApresMidi,
    };
    const NUIT: Moment = Moment {
        jour: 1,
        periode: Periode::Nuit,
    };

    /// Kaito : 8 PV max. On lui donne 60 en Médecine pour les tests de soin.
    fn kaito(pv: Option<i32>) -> Personnage {
        let mut perso = creer_personnage(&netrunner()).unwrap();
        perso.competences.insert(MEDECINE.into(), 60);
        if let Some(pv) = pv {
            perso.pv = pv;
        }
        perso
    }

    /// Un PNJ médecin : Médecine 70.
    fn pnj_medecin(nom: &str) -> FichePnj {
        FichePnj {
            competences: [(MEDECINE.to_string(), 70)].into_iter().collect(),
            ..FichePnj::nouvelle(nom, 30, 10)
        }
    }

    fn autre_soigneur() -> FichePnj {
        pnj_medecin("Doc Mori")
    }

    fn soigner_avec(
        des: &[u32],
        soigneur: &mut dyn Soigneur,
        patient: &mut Personnage,
        moment: Moment,
    ) -> RapportSoin {
        let mut des = Des::truques(des);
        let rapport = soigner(&mut des, soigneur, patient, moment).unwrap();
        assert_eq!(des.restantes(), 0);
        rapport
    }

    fn reposer_simple(
        perso: &mut Personnage,
        repos: Repos,
        moment: Moment,
    ) -> Result<RapportRepos, SoinImpossible> {
        reposer(perso, repos, moment, Curseur::Standard, false, false)
    }

    // --- Médecine -------------------------------------------------------------------------------

    #[test]
    fn table_de_medecine() {
        let cas: [(&[u32], i32); 6] = [
            (&[10, 4, 5], 9), // 10 ≤ 60 / 5 : critique, 2d6
            (&[20, 3], 3),    // majeure, 1d6
            (&[45, 2], 2),    // réussite, 1d3
            (&[55, 2], 2),    // réussite avec complication : reste une réussite, 1d3
            (&[80], 0),       // échec
            (&[100], -1),     // maladresse : la plaie est aggravée
        ];
        for (des, gain) in cas {
            let mut patient = kaito(Some(3));
            let rapport = soigner_avec(des, &mut kaito(None), &mut patient, MATIN);
            assert_eq!(rapport.gain, gain, "dés {des:?}");
            assert_eq!(patient.pv, 8.min(3 + gain), "dés {des:?}");
        }
    }

    #[test]
    fn un_soin_reussi_par_patient_et_par_demi_journee() {
        let mut patient = kaito(Some(3));
        soigner_avec(&[45, 1], &mut kaito(None), &mut patient, MATIN); // réussi
        // même un autre soigneur
        let erreur = soigner(
            &mut Des::truques(&[10]),
            &mut autre_soigneur(),
            &mut patient,
            MATIN,
        )
        .unwrap_err();
        assert!(erreur.0.contains("déjà été soigné"), "{erreur}");
        soigner_avec(&[80], &mut kaito(None), &mut patient, APRES_MIDI);
        assert!(soigner(&mut Des::truques(&[80]), &mut kaito(None), &mut patient, NUIT).is_err());
    }

    #[test]
    fn apres_un_echec_un_autre_soigneur_peut_tenter() {
        let mut patient = kaito(Some(3));
        soigner_avec(&[80], &mut kaito(None), &mut patient, MATIN); // raté
        // le même ne retente pas
        let erreur = soigner(&mut Des::truques(&[10]), &mut kaito(None), &mut patient, MATIN).unwrap_err();
        assert!(erreur.0.contains("un autre soigneur"), "{erreur}");
        let rapport = soigner_avec(&[45, 1], &mut autre_soigneur(), &mut patient, MATIN);
        assert!(rapport.test.reussi() && rapport.gain == 1);
        soigner_avec(&[80], &mut kaito(None), &mut patient, APRES_MIDI); // nouvelle demi-journée : il retente
    }

    #[test]
    fn soigner_une_blessure_grave() {
        let mut patient = kaito(Some(2));
        patient.blessure_grave = true;
        assert!(soigner_avec(&[45, 1], &mut kaito(None), &mut patient, MATIN).blessure_grave_soignee);
        assert_eq!(patient.pv, 3);
    }

    #[test]
    fn le_soin_reveille_un_mourant() {
        let mut patient = kaito(Some(0));
        patient.etat = Etat::Mourant;
        soigner_avec(&[45, 2], &mut kaito(None), &mut patient, MATIN);
        assert_eq!(patient.pv, 2);
        assert_eq!(patient.etat, Etat::Actif);
    }

    #[test]
    fn un_pnj_peut_soigner() {
        let mut charcudoc = pnj_medecin("Charcudoc");
        let mut patient = kaito(Some(2));
        patient.blessure_grave = true;
        let rapport = soigner_avec(&[40, 3], &mut charcudoc, &mut patient, MATIN); // 40 ≤ 70 : réussite
        assert!(rapport.blessure_grave_soignee);
        assert_eq!(patient.pv, 4); // PV max réduits à 4 par la blessure grave
    }

    #[test]
    fn maladresse_a_1_pv() {
        let mut patient = kaito(Some(1));
        soigner_avec(&[100], &mut kaito(None), &mut patient, MATIN);
        assert_eq!(patient.pv, 0);
        assert_eq!(patient.etat, Etat::Mourant);
    }

    #[test]
    fn le_soigneur_blesse_subit_le_malus() {
        let mut soigneur = kaito(None);
        soigneur.blessure_grave = true;
        let rapport = soigner_avec(&[80], &mut soigneur, &mut kaito(Some(3)), MATIN);
        assert_eq!(rapport.test.valeur, 40); // 60 − 20
    }

    #[test]
    fn on_ne_soigne_pas_un_mort() {
        let mut patient = kaito(Some(0));
        patient.etat = Etat::Mort;
        let erreur = soigner(&mut Des::truques(&[10]), &mut kaito(None), &mut patient, MATIN).unwrap_err();
        assert_eq!(erreur.to_string(), "Kaito est mort.");
    }

    /// Relevé avec le Python de la 0.3 : `soigner(Des(g), kaito, patient à 1 PV, MATIN)`, Médecine 60.
    #[test]
    fn le_soin_tire_comme_le_python() {
        let cas = [
            (1, 18, Degre::Majeure, 5, 6),
            (2, 8, Degre::Critique, 2, 3),
            (5, 80, Degre::Echec, 0, 1),
        ];
        for (graine, jet, degre, gain, pv) in cas {
            let (mut soigneur, mut patient) = (kaito(None), kaito(Some(1)));
            let r = soigner(&mut Des::avec_graine(graine), &mut soigneur, &mut patient, MATIN).unwrap();
            assert_eq!(
                (r.test.jet, r.test.degre, r.gain, r.pv_apres),
                (jet, degre, gain, pv)
            );
            assert_eq!(
                soigneur.competences_cochees.contains(MEDECINE),
                degre.est_reussite()
            );
        }
    }

    /// Relevé avec le Python de la 0.3 : `soigner(Des(3), p, p, MATIN)`, le joueur blessé se soigne lui-même
    /// (Médecine 60 − 20) : 31, réussite avec complication, +3 PV, et sa Médecine est cochée.
    #[test]
    fn le_joueur_se_soigne_lui_meme() {
        let mut perso = kaito(Some(2));
        perso.blessure_grave = true;
        let r = se_soigner(&mut Des::avec_graine(3), &mut perso, MATIN).unwrap();
        assert_eq!(
            (r.test.jet, r.test.valeur, r.test.degre),
            (31, 40, Degre::Complication)
        );
        assert_eq!((r.gain, r.pv_apres, r.blessure_grave_soignee), (3, 4, true));
        assert!(perso.competences_cochees.contains(MEDECINE));
        assert_eq!(perso.dernier_soin_recu, Some(MATIN));
        assert!(perso.soigneurs_en_echec.is_empty());
    }

    // --- Repos ---------------------------------------------------------------------------------

    #[test]
    fn repos_standard_court_puis_moyen() {
        let mut perso = kaito(Some(1));
        assert_eq!(reposer_simple(&mut perso, Repos::Court, MATIN).unwrap().gain, 2); // 1/4 de 8
        assert!(reposer_simple(&mut perso, Repos::Moyen, MATIN).is_err()); // un repos par demi-journée
        assert_eq!(
            reposer_simple(&mut perso, Repos::Moyen, APRES_MIDI).unwrap().gain,
            4
        ); // 1/2 de 8
        assert_eq!(perso.pv, 7);
    }

    #[test]
    fn repos_long_la_nuit_seulement() {
        let mut perso = kaito(Some(1));
        let erreur = reposer_simple(&mut perso, Repos::Long, MATIN).unwrap_err();
        assert_eq!(erreur.to_string(), "Le repos long se prend la nuit.");
        let erreur = reposer_simple(&mut perso, Repos::Court, NUIT).unwrap_err();
        assert_eq!(erreur.to_string(), "La nuit, c'est le repos long.");
        reposer_simple(&mut perso, Repos::Long, NUIT).unwrap();
        assert_eq!(perso.pv, 8);
    }

    #[test]
    fn repos_long_standard_et_blessure_grave() {
        let mut perso = kaito(Some(1));
        perso.blessure_grave = true;
        let rapport = reposer_simple(&mut perso, Repos::Long, NUIT).unwrap();
        assert!(!rapport.blessure_grave_guerie); // pas soignée : elle reste
        assert_eq!(perso.pv, 4); // PV max divisés par deux

        perso.blessure_grave_soignee = true;
        let rapport = reposer_simple(&mut perso, Repos::Long, Moment::new(2, Periode::Nuit)).unwrap();
        assert!(rapport.blessure_grave_guerie);
        assert!(!perso.blessure_grave);
        assert_eq!(perso.pv, 8);
    }

    #[test]
    fn repos_long_heroique_guerit_sans_soins() {
        let mut perso = kaito(Some(1));
        perso.blessure_grave = true;
        let rapport = reposer(&mut perso, Repos::Long, NUIT, Curseur::Heroique, false, false).unwrap();
        assert!(rapport.blessure_grave_guerie);
        assert_eq!(perso.pv, 8);
    }

    #[test]
    fn repos_realiste() {
        let mut perso = kaito(Some(1));
        let mut gain = |repos, moment| {
            reposer(&mut perso, repos, moment, Curseur::Realiste, false, false)
                .unwrap()
                .gain
        };
        assert_eq!(gain(Repos::Court, MATIN), 0);
        assert_eq!(gain(Repos::Moyen, APRES_MIDI), 2); // 1/4 de 8
        assert_eq!(gain(Repos::Long, NUIT), 4); // 1/2 de 8
    }

    #[test]
    fn realiste_la_blessure_grave_soignee_guerit_en_trois_nuits() {
        let mut perso = kaito(Some(1));
        perso.blessure_grave = true;
        perso.blessure_grave_soignee = true;
        let mut nuit = |jour| {
            reposer(
                &mut perso,
                Repos::Long,
                Moment::new(jour, Periode::Nuit),
                Curseur::Realiste,
                false,
                false,
            )
            .unwrap()
            .blessure_grave_guerie
        };
        assert!(!nuit(1));
        assert!(!nuit(2));
        assert!(nuit(3));
    }

    #[test]
    fn repos_interrompu() {
        let mut perso = kaito(Some(1));
        let rapport = reposer(&mut perso, Repos::Moyen, MATIN, Curseur::Standard, true, false).unwrap();
        assert_eq!(rapport.gain, 0);
        assert_eq!(perso.pv, 1);
        let erreur = reposer_simple(&mut perso, Repos::Court, MATIN).unwrap_err(); // le temps est passé
        assert_eq!(erreur.to_string(), "Kaito s'est déjà reposé (jour 1, matin).");
    }

    #[test]
    fn un_mourant_ne_se_repose_pas() {
        let mut perso = kaito(Some(0));
        perso.etat = Etat::Mourant;
        let erreur = reposer_simple(&mut perso, Repos::Long, NUIT).unwrap_err();
        assert_eq!(
            erreur.to_string(),
            "Kaito ne peut pas se reposer : il est mourant."
        );
    }

    /// Relevé avec le Python de la 0.3 : à la rue, la nuit ne vaut qu'un repos moyen et ne guérit pas la blessure
    /// grave ; les PM reviennent comme les PV, et un repos qui ne rend rien ne rend pas de PM.
    #[test]
    fn sans_abri_le_repos_long_vaut_un_repos_moyen() {
        let mut creation = netrunner();
        creation.magie_active = true;
        let mut perso = creer_personnage(&creation).unwrap();
        (perso.pv, perso.pm) = (1, 2);
        perso.blessure_grave = true;
        perso.blessure_grave_soignee = true;
        let r = reposer(&mut perso, Repos::Long, NUIT, Curseur::Standard, false, true).unwrap();
        let attendu = RapportRepos {
            perso: "Kaito".into(),
            repos: Repos::Long,
            gain: 2,
            pv_apres: 3,
            blessure_grave_guerie: false,
            pm_gagnes: 5,
            pm_apres: 7,
        };
        assert_eq!(r, attendu);
        let r = reposer(
            &mut perso,
            Repos::Court,
            Moment::new(2, Periode::Matin),
            Curseur::Realiste,
            false,
            false,
        )
        .unwrap();
        assert_eq!((r.gain, r.pv_apres, r.pm_gagnes, r.pm_apres), (0, 3, 0, 7));
    }

    #[test]
    fn le_temps_passe() {
        assert_eq!(MATIN.suivant(), APRES_MIDI);
        assert_eq!(APRES_MIDI.suivant(), NUIT);
        assert_eq!(NUIT.suivant(), Moment::new(2, Periode::Matin));
    }
}
