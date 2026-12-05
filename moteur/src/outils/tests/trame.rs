//! `test_trame_campagne.py` : la trame (REGLES.md 14.9 et 14.10) par les outils du MJ : l'indice, l'enquête, la
//! mission principale.

use serde_json::json;

use super::monde::{imposes, monde_de, petit, riche};
use super::*;
use crate::monde::Monde;
use crate::personnage::DEBUTANT;
use crate::trame::{self, NomDeType};

pub(super) const SECRET: [&str; 3] = [
    "Les comptes de la clinique sont faux.",
    "Helix paie le docteur Mori.",
    "Helix teste un implant sur les pauvres.",
];

/// Le petit monde, avec Helix pour antagoniste et une mission principale prête à s'ouvrir.
pub(super) fn avec_trame(type_: NomDeType, cran: &str) -> Monde {
    let mut e = petit();
    // Helix, le chef en personne, le premier but
    let mut t = trame::creer_dans(&mut e, &mut imposes(&[]), type_, cran, 1).unwrap();
    t.prochaine = 1;
    trame::poser_le_secret(&mut t, &SECRET.map(String::from));
    trame::ranger(&mut e, &t);
    e
}

fn trame_de(s: &Session) -> trame::Trame {
    trame::trame_de(monde_de(s)).unwrap()
}

#[test]
fn l_outil_indice_decrit_l_indice_du() {
    let mut s = riche(0, Des::avec_graine(1));
    s.monde = Some(petit());
    assert!(!noms(&s).contains("indice")); // pas de trame : pas d'outil
    s.monde = Some(avec_trame(NomDeType::Contrat, DEBUTANT));
    assert!(
        erreur(&s.appeler("indice", json!({"description": "Un reçu."}))).contains("Aucun indice n'est dû")
    );
    let mut t = trame_de(&s);
    trame::accorder_un_indice(&mut t);
    trame::ranger(s.monde.as_mut().unwrap(), &t);
    let r = s.appeler("indice", json!({"description": "Un reçu au nom de Mori."}));
    assert_eq!(r["indice"], "Un reçu au nom de Mori.");
    assert_eq!(r["indices_trouves"], 1);
    assert!(r.get("jet").is_none());
    assert_eq!(r["revelation"][0]["ce_qu_il_comprend"], SECRET[0]);
    assert_eq!(trame_de(&s).dus, 0);
    assert_eq!(
        crate::compte_rendu::decrire_monde("indice", &json!({}), &r),
        ["🧩 Indice : Un reçu au nom de Mori."]
    );
    let r = s.appeler(
        "indice",
        json!({"description": "x".repeat(250), "competence": "Piratage"}),
    );
    assert!(erreur(&r).contains("200 caractères"));
    assert!(!trame_de(&s).enquete); // refusé avant le test : l'enquête de la scène n'est pas perdue
}

#[test]
fn une_enquete_par_scene() {
    let mut s = riche(0, imposes(&[20, 99, 20]));
    s.monde = Some(avec_trame(NomDeType::Standard, DEBUTANT));
    s.personnage
        .borrow_mut()
        .competences
        .insert("Technologie".into(), 75); // son Piratage
    let r = s.appeler(
        "indice",
        json!({"description": "Un badge d'accès Helix.", "competence": "Piratage"}),
    );
    assert_eq!(r["reussi"], true);
    assert_eq!(r["indice"], "Un badge d'accès Helix.");
    assert!(trame_de(&s).enquete);
    let r2 = s.appeler(
        "indice",
        json!({"description": "Un autre.", "competence": "Piratage"}),
    );
    assert!(erreur(&r2).contains("Une seule enquête par scène"));
    s.appeler(
        "fin_scene",
        json!({"titre": "La clinique", "moments_forts": "Kaito fouille le bureau de Mori."}),
    );
    let r = s.appeler(
        "indice",
        json!({"description": "Raté.", "competence": "Piratage"}),
    );
    assert_eq!(r["indice"], Value::Null);
    assert_eq!(r["reussi"], false);
    assert_eq!(trame_de(&s).indices.len(), 1);
    let lignes = crate::compte_rendu::decrire_monde("indice", &json!({"competence": "Piratage"}), &r);
    assert!(lignes[0].starts_with("🎲 Enquête (Piratage)"));
}

#[test]
fn une_mission_principale_par_les_outils() {
    let mut s = riche(0, imposes(&[]));
    s.monde = Some(avec_trame(NomDeType::Standard, DEBUTANT));
    let r = s.appeler("monde", Value::Null);
    let offre = r["offres_de_mission"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o.get("mission_principale").is_some())
        .unwrap()
        .clone();
    let id = offre["id"].as_str().unwrap();
    let r = s.appeler("accepter_mission", json!({"offre": id}));
    assert_eq!(r["mission_principale"], "acte 1");
    assert_eq!(r["recompense"], 2000);
    let r = s.appeler(
        "clore_fil",
        json!({"identifiant": id, "issue": "Le dossier est sorti.", "reussie": true}),
    );
    assert_eq!(r["trame"]["xp_gagnee"], 2);
    assert!(r["trame"].get("indice_a_decrire").is_some());
    assert_eq!(s.personnage.borrow().argent, 2000);
    assert_eq!(
        crate::compte_rendu::decrire_monde("clore_fil", &json!({}), &r)
            .last()
            .unwrap(),
        "⭐ Mission principale : +2 XP"
    );
    assert!(noms(&s).contains("indice"));
}
