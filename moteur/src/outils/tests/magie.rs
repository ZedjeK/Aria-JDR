//! `test_magie.py` : les tests de l'outil du MJ (lancer_sort par la session), puis les scénarios à graine de la
//! magie et des implants relevés avec le vrai Python (`releve_magie.py`).

use serde_json::json;

use super::*;
use crate::compte_rendu::decrire;

/// Elara (Arcanes 50, 14 PM, 23 PV ; Pyromancie et Guérison), la dague en main et le cuir sur le dos, sans les
/// familles d'outils (`session_fantasy` de test_magie.py).
fn session_fantasy(des: &[u32]) -> Session {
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
        ..OptionsSession::default()
    };
    Session::nouvelle(univers, elara, Des::truques(des), options).unwrap()
}

#[test]
fn lancer_sort_n_existe_qu_avec_la_magie() {
    let s = session_fantasy(&[]);
    assert!(noms(&s).contains("lancer_sort"));
    let schemas = s.schemas();
    let schema = schemas
        .iter()
        .find(|o| o["function"]["name"] == "lancer_sort")
        .unwrap();
    let liste = schema["function"]["parameters"]["properties"]["sort"]["enum"]
        .as_array()
        .unwrap();
    assert!(liste.contains(&json!("Trait de feu")) && liste.contains(&json!("Brasier")));
    assert!(!liste.contains(&json!("Lance de glace"))); // pas son domaine
    // et sans la magie, pas d'outil
    assert!(!noms(&session(&[])).contains("lancer_sort"));
}

#[test]
fn un_sort_inconnu_est_refuse() {
    let mut s = session_fantasy(&[]);
    let r = s.appeler(
        "lancer_sort",
        json!({"lanceur": "joueur", "sort": "Lance de glace", "cible": "joueur"}),
    );
    assert!(r.get("erreur").is_some());
}

#[test]
fn l_outil_lance_un_sort_en_combat() {
    let mut s = session_fantasy(&[30, 3, 4]);
    s.appeler(
        "creer_pnj",
        json!({"identifiant": "brigand", "nom": "Brigand", "camp": "ennemis", "combat": 45, "pv": 20,
               "dexterite": 40}),
    );
    s.appeler("debut_combat", json!({"pnj": ["brigand"]}));
    let r = s.appeler(
        "lancer_sort",
        json!({"lanceur": "joueur", "sort": "Trait de feu", "cible": "brigand"}),
    );
    assert_eq!(r["test"]["reussi"], true);
    assert_eq!(r["pm_restants"], 11);
    assert_eq!(
        r["cibles"],
        json!([{"qui": "Brigand", "degats_bruts": 7, "armure": 0, "degats": 7, "pv": 13,
                "blessure_grave": false, "etat": "actif"}])
    );
    assert!(decrire("lancer_sort", &json!({}), &r, &s)[0].contains("✨ Elara lance Trait de feu"));
    let fiche = crate::outils::combat::fiche(&s, false);
    assert!(!fiche.contains("11/14 PM") && fiche.contains("11 PM"));
}

#[test]
fn une_improvisation_utilitaire_se_raconte() {
    let mut s = session_fantasy(&[30]);
    let r = s.appeler(
        "lancer_sort",
        json!({"lanceur": "joueur", "sort": "Allumer ou souffler une flamme"}),
    );
    assert_eq!(r["pm_depenses"], 1);
    assert!(r["consigne"].as_str().unwrap().contains("petit effet"));
}

#[test]
fn un_pnj_lanceur_de_sorts() {
    let mut s = session_fantasy(&[50, 2]); // 50 ≤ 80 − 10 : réussite
    s.personnage.borrow_mut().pv = 10;
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "agnes", "nom": "Sœur Agnès", "camp": "allies", "combat": 20, "pv": 10,
               "magie": 60, "pm": 10, "sorts": ["Apaiser"]}),
    );
    assert_eq!(r["pm"], 10);
    let r = s.appeler(
        "lancer_sort",
        json!({"lanceur": "agnes", "sort": "Apaiser", "cible": "joueur"}),
    );
    assert_eq!(r["cibles"], json!([{"qui": "Elara", "pv_gagnes": 2}]));
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "mage", "nom": "Mage", "camp": "ennemis", "combat": 30, "pv": 10,
               "sorts": ["Étincelle"]}),
    );
    assert!(r.get("erreur").is_some()); // sans pourcentage de Magie
}

#[test]
fn les_effets_s_oublient_avec_le_temps() {
    let mut s = session_fantasy(&[30]);
    s.appeler(
        "lancer_sort",
        json!({"lanceur": "joueur", "sort": "Bénédiction", "cible": "joueur"}),
    );
    assert_eq!(
        s.appeler("etat", Value::Null)["joueur"]["effets_magiques"],
        json!(["Bénédiction (+20 à ses jets)"])
    );
    s.appeler("avancer_temps", Value::Null);
    assert!(s.joueur().unwrap().effets.is_empty());
}

#[test]
fn le_repos_rend_des_pm() {
    let mut s = session_fantasy(&[]);
    s.personnage.borrow_mut().pm = 0;
    assert_eq!(s.appeler("repos", json!({"type": "moyen"}))["pm"], 7);
}

#[test]
fn la_magie_et_les_implants_rendent_ce_que_rend_la_0_3() {
    rejouer_scenarios(
        include_str!("../../../tests/donnees/outils/scenarios-magie.json"),
        &|_, _| {},
    );
}
