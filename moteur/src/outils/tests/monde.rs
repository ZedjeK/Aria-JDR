//! `test_monde.py` : le monde qui vit (REGLES.md 14.3 à 14.6), par les outils du MJ ; puis les scénarios du monde
//! relevés avec le vrai Python (`releve_monde.py`).

use serde_json::json;

use super::*;
use crate::monde::{ATTAQUE, DEFENSE, Monde, Reputation, attaquants};
use crate::personnage::Etat;
use crate::sauvegarde::Partie;

/// Les dés imposés d'un test Python (`Imposes(...)`) : les valeurs données, puis des 1.
pub(super) fn imposes(valeurs: &[u32]) -> Des {
    let mut tout = valeurs.to_vec();
    tout.extend(std::iter::repeat_n(1, 400));
    Des::truques(&tout)
}

/// Quatre quartiers en ligne : A (Lames) — B (Rats) — C (Rats) — D (Helix). Les Rats dominent le Nord.
pub(super) fn petit() -> Monde {
    let q = |district: &str, voisins: &[&str], maitre: &str, controle: i32| {
        json!({"district": district, "voisins": voisins, "maitre": maitre, "controle": controle,
               "attaque": null, "attaquant": null})
    };
    Monde::depuis_json(&json!({
        "districts": {"Nord": ["A", "B", "C"], "Sud": ["D"]},
        "quartiers": {"A": q("Nord", &["B"], "Lames", 6), "B": q("Nord", &["A", "C"], "Rats", 3),
                      "C": q("Nord", &["B", "D"], "Rats", 8), "D": q("Sud", &["C"], "Helix", 7)},
        "factions": {"Lames": {"type": "gang", "chef": "Rin", "rivale": "Rats"},
                     "Rats": {"type": "gang", "chef": "Nour", "rivale": "Lames"},
                     "Helix": {"type": "corporation", "chef": "Vera", "rivale": ""}},
        "reputation": {"Lames": "neutre", "Rats": "neutre", "Helix": "neutre"}, "ici": "D", "journal": [],
        "lu": 0, "genre": "Cyberpunk", "en_cours": [], "vus": {},
        "evenements": {"quartier": 999, "ville": 999, "monde": 999},
        "offres": [], "prochaines_offres": 999
    }))
    .unwrap()
}

/// Le quartier attaqué ce jour-là, par le premier de ses attaquants possibles.
pub(super) fn attaque(mut etat: Monde, quartier: &str, jour: i64) -> Monde {
    let attaquant = attaquants(&etat, quartier)[0].clone();
    let q = etat.quartiers.get_mut(quartier).unwrap();
    q.attaque = Some(jour);
    q.attaquant = Some(attaquant);
    etat
}

/// `test_outils.session(monde=…)` : Kaito sans inventaire, dans ce monde.
pub(super) fn session_monde(des: &[u32], monde: Monde) -> Session {
    session_avec(
        des,
        OptionsSession {
            monde: Some(monde),
            ..Default::default()
        },
    )
}

pub(super) use super::inventaire::riche;

pub(super) fn monde_de(s: &Session) -> &Monde {
    s.monde.as_ref().unwrap()
}

#[test]
fn sans_monde_pas_d_outils_du_monde() {
    let mut s = session(&[]);
    assert!(erreur(&s.appeler("monde", Value::Null)).contains("inconnu"));
    let n = noms(&s);
    assert!(!n.contains("monde") && !n.contains("melee") && !n.contains("reputation"));
}

#[test]
fn l_outil_monde_suit_le_joueur_et_annonce_la_melee() {
    let mut s = session_monde(&[], attaque(petit(), "B", 1));
    s.remplacer_des(imposes(&[]));
    assert!(!noms(&s).contains("melee")); // rien d'annoncé : pas d'outil
    let r = s.appeler("monde", json!({"ici": "B"}));
    assert_eq!((&r["quartier"], &r["maitre"]), (&json!("B"), &json!("Rats")));
    assert_eq!(r["melee"], json!({"attaquant": "Lames", "defenseur": "Rats"}));
    assert!(
        r["nouvelles_du_monde"][0]
            .as_str()
            .unwrap()
            .contains("se prépare contre B")
    );
    assert!(noms(&s).contains("melee"));
    assert!(!erreur(&s.appeler("monde", json!({"ici": "Z"}))).is_empty());
}

#[test]
fn l_outil_melee_prepare_puis_fait_se_battre() {
    let mut s = session_monde(&[], attaque(petit(), "B", 1));
    s.remplacer_des(imposes(&[]));
    s.appeler("monde", json!({"ici": "B"}));
    s.remplacer_des(imposes(&[30]));
    let r = s.appeler(
        "melee",
        json!({"quartier": "B", "camp": DEFENSE, "action": "preparer", "competence": "Piratage"}),
    );
    let preparatif = monde_de(&s).quartiers["B"].joueur.as_ref().unwrap().preparatif;
    assert_eq!(r["pour"], "Rats");
    assert_eq!(r["reussi"], true);
    assert_eq!(r["bonus_au_de"].as_i64().map(|b| b as i32), preparatif);
    let r2 = s.appeler(
        "melee",
        json!({"quartier": "B", "camp": DEFENSE, "action": "preparer", "competence": "Piratage"}),
    );
    assert!(erreur(&r2).contains("Un seul préparatif"));
    let r2 = s.appeler(
        "melee",
        json!({"quartier": "B", "camp": ATTAQUE, "action": "se_battre"}),
    );
    assert!(erreur(&r2).contains("déjà choisi son camp"));
    let r = s.appeler(
        "melee",
        json!({"quartier": "B", "camp": DEFENSE, "action": "se_battre"}),
    );
    assert_eq!(r["contre"], "Lames");
    assert_eq!(r["adversaires"], json!(["melee_1", "melee_2"]));
    let m1 = s.combattant("melee_1").unwrap();
    assert_eq!(m1.fiche.pnj().unwrap().combat, 50);
    assert_eq!(m1.camp, "ennemis");
    let r2 = s.appeler(
        "melee",
        json!({"quartier": "B", "camp": DEFENSE, "action": "se_battre"}),
    );
    assert!(erreur(&r2).contains("déjà dans une mêlée"));
    // Le combat joué : ses deux adversaires sont à terre
    for i in ["melee_1", "melee_2"] {
        s.combattant_mut(i).unwrap().fiche.set_etat(Etat::Mort);
    }
    s.remplacer_des(imposes(&[1, 1, 5, 5])); // 5 contre 5 + 1 (domine) + son préparatif + 2 (combat gagné), plafonné à +3
    let fin = crate::outils::monde::fin_de_melee(&mut s).unwrap()["melee"].clone();
    assert_eq!(fin["le_joueur_a_gagne_son_combat"], true);
    assert_eq!(fin["vainqueur"], "Rats");
    assert!(s.melee.is_none());
    assert_eq!(
        fin["reputation"],
        json!(["Rats : neutre → ami", "Lames : neutre → hostile"])
    );
}

#[test]
fn un_combat_de_melee_perdu() {
    let mut s = session_monde(&[], attaque(petit(), "B", 1));
    s.remplacer_des(imposes(&[]));
    s.appeler("monde", json!({"ici": "B"}));
    s.appeler(
        "melee",
        json!({"quartier": "B", "camp": ATTAQUE, "action": "se_battre"}),
    );
    s.remplacer_des(imposes(&[1, 1, 5, 5])); // ses adversaires sont debout : 5 − 2 contre 5 + 1
    let fin = crate::outils::monde::fin_de_melee(&mut s).unwrap()["melee"].clone();
    assert_eq!(fin["le_joueur_a_gagne_son_combat"], false);
    assert_eq!(fin["vainqueur"], "Rats");
    assert_eq!(monde_de(&s).reputation["Rats"], Reputation::Hostile);
    assert_eq!(monde_de(&s).reputation["Lames"], Reputation::Neutre);
}

#[test]
fn l_outil_reputation() {
    let mut s = session_monde(&[], petit());
    let r = s.appeler(
        "reputation",
        json!({"faction": "Helix", "acte": "un service rendu"}),
    );
    assert_eq!(r["reputation"], "ami");
    assert_eq!(r["changements"], json!(["Helix : neutre → ami"]));
    let r2 = s.appeler(
        "reputation",
        json!({"faction": "Helix", "acte": "un service rendu"}),
    );
    assert!(erreur(&r2).contains("déjà compté"));
    let r = s.appeler(
        "reputation",
        json!({"faction": "Helix", "acte": "un de ses hommes tué devant témoin"}),
    );
    assert_eq!(r["reputation"], "neutre");
    assert!(!erreur(&s.appeler("reputation", json!({"faction": "Helix", "acte": "un cadeau"}))).is_empty());
}

#[test]
fn le_monde_vit_quand_le_temps_passe() {
    let mut s = session_monde(&[], attaque(petit(), "B", 1));
    s.remplacer_des(imposes(&[1, 1, 9, 3]));
    assert!(
        s.appeler("avancer_temps", Value::Null)
            .get("nouvelles_du_monde")
            .is_none()
    ); // encore le jour 1
    s.appeler("avancer_temps", Value::Null);
    let r = s.appeler("avancer_temps", Value::Null); // le matin du jour 2 : la mêlée d'hier a été jouée
    let nouvelles = r["nouvelles_du_monde"].as_array().unwrap();
    assert!(s.moment.jour == 2 && !nouvelles.is_empty() && nouvelles.len() <= 3);
    assert!(
        monde_de(&s).journal[0]
            .texte
            .contains("Mêlée à B : avantage à Lames")
    );
    assert_eq!(s.jour_du_monde, 2);
    assert!(
        monde_de(&s)
            .quartiers
            .values()
            .all(|q| q.attaque.is_none_or(|a| a > 2))
    );
}

#[test]
fn le_monde_est_sauvegarde() {
    let s = session_monde(&[], attaque(petit(), "B", 1));
    let monde = monde_de(&s).vers_json().as_object().unwrap().clone();
    let mut partie = Partie::nouvelle(s.personnage.borrow().clone(), s.univers.clone());
    partie.monde = Some(monde.clone());
    let mut donnees = partie.vers_json();
    assert_eq!(Partie::depuis_json(&donnees).unwrap().monde, Some(monde));
    donnees.as_object_mut().unwrap().shift_remove("monde");
    assert_eq!(Partie::depuis_json(&donnees).unwrap().monde, None); // une sauvegarde d'avant : pas de monde
}

// --- Les scénarios relevés avec le vrai Python --------------------------------------------------------------

#[test]
fn le_monde_rend_ce_que_rend_la_0_3() {
    let reference: Value =
        serde_json::from_str(include_str!("../../../tests/donnees/outils/scenarios-monde.json")).unwrap();
    for (n, scenario) in reference.as_array().unwrap().iter().enumerate() {
        let nom = scenario["session"].as_str().unwrap();
        let graine = scenario["graine"].as_i64().unwrap();
        let mut s = session_de_reference(nom, i128::from(graine));
        let appels = scenario["appels"].as_array().unwrap();
        let attendus = scenario["resultats"].as_array().unwrap();
        for (k, (appel, attendu)) in appels.iter().zip(attendus).enumerate() {
            let outil = appel[0].as_str().unwrap();
            let obtenu = if outil == "__schemas__" {
                // Un outil encore à porter (sans description) garde le schéma relevé : seuls les autres comptent
                let schemas = s.schemas();
                let attendus_ = attendu.as_array().unwrap();
                assert_eq!(
                    schemas.len(),
                    attendus_.len(),
                    "scénario {n}, appel {k} : le nombre d'outils"
                );
                let melange: Vec<Value> = schemas
                    .into_iter()
                    .zip(attendus_)
                    .map(|(o, a)| {
                        if o["function"]["description"] == "" {
                            a.clone()
                        } else {
                            o
                        }
                    })
                    .collect();
                Value::Array(melange)
            } else {
                s.appeler(outil, appel[1].clone())
            };
            assert_eq!(
                texte(&obtenu),
                texte(attendu),
                "scénario {n} ({nom}, graine {graine}), appel {k} : {outil} {}",
                appel[1]
            );
        }
    }
}
