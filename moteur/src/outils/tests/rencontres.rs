//! `test_rencontres.py` : les rencontres de rue (REGLES.md 15.5) par les outils du MJ.

use serde_json::json;

use super::monde::{imposes, monde_de, petit, riche};
use super::*;
use crate::monde::Monde;
use crate::rencontres::SCENE;
use crate::temps::{Moment, Periode};

/// Le petit monde, avec ses noms, ses rôles et ses rencontres. A est disputé (les Rats sont à côté) ; D est calme,
/// dans un district que Helix domine.
fn monde(ici: &str) -> Monde {
    let mut etat = petit();
    etat.ici = ici.to_string();
    crate::noms::installer(&mut etat, "Cyberpunk", "Osaka");
    crate::pnj::installer(&mut etat, "Cyberpunk");
    crate::rencontres::installer(&mut etat, "Cyberpunk");
    etat
}

/// `partie(u, etat, *des)` : le Python prend la session de test_inventaire (Yuki, l'après-midi) ; ici, celle du banc.
fn partie(etat: Monde, des: &[u32]) -> Session {
    let mut s = riche(0, imposes(des));
    s.monde = Some(etat);
    s
}

fn proprietes_de_creer_pnj(s: &Session) -> Value {
    let schemas = s.schemas();
    schemas
        .iter()
        .find(|o| o["function"]["name"] == "creer_pnj")
        .unwrap()["function"]["parameters"]
        .clone()
}

#[test]
fn entrer_dans_un_quartier_peut_amener_une_rencontre() {
    let mut s = partie(monde("B"), &[1, 1, 1]); // la rencontre, une scène, la première
    let r = s.appeler("monde", json!({"ici": "A"}));
    let vue = &r["rencontre_de_rue"];
    assert_eq!(vue["famille"], SCENE);
    assert_eq!(vue["pnj"]["nom"], "Haruto Sato");
    assert!(
        s.appeler("monde", json!({"ici": "B"}))
            .get("rencontre_de_rue")
            .is_none()
    ); // une seule par jour
}

#[test]
fn relire_le_monde_sans_bouger_ne_tire_rien() {
    let mut s = partie(monde("A"), &[1, 1, 1]);
    assert!(s.appeler("monde", json!({})).get("rencontre_de_rue").is_none());
    assert!(
        s.appeler("monde", json!({"ici": "A"}))
            .get("rencontre_de_rue")
            .is_none()
    );
    assert_eq!(monde_de(&s).autres["rencontres"]["jour"], 0);
}

#[test]
fn la_nuit_ajoute_une_face() {
    let mut s = partie(monde("C"), &[3]);
    s.moment = Moment::new(1, Periode::Nuit);
    s.jour_du_monde = 1;
    assert!(
        s.appeler("monde", json!({"ici": "D"}))
            .get("rencontre_de_rue")
            .is_some()
    ); // 3 sur 1d10 : de jour, rien
}

#[test]
fn une_rumeur_ouvre_une_offre_de_mission() {
    let mut s = partie(monde("B"), &[1, 4, 2]); // une occasion, la deuxième : le fixer qui a un travail
    let r = s.appeler("monde", json!({"ici": "A"}));
    let identifiant = r["rencontre_de_rue"]["offre_de_mission"].clone();
    assert!(
        r["offres_de_mission"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["id"] == identifiant)
    );
    let offres = monde_de(&s).autres["offres"].as_array().unwrap().clone();
    assert_eq!(
        offres.iter().find(|o| o["id"] == identifiant).unwrap()["source"],
        "rencontre"
    );
}

#[test]
fn creer_le_pnj_de_la_rencontre() {
    let mut s = partie(monde("B"), &[1, 6, 1]); // un danger : trois voyous
    let croise = s.appeler("monde", json!({"ici": "A"}))["rencontre_de_rue"]["pnj"].clone();
    assert_eq!(
        proprietes_de_creer_pnj(&s)["properties"]["rencontre"]["type"],
        "boolean"
    );
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "racketteur", "camp": "ennemis", "rencontre": true}),
    );
    assert_eq!(
        (&r["nom"], &r["role"], &r["menace"]),
        (&croise["nom"], &json!("voyou"), &croise["menace"])
    );
    assert_eq!(
        (&r["caractere"], &r["signe"]),
        (&croise["caractere"], &croise["signe"])
    );
    // Il ne se crée qu'une fois : le champ disparaît, et ses complices se créent comme les autres PNJ
    assert!(
        proprietes_de_creer_pnj(&s)["properties"]
            .get("rencontre")
            .is_none()
    );
    let autre = s.appeler(
        "creer_pnj",
        json!({"identifiant": "complice", "camp": "ennemis", "sexe": "homme", "role": "voyou", "menace": "faible"}),
    );
    assert_ne!(autre["nom"], croise["nom"]);
}

#[test]
fn sans_rencontre_en_cours_le_champ_n_existe_pas() {
    let mut s = partie(monde("A"), &[]);
    assert!(
        proprietes_de_creer_pnj(&s)["properties"]
            .get("rencontre")
            .is_none()
    );
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "x", "camp": "ennemis", "rencontre": true}),
    );
    assert!(erreur(&r).contains("Paramètre inconnu"));
}
