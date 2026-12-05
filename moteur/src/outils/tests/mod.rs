//! Les tests de la session et des outils du MJ, un sous-module par fichier de tests de la 0.3.

mod a_pied;
mod armement;
mod combat_ia;
mod commerce;
mod economie;
mod evenements;
mod familles;
mod fin;
mod gains;
mod implants;
mod inventaire;
mod lieux;
mod magie;
mod meteo;
mod missions;
mod monde;
mod noms;
mod outils;
mod pnj;
mod rencontres;
mod trame;
mod vehicules;
mod zone;

use serde_json::Value;

use super::*;
use crate::des::Des;
use crate::personnage::DEBUTANT;
use crate::univers::ChoixDepart;
use crate::univers::tests::{cyberpunk, fiche_kaito};

/// Kaito à Néo-Tokyo (23 PV, Esquive 50, Piratage 75), avec des dés truqués, l'Arasaka en main et la veste
/// renforcée (`session` de `test_outils.py`).
pub(crate) fn session(des: &[u32]) -> Session {
    session_avec(des, OptionsSession::default())
}

/// La même, avec d'autres options (l'arme et l'armure par défaut si elles ne sont pas données).
pub(crate) fn session_avec(des: &[u32], mut options: OptionsSession) -> Session {
    let univers = cyberpunk();
    let kaito = univers
        .creer_personnage("Netrunner", &[], DEBUTANT, &fiche_kaito())
        .unwrap();
    options
        .arme
        .get_or_insert_with(|| "Pistolet lourd Arasaka".into());
    options.armure.get_or_insert_with(|| "Veste renforcée".into());
    Session::nouvelle(univers, kaito, Des::truques(des), options).unwrap()
}

/// `banc.nouvelle_session(graine)` : Kaito équipé comme au banc, son pistolet de départ rangé, l'Arasaka en main et
/// une grenade à la ceinture, avec les familles d'outils.
pub(crate) fn session_du_banc(des: Des) -> Session {
    let univers = cyberpunk();
    let mut kaito = univers
        .creer_personnage("Netrunner", &[], DEBUTANT, &fiche_kaito())
        .unwrap();
    univers.equiper(&mut kaito, &equipement_kaito()).unwrap();
    {
        let mut sac = Inventaire::new(&mut kaito, &univers).unwrap();
        sac.ranger("Pistolet silencieux").unwrap();
        for chargeur in sac.chargeurs_mut() {
            chargeur.pret = false;
        }
    }
    let options = OptionsSession {
        arme: Some("Pistolet lourd Arasaka".into()),
        armure: Some("Veste renforcée".into()),
        familles: true,
        ..OptionsSession::default()
    };
    let session = Session::nouvelle(univers, kaito, des, options).unwrap();
    session
        .avec_inventaire(|inv| {
            inv.preparer("Pistolet lourd Arasaka")?;
            inv.ajouter("Grenade à fragmentation", Famille::Arme, Some(true), Dict::new())?;
            Ok(())
        })
        .unwrap();
    session
}

/// `banc.nouvelle_session(graine, FANTASY)` : Elara, la mage de l'univers fantasy, la dague en main et le cuir sur
/// le dos, avec les familles d'outils.
pub(crate) fn session_du_banc_fantasy(des: Des) -> Session {
    let univers = crate::univers::tests::fantasy();
    let elara = univers
        .creer_personnage(
            "Mage",
            &crate::univers::tests::domaines_elara(),
            DEBUTANT,
            &crate::univers::tests::fiche_elara(),
        )
        .unwrap();
    let options = OptionsSession {
        arme: Some("Dague".into()),
        armure: Some("Cuir".into()),
        familles: true,
        ..OptionsSession::default()
    };
    Session::nouvelle(univers, elara, des, options).unwrap()
}

/// Le monde d'une campagne neuve, tiré avec les dés de la session (comme `jeu.py`).
pub(crate) fn avec_monde(s: &mut Session) {
    let (genre, cadre) = (s.univers.genre.clone(), s.univers.cadre.clone());
    let cran = s.personnage.borrow().cran.clone();
    let mut m = crate::monde::creer(s.des(), &genre, None).unwrap();
    crate::trame::creer_dans(&mut m, s.des(), crate::trame::NomDeType::Standard, &cran, 1).unwrap();
    crate::noms::installer(&mut m, &genre, &cadre);
    crate::pnj::installer(&mut m, &genre);
    crate::meteo::installer(&mut m, s.des(), &genre, &cadre, 1);
    crate::lieux::installer(&mut m, s.des(), &genre).unwrap();
    crate::rencontres::installer(&mut m, &genre);
    s.monde = Some(m);
}

/// Une session de référence de `releve.py`, avec des dés à graine.
pub(crate) fn session_de_reference(nom: &str, graine: i128) -> Session {
    match nom {
        "kaito" => session_avec_des(Des::avec_graine(graine)),
        "banc" => session_du_banc(Des::avec_graine(graine)),
        "banc_fantasy" => session_du_banc_fantasy(Des::avec_graine(graine)),
        "monde" => {
            let mut s = session_du_banc(Des::avec_graine(graine));
            avec_monde(&mut s);
            s
        }
        "kaito_monde" => {
            let mut s = session_avec_des(Des::avec_graine(graine));
            avec_monde(&mut s);
            s
        }
        autre => panic!("session de référence inconnue : {autre}"),
    }
}

/// `session` de test_outils.py, avec d'autres dés.
pub(crate) fn session_avec_des(des: Des) -> Session {
    let univers = cyberpunk();
    let kaito = univers
        .creer_personnage("Netrunner", &[], DEBUTANT, &fiche_kaito())
        .unwrap();
    let options = OptionsSession {
        arme: Some("Pistolet lourd Arasaka".into()),
        armure: Some("Veste renforcée".into()),
        ..OptionsSession::default()
    };
    Session::nouvelle(univers, kaito, des, options).unwrap()
}

/// Un JSON écrit comme le compare le test : clés dans leur ordre, indenté.
pub(crate) fn texte(valeur: &Value) -> String {
    serde_json::to_string_pretty(valeur).unwrap()
}

/// Rejoue les scénarios relevés avec le vrai Python (`releve.py`) et compare chaque résultat, clés et ordre compris.
/// `preparer` : ce que le scénario fait à la session avant le premier appel (par son nom).
pub(crate) fn rejouer_scenarios(reference: &str, preparer: &dyn Fn(&str, &mut Session)) {
    let scenarios: Value = serde_json::from_str(reference).unwrap();
    for (n, scenario) in scenarios.as_array().unwrap().iter().enumerate() {
        let nom = scenario["session"].as_str().unwrap();
        let graine = scenario["graine"].as_i64().unwrap();
        let mut s = session_de_reference(nom, i128::from(graine));
        preparer(
            scenario
                .get("preparation")
                .and_then(Value::as_str)
                .unwrap_or_default(),
            &mut s,
        );
        let appels = scenario["appels"].as_array().unwrap();
        let attendus = scenario["resultats"].as_array().unwrap();
        for (k, (appel, attendu)) in appels.iter().zip(attendus).enumerate() {
            let outil = appel[0].as_str().unwrap();
            let obtenu = s.appeler(outil, appel[1].clone());
            assert_eq!(
                texte(&obtenu),
                texte(attendu),
                "scénario {n} ({nom}, graine {graine}), appel {k} : {outil} {}",
                appel[1]
            );
        }
        if let Some(journal) = scenario.get("journal").and_then(Value::as_array) {
            for (entree, attendue) in s.journal.iter().zip(journal) {
                assert_eq!(entree.outil, attendue["outil"].as_str().unwrap());
                assert_eq!(
                    texte(&entree.arguments),
                    texte(&attendue["arguments"]),
                    "journal, scénario {n}"
                );
            }
        }
    }
}

/// `banc.EQUIPEMENT_KAITO`.
pub(crate) fn equipement_kaito() -> ChoixDepart {
    crate::univers::tests::equipement_kaito()
}

/// L'erreur d'un résultat (vide s'il n'y en a pas).
pub(crate) fn erreur(r: &Value) -> String {
    r.get("erreur")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Les noms des outils sous la main du MJ.
pub(crate) fn noms(s: &Session) -> std::collections::BTreeSet<String> {
    s.schemas()
        .iter()
        .filter_map(|o| o["function"]["name"].as_str().map(str::to_string))
        .collect()
}
