//! `test_meteo.py` : le temps qu'il fait (REGLES.md 15.3), appliqué dehors par les outils du MJ.

use serde_json::json;

use super::monde::{imposes, monde_de, petit, session_monde};
use super::*;
use crate::meteo;
use crate::temps::{Moment, Periode};

/// Un monde avec sa météo (automne, pluie), puis le temps voulu ; et Kaito, avec ces dés.
fn avec_meteo(temps: &str, des: &[u32]) -> Session {
    let mut etat = petit();
    meteo::installer(
        &mut etat,
        &mut Des::truques(&[3, 3]),
        "Cyberpunk",
        "Osaka sous la pluie acide",
        1,
    );
    let mut m = meteo::lire(&etat).unwrap();
    m.temps = Some(temps.to_string());
    meteo::ecrire(&mut etat, &m);
    session_monde(des, etat)
}

fn ganger(s: &mut Session) {
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "ganger", "nom": "Ganger", "camp": "ennemis", "combat": 45, "pv": 10,
               "arme": "Couteau", "dexterite": 55}),
    );
    assert!(r.get("erreur").is_none(), "{r}");
}

fn proprietes_de(s: &Session, outil: &str) -> Value {
    let schemas = s.schemas();
    schemas.iter().find(|o| o["function"]["name"] == outil).unwrap()["function"]["parameters"].clone()
}

fn nom_affiche(s: &Session, socle: &str) -> String {
    s.noms_competences
        .iter()
        .find(|(_, c)| *c == socle)
        .unwrap()
        .0
        .clone()
}

#[test]
fn un_test_dehors_prend_le_temps_qu_il_fait() {
    let mut s = avec_meteo("pluie acide", &[50, 50]);
    let schema = proprietes_de(&s, "test_competence");
    assert_eq!(schema["properties"]["dehors"]["type"], "boolean");
    assert!(!schema["required"].as_array().unwrap().contains(&json!("dehors")));
    let base = s.joueur().unwrap().valeur("Perception").unwrap();
    let dehors = s.appeler(
        "test_competence",
        json!({"competence": "Vigilance", "difficulte": "normale", "dehors": true}),
    );
    assert_eq!(dehors["valeur"], base - 20);
    assert_eq!(dehors["meteo"], "pluie acide : -20");
    let abri = s.appeler(
        "test_competence",
        json!({"competence": "Vigilance", "difficulte": "normale"}),
    );
    assert_eq!(abri["valeur"], base);
    assert!(abri.get("meteo").is_none());
}

#[test]
fn une_campagne_sans_meteo_n_a_pas_le_champ() {
    let mut s = session(&[]);
    assert!(
        proprietes_de(&s, "test_competence")["properties"]
            .get("dehors")
            .is_none()
    );
    let r = s.appeler(
        "test_competence",
        json!({"competence": "Vigilance", "difficulte": "normale", "dehors": true}),
    );
    assert!(erreur(&r).contains("Paramètre inconnu"));
}

#[test]
fn un_combat_dehors_gene_les_tirs() {
    let mut s = avec_meteo("pluie acide", &[99, 3, 50, 50]);
    ganger(&mut s);
    let debut = s.appeler("debut_combat", json!({"pnj": ["ganger"], "dehors": true}));
    assert!(debut["meteo"].as_str().unwrap().contains("pluie acide"));
    let c = s.combat.as_ref().unwrap();
    assert_eq!((c.malus_tir, c.malus_tir_long), (-10, 0));
    let base = s.joueur().unwrap().valeur("Armes à distance").unwrap();
    let j = s.indice(JOUEUR).unwrap();
    let c = s.combat.as_mut().unwrap();
    c.actif = c.ordre.iter().position(|&i| i == j);
    let tir = s.appeler("attaquer", json!({"attaquant": "joueur", "cible": "ganger"}));
    assert_eq!(tir["attaque"]["valeur"], base - 10);
}

#[test]
fn un_combat_a_l_abri_ne_change_rien() {
    let mut s = avec_meteo("pluie acide", &[99]);
    ganger(&mut s);
    let debut = s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    assert!(debut.get("meteo").is_none());
    let c = s.combat.as_ref().unwrap();
    assert_eq!((c.malus_tir, c.malus_tir_long), (0, 0));
}

#[test]
fn le_brouillard_ne_gene_que_la_longue_portee() {
    let mut s = avec_meteo("brouillard", &[99]);
    ganger(&mut s);
    s.appeler("debut_combat", json!({"pnj": ["ganger"], "dehors": true}));
    let c = s.combat.as_ref().unwrap();
    assert_eq!((c.malus_tir, c.malus_tir_long), (0, -20));
}

#[test]
fn l_outil_monde_donne_le_temps_et_le_jour_qui_change_le_retire() {
    let mut s = avec_meteo("pluie", &[]);
    s.remplacer_des(imposes(&[]));
    assert_eq!(s.appeler("monde", json!({}))["meteo"]["temps"], "pluie");
    s.moment = Moment::new(2, Periode::Matin);
    s.remplacer_des(imposes(&[1; 15]));
    let r = s.appeler("monde", json!({}));
    // 1 au d6 : la pluie continue
    assert_eq!(r["meteo"]["temps"], "pluie");
    assert_eq!(meteo::lire(monde_de(&s)).unwrap().jour, 2);
}

#[test]
fn suivre_une_piste_dehors() {
    for (temps, piste) in [("pluie", -20), ("neige", 10), ("clair", 0)] {
        let mut s = avec_meteo(temps, &[50, 50, 50]);
        let survie = nom_affiche(&s, "Survie");
        let base = s.joueur().unwrap().valeur("Survie").unwrap();
        let r = s.appeler(
            "test_competence",
            json!({"competence": survie, "difficulte": "normale", "dehors": true, "piste": true}),
        );
        assert_eq!(r["valeur"], base + piste, "{temps}");
        let r = s.appeler(
            "test_competence",
            json!({"competence": survie, "difficulte": "normale", "dehors": true}),
        );
        assert_eq!(r["valeur"], base);
        let r = s.appeler(
            "test_competence",
            json!({"competence": survie, "difficulte": "normale", "piste": true}),
        );
        assert_eq!(r["valeur"], base);
    }
}

#[test]
fn la_pluie_acide_ronge_qui_passe_la_periode_dehors_sans_armure() {
    // Le Python truque les dés à 50 : au matin du jour 2, le d6 du temps qui change lève ValueError, et le troisième
    // appel rend une erreur (sans « meteo », ce que le test vérifie). Ici, des dés qui tiennent sur un d6.
    let mut s = avec_meteo("pluie acide", &[]);
    s.remplacer_des(imposes(&[]));
    let veste = s.joueur_mut().unwrap().armure.take();
    let pv = s.personnage.borrow().pv;
    let r = s.appeler("avancer_temps", json!({"dehors": true}));
    assert_eq!(r["meteo"]["degats"], 1);
    assert_eq!(r["meteo"]["pv"], pv - 1);
    assert_eq!(s.personnage.borrow().pv, pv - 1);
    assert!(r["meteo"]["cause"].as_str().unwrap().contains("pluie acide"));
    assert!(s.appeler("avancer_temps", json!({})).get("meteo").is_none()); // à l'abri
    assert_eq!(s.personnage.borrow().pv, pv - 1);
    s.joueur_mut().unwrap().armure = veste; // n'importe quelle armure portée le protège
    assert!(
        s.appeler("avancer_temps", json!({"dehors": true}))
            .get("meteo")
            .is_none()
    );
    assert_eq!(s.personnage.borrow().pv, pv - 1);
}

#[test]
fn seule_la_pluie_acide_ronge() {
    let mut s = avec_meteo("pluie", &[50]);
    s.joueur_mut().unwrap().armure = None;
    let pv = s.personnage.borrow().pv;
    assert!(
        s.appeler("avancer_temps", json!({"dehors": true}))
            .get("meteo")
            .is_none()
    );
    assert_eq!(s.personnage.borrow().pv, pv);
}

#[test]
fn la_canicule_rend_le_repos_dehors_inutile() {
    let mut s = avec_meteo("canicule", &[50, 50]);
    let pv_max = s.personnage.borrow().pv_max();
    s.personnage.borrow_mut().pv = pv_max - 5;
    let r = s.appeler("repos", json!({"type": "court", "dehors": true}));
    assert_eq!(r["pv_gagnes"], 0);
    assert!(r["meteo"].as_str().unwrap().contains("ne rend rien"));
    assert!(erreur(&s.appeler("repos", json!({"type": "court"}))).contains("déjà reposé")); // le temps est passé
    s.appeler("avancer_temps", json!({}));
    let abri = s.appeler("repos", json!({"type": "court"}));
    assert!(abri["pv_gagnes"].as_i64().unwrap() > 0 && abri.get("meteo").is_none());
}

#[test]
fn les_nouveaux_champs_n_existent_qu_avec_la_meteo() {
    let s = session(&[]);
    assert!(
        proprietes_de(&s, "test_competence")["properties"]
            .get("piste")
            .is_none()
    );
    assert!(
        proprietes_de(&s, "avancer_temps")["properties"]
            .get("dehors")
            .is_none()
    );
    assert!(proprietes_de(&s, "repos")["properties"].get("dehors").is_none());
    let s = avec_meteo("clair", &[]);
    let test = proprietes_de(&s, "test_competence");
    assert!(test["properties"].get("dehors").is_some() && test["properties"].get("piste").is_some());
    assert!(
        proprietes_de(&s, "avancer_temps")["properties"]
            .get("dehors")
            .is_some()
    );
}
