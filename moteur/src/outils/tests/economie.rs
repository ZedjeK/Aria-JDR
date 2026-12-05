//! `test_economie.py` : le coût de la vie et le niveau de vie, vus par les outils du MJ (les tests du module seul
//! sont dans `economie.rs`).

use serde_json::json;

use super::inventaire::yuki;
use super::*;
use crate::economie::NiveauDeVie;
use crate::temps::{Moment, Periode};

/// `session(univers, parcours, periode)` de test_economie.py : Yuki sans arme ni armure en main, `Des(2)`.
fn session_eco(parcours: &str, periode: Periode) -> Session {
    let (p, _, _) = yuki(&format!("economie_{parcours}"));
    let options = OptionsSession {
        moment: Moment::new(1, periode),
        ..Default::default()
    };
    Session::nouvelle(cyberpunk(), p, Des::avec_graine(2), options).unwrap()
}

#[test]
fn avancer_le_temps_debite_et_previent_le_mj() {
    let mut s = session_eco("ganger", Periode::ApresMidi);
    s.moment = Moment::new(7, Periode::Nuit);
    let resultat = s.appeler("avancer_temps", Value::Null);
    assert_eq!(
        texte(&resultat["echeances"]),
        texte(&json!([{"jour": 8, "niveau_de_vie": "modeste", "cout": 350, "argent": 150}]))
    );
    s.moment = Moment::new(14, Periode::Nuit);
    let impayee = s.appeler("avancer_temps", Value::Null)["echeances"][0].clone();
    assert!(impayee["impayee"] == true && impayee["consequence"].as_str().unwrap().contains("à la rue"));
    let etat = s.appeler("etat", Value::Null)["joueur"].clone();
    assert_eq!(
        (
            &etat["argent"],
            &etat["monnaie"],
            &etat["niveau_de_vie"],
            &etat["prochaine_echeance"]
        ),
        (
            &json!(150),
            &json!("crédits"),
            &json!("à la rue"),
            &json!("jour 22")
        )
    );
    assert!(s.appeler("avancer_temps", Value::Null).get("echeances").is_none());
}

#[test]
fn a_la_rue_le_repos_long_ne_vaut_qu_un_repos_moyen() {
    let (mut loge, mut dehors) = (
        session_eco("solo", Periode::Nuit),
        session_eco("solo", Periode::Nuit),
    );
    dehors.personnage.borrow_mut().semaine_payee = false;
    for s in [&loge, &dehors] {
        s.personnage.borrow_mut().pv = 1;
    }
    let pv_max = loge.personnage.borrow().pv_max();
    assert_eq!(loge.appeler("repos", json!({"type": "long"}))["pv"], pv_max);
    assert_eq!(
        dehors.appeler("repos", json!({"type": "long"}))["pv"],
        1 + 1.max(pv_max.div_euclid(2))
    );
    let r = dehors.appeler("recuperer_sante_mentale", json!({"source": "thérapie"}));
    assert!(erreur(&r).contains("vit à la rue"));
}

#[test]
fn un_niveau_confortable_aide_la_therapie() {
    let mut reussites = Vec::new();
    for niveau in [NiveauDeVie::Modeste, NiveauDeVie::Confortable] {
        let mut s = session_eco("solo", Periode::Nuit);
        s.remplacer_des(Des::truques(&[55, 2])); // 55 au d100 : un échec à 50, une réussite à 60 ; puis le gain
        {
            let mut p = s.personnage.borrow_mut();
            p.competences.insert("Perspicacité".into(), 50);
            p.sm -= 10;
            p.niveau_de_vie = niveau.valeur().to_string();
        }
        let r = s.appeler("recuperer_sante_mentale", json!({"source": "thérapie"}));
        reussites.push(r["sm_gagnee"].as_i64().unwrap() > 0);
    }
    assert_eq!(reussites, [false, true]);
}
