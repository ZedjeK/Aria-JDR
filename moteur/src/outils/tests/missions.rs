//! `test_missions.py` : les offres de mission par les outils du MJ (REGLES.md 14.8).

use serde_json::json;

use super::monde::{attaque, imposes, monde_de, petit, riche};
use super::*;

/// Une offre posée à la main : voler à B, pour Helix, contre les Rats.
fn une_offre(s: &mut Session, champs: Value) {
    let mut offre = json!({"id": "mission_1", "commanditaire": "Helix", "cible": "Rats", "lieu": "B",
                           "objectif": "voler", "danger": "simple", "prime": 0, "recompense": 500,
                           "retournement": null, "expire": 9, "source": "faction",
                           "texte": "Voler, pour Helix, à B, contre Rats."});
    for (cle, v) in champs.as_object().unwrap() {
        offre[cle] = v.clone();
    }
    let monde = s.monde.as_mut().unwrap();
    monde
        .autres
        .get_mut("offres")
        .unwrap()
        .as_array_mut()
        .unwrap()
        .push(offre);
}

#[test]
fn l_outil_monde_montre_les_offres_sans_leur_retournement() {
    let mut s = riche(0, Des::avec_graine(1));
    s.monde = Some(petit());
    assert!(!noms(&s).contains("accepter_mission")); // pas d'offre : pas d'outil
    une_offre(&mut s, json!({"retournement": "C'est un piège."}));
    let r = s.appeler("monde", Value::Null);
    assert_eq!(
        r["offres_de_mission"],
        json!([{"id": "mission_1", "texte": "Voler, pour Helix, à B, contre Rats.", "danger": "simple",
                "recompense": 500}])
    );
    assert!(!r.to_string().contains("piège") && noms(&s).contains("accepter_mission"));
}

#[test]
fn accepter_puis_reussir_une_mission() {
    let mut s = riche(0, Des::avec_graine(1));
    s.monde = Some(petit());
    une_offre(
        &mut s,
        json!({"retournement": "C'est un piège.", "prime": 1, "recompense": 1000, "controle": -2}),
    );
    let r = s.appeler("accepter_mission", json!({"offre": "mission_1"}));
    assert_eq!(r["recompense"], 1000);
    assert_eq!(r["retournement_pour_toi_seul"], "C'est un piège.");
    assert_eq!(r["avance"], 0);
    assert_eq!(monde_de(&s).autres["offres"], json!([]));
    assert!(s.memoire.fils["mission_1"].ouvert());
    assert_eq!(
        s.personnage.borrow().missions["mission_1"]["offre"]["controle"],
        -2
    );
    assert_eq!(
        crate::compte_rendu::decrire_monde("accepter_mission", &json!({}), &r),
        ["📜 Mission acceptée : Voler, pour Helix, à B, contre Rats. Récompense : 1000 crédits."]
    );
    assert!(!erreur(&s.appeler("accepter_mission", json!({"offre": "mission_1"}))).is_empty()); // plus à prendre
    let r = s.appeler(
        "clore_fil",
        json!({"identifiant": "mission_1", "issue": "Le coffre est vidé."}),
    );
    assert!(erreur(&r).contains("reussie"));
    let r = s.appeler(
        "clore_fil",
        json!({"identifiant": "mission_1", "issue": "Le coffre est vidé.", "reussie": true}),
    );
    assert_eq!(r["recompense_versee"], 1000);
    assert_eq!(s.personnage.borrow().argent, 1000);
    assert_eq!(
        r["monde"],
        json!([
            "Helix : neutre → ami",
            "Rats : neutre → hostile",
            "B : contrôle 1 pour Rats"
        ])
    );
    assert_eq!(
        crate::compte_rendu::decrire_monde("clore_fil", &json!({}), &r)[0],
        "🏳 Helix : neutre → ami"
    );
    assert_eq!(monde_de(&s).quartiers["B"].controle, 1);
    assert!(!s.personnage.borrow().missions.contains_key("mission_1"));
}

#[test]
fn une_mission_ratee_ne_paie_pas() {
    let mut s = riche(0, Des::avec_graine(1));
    s.monde = Some(petit());
    une_offre(&mut s, json!({}));
    s.appeler("accepter_mission", json!({"offre": "mission_1"}));
    let r = s.appeler(
        "clore_fil",
        json!({"identifiant": "mission_1", "issue": "Kaito s'est fait prendre.", "reussie": false}),
    );
    assert_eq!(r["recompense_versee"], 0);
    assert_eq!(r["monde"], json!(["Helix : neutre → hostile"]));
    assert_eq!(s.personnage.borrow().argent, 0);
}

#[test]
fn une_offre_de_melee_rappelle_l_outil_melee() {
    let mut s = riche(0, imposes(&[]));
    s.monde = Some(attaque(petit(), "B", 1));
    s.appeler("monde", json!({"ici": "B"}));
    let offres = monde_de(&s).autres["offres"].as_array().unwrap().clone();
    let offre = offres.iter().find(|o| o["camp"] == "défense").unwrap();
    let id = offre["id"].as_str().unwrap();
    let r = s.appeler("accepter_mission", json!({"offre": id}));
    let rappel = r["rappel"].as_str().unwrap();
    assert!(rappel.contains("melee") && rappel.contains("défense"));
    assert_eq!(s.personnage.borrow().missions[id]["offre"]["camp"], "défense");
}

#[test]
fn les_offres_arrivent_quand_le_temps_passe() {
    let mut s = riche(0, Des::avec_graine(2));
    s.monde = Some(crate::monde::creer(&mut Des::avec_graine(2), "Cyberpunk", None).unwrap());
    for _ in 0..3 {
        s.appeler("avancer_temps", Value::Null);
    }
    let offres = monde_de(&s).autres["offres"].as_array().unwrap().clone();
    let neuves = offres.iter().filter(|o| o["source"] != "mêlée").count();
    assert!(s.moment.jour == 2 && (1..=3).contains(&neuves), "{neuves}");
    assert!(monde_de(&s).autres["prochaines_offres"].as_i64().unwrap() > 2);
}

#[test]
fn une_mission_du_mj_ne_change_pas_le_monde() {
    let mut s = riche(0, Des::avec_graine(1));
    s.monde = Some(petit());
    s.appeler(
        "ouvrir_mission",
        json!({"identifiant": "colis", "fil": "Livrer un colis.", "danger": "simple"}),
    );
    let r = s.appeler(
        "clore_fil",
        json!({"identifiant": "colis", "issue": "Livré.", "reussie": true}),
    );
    assert_eq!(r["recompense_versee"], 500);
    assert!(r.get("monde").is_none());
    let reputations: BTreeSet<_> = monde_de(&s).reputation.values().collect();
    assert_eq!(reputations, BTreeSet::from([&crate::monde::Reputation::Neutre]));
}
