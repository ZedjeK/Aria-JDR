//! `test_pnj.py` : les PNJ tirés par le moteur (REGLES.md 15.2) quand le MJ les crée par leur rôle.

use serde_json::json;

use super::monde::{imposes, petit, session_monde};
use super::*;
use crate::monde::Monde;
use crate::pnj::{ELITE, FORTE, MOYENNE};

fn monde() -> Monde {
    let mut etat = petit();
    crate::noms::installer(&mut etat, "Cyberpunk", "Osaka");
    crate::pnj::installer(&mut etat, "Cyberpunk");
    etat
}

fn creer(s: &mut Session, identifiant: &str, role: &str, menace: &str, plus: Value) -> Value {
    let mut arguments = json!({"identifiant": identifiant, "sexe": "homme", "camp": "ennemis", "role": role, "menace": menace});
    for (cle, v) in plus.as_object().unwrap() {
        arguments[cle] = v.clone();
    }
    s.appeler("creer_pnj", arguments)
}

/// Une session dont les dés donnent les valeurs imposées, puis des 1.
fn des_libres(valeurs: &[u32]) -> Session {
    let mut s = session_monde(&[], monde());
    s.remplacer_des(imposes(valeurs));
    s
}

#[test]
fn creer_pnj_ne_prend_plus_de_chiffres() {
    let mut s = des_libres(&[]);
    let schemas = s.schemas();
    let schema = &schemas
        .iter()
        .find(|o| o["function"]["name"] == "creer_pnj")
        .unwrap()["function"]["parameters"];
    let cles: BTreeSet<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        cles,
        BTreeSet::from([
            "identifiant",
            "sexe",
            "origine",
            "faction",
            "camp",
            "role",
            "menace",
            "vehicule"
        ])
    );
    assert_eq!(
        schema["required"],
        json!(["identifiant", "camp", "role", "menace"])
    );
    assert!(
        erreur(&creer(&mut s, "g", "voyou", MOYENNE, json!({"combat": 85}))).contains("Paramètre inconnu")
    );
    let r = creer(&mut s, "g", "voyou", MOYENNE, json!({}));
    assert_eq!(
        (&r["combat"], &r["pv"], &r["role"], &r["menace"]),
        (&json!(42), &json!(11), &json!("voyou"), &json!(MOYENNE))
    );
    // les noms de l'univers
    assert_eq!(
        r["competences"],
        json!({"Intimidation": 55, "Infiltration": 55, "Doigts agiles": 55})
    );
    assert_eq!(r["nom"], "Haruto Sato");
    assert!(commerce_vrai(&r["caractere"]) && commerce_vrai(&r["signe"]) && commerce_vrai(&r["arme"]));
    let fiche = s.combattant("g").unwrap().fiche.pnj().unwrap().clone();
    assert_eq!(
        (fiche.combat, fiche.pv_max(), fiche.competences["Discrétion"]),
        (42, 11, 55)
    );
}

#[test]
fn la_mission_en_cours_plafonne_la_menace() {
    let mut s = des_libres(&[]);
    assert!(erreur(&creer(&mut s, "g", "tueur", ELITE, json!({}))).contains("hors mission"));
    s.personnage.borrow_mut().missions.insert(
        "vol".into(),
        json!({"recompense": 500, "avance": 0, "danger": "simple"}),
    );
    assert!(erreur(&creer(&mut s, "g", "voyou", FORTE, json!({}))).contains("pour une mission de ce danger"));
    // une offre du moteur
    s.personnage.borrow_mut().missions.insert(
        "raid".into(),
        json!({"recompense": 0, "avance": 0, "offre": {"danger": "dangereuse"}}),
    );
    assert_eq!(creer(&mut s, "g", "tueur", ELITE, json!({}))["menace"], ELITE);
}

#[test]
fn un_seul_pnj_d_elite_par_scene() {
    let mut s = des_libres(&[]);
    s.personnage.borrow_mut().missions.insert(
        "raid".into(),
        json!({"recompense": 5000, "avance": 0, "danger": "dangereuse"}),
    );
    assert!(
        creer(&mut s, "a", "tueur", ELITE, json!({}))
            .get("erreur")
            .is_none()
    );
    assert!(erreur(&creer(&mut s, "b", "tueur", ELITE, json!({}))).contains("Un seul PNJ d'élite par scène"));
    let r = s.appeler(
        "fin_scene",
        json!({"titre": "Le raid", "moments_forts": "Le tueur a fui par les toits."}),
    );
    assert!(r.get("erreur").is_none());
    assert!(
        creer(&mut s, "b", "tueur", ELITE, json!({}))
            .get("erreur")
            .is_none()
    );
}

#[test]
fn une_campagne_d_avant_garde_les_chiffres_libres() {
    let mut s = session(&[]);
    let schemas = s.schemas();
    let schema = &schemas
        .iter()
        .find(|o| o["function"]["name"] == "creer_pnj")
        .unwrap()["function"]["parameters"];
    assert!(schema["required"].as_array().unwrap().contains(&json!("combat")));
    assert!(schema["properties"].get("role").is_none());
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "g", "nom": "Ganger", "camp": "ennemis", "combat": 45, "pv": 10}),
    );
    assert_eq!(r["pv"], 10);
    assert!(r.get("role").is_none());
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "h", "nom": "X", "camp": "ennemis"}),
    );
    assert!(erreur(&r).contains("combat"));
}

#[test]
fn le_pnj_garde_son_caractere_pour_le_plan_du_round() {
    let mut s = des_libres(&[]);
    let r = creer(&mut s, "g", "voyou", MOYENNE, json!({}));
    assert!(commerce_vrai(&r["caractere"]));
    assert_eq!(
        s.combattant("g").unwrap().caractere,
        r["caractere"].as_str().unwrap()
    );
}
