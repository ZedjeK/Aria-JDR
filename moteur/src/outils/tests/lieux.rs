//! `test_lieux.py` : le commerce passe par les lieux du quartier, l'enquête révèle un lieu caché, le tenancier d'un
//! lieu se crée par les outils du MJ (les tests du module seul sont dans `lieux.rs`).

use serde_json::json;

use super::inventaire::session_yuki;
use super::*;
use crate::monde::Monde;
use crate::noms::essais::{imposes, petit};

/// Le petit monde avec ses lieux (`carte` de test_lieux.py) : sans dés imposés, tout sort sur 1.
fn carte(ici: &str) -> Monde {
    let mut etat = petit();
    etat.ici = ici.to_string();
    crate::noms::installer(&mut etat, "Cyberpunk", "Osaka");
    crate::pnj::installer(&mut etat, "Cyberpunk");
    crate::lieux::installer(&mut etat, &mut imposes(&[]), "Cyberpunk").unwrap();
    etat
}

/// `partie(u, etat, argent, des)` de test_lieux.py.
fn partie(etat: Monde, des: Des) -> Session {
    let mut s = session_yuki("solo", des);
    s.monde = Some(etat);
    s.personnage.borrow_mut().argent = 10000;
    s
}

fn investigation(s: &Session) -> String {
    s.noms_competences
        .iter()
        .find(|(_, socle)| *socle == "Investigation")
        .unwrap()
        .0
        .clone()
}

#[test]
fn on_achete_une_arme_la_ou_on_en_vend() {
    let mut s = partie(carte("C"), Des::avec_graine(1));
    let refus = erreur(&s.appeler("acheter", json!({"objet": "Katana"})));
    assert!(
        refus.contains("une armurerie") && refus.contains("armurerie Orchidée noire"),
        "{refus}"
    );
    assert_eq!(s.personnage.borrow().argent, 10000);
    // du matériel : le marché du quartier
    assert_eq!(
        s.appeler("acheter", json!({"objet": "Gilet tactique moyen"}))["achete"],
        true
    );
    s.monde.as_mut().unwrap().ici = "B".into();
    assert_eq!(s.appeler("acheter", json!({"objet": "Katana"}))["achete"], true);
}

#[test]
fn le_marche_noir_passe_par_un_contact_pas_par_un_lieu() {
    let mut s = partie(carte("C"), Des::avec_graine(1));
    let stock = s.appeler(
        "voir_boutique",
        json!({"vendeur": "fixer_jin", "marche_noir": true}),
    )["stock"]
        .clone();
    if let Some(premier) = stock.as_array().and_then(|l| l.first()) {
        let r = s.appeler(
            "acheter",
            json!({"objet": premier["objet"], "etat": "marché noir", "vendeur": "fixer_jin"}),
        );
        assert!(!erreur(&r).contains("armurerie"));
    }
}

#[test]
fn on_se_fait_soigner_dans_une_clinique() {
    let mut s = partie(carte("C"), Des::avec_graine(1));
    let r = s.appeler("payer", json!({"service": "une consultation ou un soin"}));
    assert!(erreur(&r).contains("un lieu où se faire soigner"));
    // un service ordinaire reste libre
    assert!(
        s.appeler("payer", json!({"service": "un repas correct"}))["prix"]
            .as_i64()
            .unwrap()
            > 0
    );
    s.monde.as_mut().unwrap().ici = "D".into();
    assert!(
        s.appeler("payer", json!({"service": "une consultation ou un soin"}))["prix"]
            .as_i64()
            .unwrap()
            > 0
    );
}

#[test]
fn une_campagne_sans_lieux_garde_son_commerce() {
    let mut s = partie(petit(), Des::avec_graine(1));
    assert_eq!(s.appeler("acheter", json!({"objet": "Katana"}))["achete"], true);
}

#[test]
fn une_enquete_reussie_revele_le_lieu_cache() {
    let mut s = partie(carte("D"), Des::truques(&[1, 99, 1]));
    let fouille = json!({"competence": investigation(&s), "difficulte": "normale", "fouille_quartier": true});
    let r = s.appeler("test_competence", fouille.clone());
    assert!(
        r["reussi"] == true && r["lieu_trouve"].as_str().unwrap().contains("planque Vapeur"),
        "{r}"
    );
    let rate = s.appeler("test_competence", fouille.clone());
    assert!(rate["reussi"] == false && rate.get("lieu_trouve").is_none());
    let encore = s.appeler("test_competence", fouille);
    assert!(encore["reussi"] == true && encore.get("lieu_trouve").is_none()); // il n'y en a qu'un par quartier
}

#[test]
fn une_enquete_qui_ne_fouille_pas_le_quartier_ne_revele_rien() {
    let mut s = partie(carte("D"), Des::truques(&[1, 1]));
    let nom = investigation(&s);
    let schemas = s.schemas();
    let schema = &schemas
        .iter()
        .find(|o| o["function"]["name"] == "test_competence")
        .unwrap()["function"];
    assert!(
        schema["parameters"]["properties"]
            .get("fouille_quartier")
            .is_some()
    );
    let r = s.appeler(
        "test_competence",
        json!({"competence": nom, "difficulte": "normale", "pourquoi": "examiner le corps"}),
    );
    assert!(r["reussi"] == true && r.get("lieu_trouve").is_none());
    let r = s.appeler(
        "test_competence",
        json!({"competence": nom, "difficulte": "normale", "fouille_quartier": true}),
    );
    // le lieu était toujours là
    assert!(r["reussi"] == true && r["lieu_trouve"].as_str().unwrap().contains("planque Vapeur"));
}

#[test]
fn creer_le_tenancier_d_un_lieu() {
    let mut s = partie(carte("D"), imposes(&[]));
    let schemas = s.schemas();
    let schema = &schemas
        .iter()
        .find(|o| o["function"]["name"] == "creer_pnj")
        .unwrap()["function"]["parameters"];
    assert_eq!(schema["properties"]["tenancier"]["enum"][0], "bar Dragon pâle");
    assert_eq!(schema["required"], json!(["identifiant", "camp"]));
    let patron = crate::lieux::lieu(s.monde.as_ref().unwrap(), "bar Dragon pâle")
        .unwrap()
        .tenancier;
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "patron", "camp": "neutres", "tenancier": "bar Dragon pâle"}),
    );
    assert_eq!(
        (&r["nom"], &r["role"], &r["menace"]),
        (&json!(patron.nom), &json!("commerçant"), &json!("faible"))
    );
    assert_eq!(
        (&r["caractere"], &r["signe"]),
        (&json!(patron.caractere), &json!(patron.signe))
    );
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "x", "camp": "neutres", "tenancier": "bar Lotus blanc"}),
    );
    assert!(erreur(&r).contains("doit être l'une de ces valeurs"));
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "y", "camp": "neutres", "sexe": "homme"}),
    );
    assert!(erreur(&r).contains("role"));
}

#[test]
fn l_outil_monde_donne_les_lieux_et_les_fait_connaitre() {
    let mut s = partie(carte("D"), imposes(&[]));
    let r = s.appeler("monde", json!({"ici": "A"}));
    let lieux: Vec<&Value> = r["lieux"].as_array().unwrap().iter().collect();
    let noms: Vec<&str> = lieux
        .iter()
        .take(3)
        .map(|l| l["lieu"].as_str().unwrap())
        .collect();
    assert_eq!(
        noms,
        ["bar Lotus blanc", "club Dernier Signal", "marché Zéro Absolu"]
    );
    assert_eq!(lieux[0]["tenancier"], "Haruto Sato");
    assert_eq!(lieux[2]["on_y_trouve"], json!(["materiel"]));
    assert!(
        r["consigne_lieux"]
            .as_str()
            .unwrap()
            .contains("n'en invente aucun")
    );
    assert!(r.get("lieu_indique").is_none());
    assert_eq!(
        s.monde.as_ref().unwrap().autres["lieux"]["connus"],
        json!(["D", "A"])
    );
}

#[test]
fn une_faction_amie_indique_le_lieu_cache() {
    let mut etat = carte("D");
    etat.reputation
        .insert("Lames".into(), crate::monde::Reputation::Ami);
    let mut s = partie(etat, imposes(&[]));
    let r = s.appeler("monde", json!({"ici": "A"}));
    assert_eq!(
        r["lieu_indique"],
        "Lames lui indique un lieu caché du quartier : planque Écran mort."
    );
    let dernier = r["lieux"].as_array().unwrap().last().unwrap();
    assert_eq!(dernier["lieu"], "planque Écran mort");
    assert_eq!(dernier["cache"], true);
    assert!(s.appeler("monde", json!({})).get("lieu_indique").is_none());
}
