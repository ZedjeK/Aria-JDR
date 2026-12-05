//! `test_armement.py` : les tests qui passent par la session des outils du MJ (les armes montées, les drones, la
//! portée en poursuite).

use serde_json::json;

use super::vehicules::session_motarde;
use super::*;
use crate::vehicules::vehicule_depuis_json;

/// `session_armee` : la session motarde, et un pick-up armé et un drone de combat (au pistolet lourd) de plus.
fn session_armee(des: &[u32]) -> Session {
    let mut s = session_motarde(des);
    let pickup = json!({"nom": "Pick-up armé", "type": "terrestre", "gabarit": "moyen", "vitesse": "moyenne",
                        "maniabilite": 0, "structure": 30, "blindage": 3, "places": 3,
                        "armes_montees": [{"tourelle": "légère", "arme": "Fusil d'assaut"}]});
    let drone = json!({"nom": "Drone de combat", "type": "aérien", "gabarit": "drone", "vitesse": "rapide",
                       "maniabilite": 10, "structure": 10, "blindage": 1, "places": 0, "electronique": true,
                       "armes_montees": [{"tourelle": "légère", "arme": "Pistolet lourd"}]});
    for v in [pickup, drone] {
        s.univers.vehicules.push(vehicule_depuis_json(&v, None).unwrap());
    }
    assert_eq!(s.univers.verifier(false), Vec::<String>::new());
    s
}

#[test]
fn les_outils_de_l_armement() {
    // Le drone autonome tire (99 : raté) ; le flic, depuis la tourelle du pick-up, tire sur Kaito (99).
    let mut s = session_armee(&[99, 3, 99, 3]);
    s.appeler(
        "creer_pnj",
        json!({"identifiant": "flic", "nom": "Flic", "camp": "ennemis", "combat": 45, "pv": 10,
               "vehicule": "Pick-up armé"}),
    );
    let r = s.appeler("debut_combat", json!({"pnj": ["flic"]}));
    assert!(r.get("erreur").is_none(), "{r}");
    let noms: BTreeSet<String> = s
        .schemas()
        .iter()
        .map(|x| x["function"]["name"].as_str().unwrap().to_string())
        .collect();
    for nom in [
        "tirer_sur_vehicule",
        "eperonner",
        "tirer_arme_montee",
        "lancer_drone",
    ] {
        assert!(noms.contains(nom), "{nom}");
    }
    let r = s.appeler(
        "lancer_drone",
        json!({"identifiant": "drone", "modele": "Drone de combat", "camp": "allies", "operateur": "joueur"}),
    );
    assert_eq!(r["mode"], "télépiloté par Kaito");
    let r = s.appeler(
        "lancer_drone",
        json!({"identifiant": "drone2", "modele": "Drone de combat", "camp": "allies", "operateur": "joueur"}),
    );
    assert!(erreur(&r).contains("un seul"));
    let r = s.appeler("attaquer", json!({"attaquant": "drone", "cible": "flic"}));
    assert_eq!(r["attaque"]["valeur"], 40); // le Pilotage de Kaito
    s.appeler("fin_de_tour", Value::Null);
    let r = s.appeler(
        "tirer_arme_montee",
        json!({"attaquant": "flic", "vehicule_de": "flic", "arme": "Fusil d'assaut", "cible": "joueur"}),
    );
    assert_eq!(r["attaque"]["valeur"], 45);
    assert!(s.combattant("flic").unwrap().arme.is_none()); // l'arme montée ne reste pas en main
    let r = s.appeler(
        "tirer_arme_montee",
        json!({"attaquant": "flic", "vehicule_de": "joueur", "arme": "Fusil d'assaut", "cible": "joueur"}),
    );
    assert!(erreur(&r).contains("ne porte pas"));
}

#[test]
fn en_poursuite_la_distance_dit_ce_qui_porte() {
    let mut s = session_armee(&[]);
    s.appeler(
        "creer_pnj",
        json!({"identifiant": "flic", "nom": "Flic", "camp": "ennemis", "combat": 45, "pv": 10,
               "arme": "Couteau", "vehicule": "Berline"}),
    );
    s.appeler(
        "debut_poursuite",
        json!({"fuyard": "joueur", "poursuivants": ["flic"], "zone": "Autoroute", "distance": "loin"}),
    );
    s.appeler("debut_combat", json!({"pnj": ["flic"]}));
    let r = s.appeler(
        "attaquer",
        json!({"attaquant": "joueur", "cible": "flic", "tireur": "conducteur"}),
    );
    assert!(erreur(&r).contains("portée longue"), "{r}");
    assert!(
        erreur(&s.appeler("eperonner", json!({"attaquant": "joueur", "cible": "flic"})))
            .contains("au contact")
    );
}
