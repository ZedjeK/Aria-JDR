//! `test_noms.py` : les noms des PNJ (REGLES.md 15.1), tirés par le moteur quand le MJ les crée ou les note.

use serde_json::json;

use super::monde::{monde_de, petit, session_monde};
use super::*;
use crate::monde::Monde;

fn monde() -> Monde {
    let mut etat = petit();
    crate::noms::installer(&mut etat, "Cyberpunk", "Osaka sous la pluie acide");
    etat
}

fn profil(plus: Value) -> Value {
    let mut arguments = json!({"camp": "ennemis", "combat": 45, "pv": 10});
    for (cle, v) in plus.as_object().unwrap() {
        arguments[cle] = v.clone();
    }
    arguments
}

fn creer_pnj_schema(s: &Session) -> Value {
    let schemas = s.schemas();
    schemas
        .iter()
        .find(|o| o["function"]["name"] == "creer_pnj")
        .unwrap()["function"]["parameters"]
        .clone()
}

#[test]
fn creer_pnj_tire_le_nom() {
    let mut s = session_monde(&[1, 1, 1], monde());
    let proprietes = creer_pnj_schema(&s);
    assert!(proprietes["properties"].get("nom").is_none());
    assert!(!proprietes["required"].as_array().unwrap().contains(&json!("nom")));
    assert_eq!(
        proprietes["properties"]["sexe"]["enum"],
        json!(["homme", "femme"])
    );
    let r = s.appeler(
        "creer_pnj",
        profil(json!({"identifiant": "ganger", "sexe": "homme"})),
    );
    assert_eq!(r["nom"], "Haruto Sato");
    assert_eq!(s.combattant("ganger").unwrap().nom(), "Haruto Sato");
}

#[test]
fn le_mj_ne_peut_plus_donner_de_nom_ni_oublier_le_sexe() {
    let mut s = session_monde(&[], monde());
    assert!(
        erreur(&s.appeler("creer_pnj", profil(json!({"identifiant": "g", "nom": "Bob"}))))
            .contains("Paramètre inconnu")
    );
    assert!(erreur(&s.appeler("creer_pnj", profil(json!({"identifiant": "g"})))).contains("sexe"));
    assert!(!s.a_le_pnj("g"));
    let mut chefs: Vec<String> = monde_de(&s).factions.values().map(|f| f.chef.clone()).collect();
    chefs.sort();
    assert_eq!(crate::noms::lire(monde_de(&s)).unwrap().pris, chefs);
}

#[test]
fn un_gang_donne_un_surnom_une_autre_faction_non() {
    let mut s = session_monde(&[1, 1, 1, 1, 1, 1, 2, 1], monde());
    let r = s.appeler(
        "creer_pnj",
        profil(json!({"identifiant": "a", "sexe": "homme", "faction": "Lames"})),
    );
    assert_eq!(r["nom"], "Haruto Sato, dit Rasoir");
    let r = s.appeler(
        "creer_pnj",
        profil(json!({"identifiant": "b", "sexe": "homme", "faction": "Helix"})),
    );
    assert_eq!(r["nom"], "Ren Sato");
}

#[test]
fn noter_un_pnj_deja_cree_garde_son_nom() {
    let mut s = session_monde(&[1, 1, 1], monde());
    s.appeler(
        "creer_pnj",
        profil(json!({"identifiant": "ganger", "sexe": "homme"})),
    );
    let r = s.appeler(
        "noter_pnj",
        json!({"identifiant": "ganger", "role": "voyou du canal", "attitude": "méfiant"}),
    );
    assert_eq!(r["nom"], "Haruto Sato");
    let encore = s.appeler(
        "noter_pnj",
        json!({"identifiant": "ganger", "role": "voyou du canal", "attitude": "hostile"}),
    );
    assert_eq!(encore["nom"], "Haruto Sato");
    assert_eq!(encore["attitude"], "hostile");
}

#[test]
fn noter_un_nouveau_pnj_tire_son_nom() {
    let mut s = session_monde(&[6, 2, 2], monde());
    let r = s.appeler(
        "noter_pnj",
        json!({"identifiant": "doc", "sexe": "femme", "role": "charcudoc", "attitude": "amicale"}),
    );
    assert_eq!(r["nom"], "Ji-woo Lee");
    let r = s.appeler(
        "noter_pnj",
        json!({"identifiant": "x", "role": "passant", "attitude": "neutre"}),
    );
    assert!(erreur(&r).contains("sexe"));
}

#[test]
fn une_campagne_d_avant_garde_le_nom_libre() {
    let mut s = session(&[]);
    let proprietes = creer_pnj_schema(&s);
    assert!(proprietes["required"].as_array().unwrap().contains(&json!("nom")));
    assert!(proprietes["properties"].get("sexe").is_none());
    assert_eq!(
        s.appeler("creer_pnj", profil(json!({"identifiant": "g", "nom": "Ganger"})))["nom"],
        "Ganger"
    );
    let r = s.appeler(
        "noter_pnj",
        json!({"identifiant": "g", "nom": "Ganger", "role": "voyou", "attitude": "hostile"}),
    );
    assert_eq!(r["nom"], "Ganger");
}
