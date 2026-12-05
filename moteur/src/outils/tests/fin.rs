//! `test_fin.py` : la mission finale (REGLES.md 14.11) par les outils du MJ.

use serde_json::json;

use super::monde::{imposes, monde_de, riche};
use super::trame::{SECRET, avec_trame};
use super::*;
use crate::monde::Reputation;
use crate::personnage::{DEBUTANT, VETERAN};
use crate::trame::{self, NomDeType};

fn offre_principale(s: &mut Session) -> String {
    let r = s.appeler("monde", Value::Null);
    r["offres_de_mission"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o.get("mission_principale").is_some())
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn la_mission_finale_par_les_outils() {
    let mut s = riche(0, imposes(&[]));
    let mut m = avec_trame(NomDeType::Contrat, DEBUTANT);
    m.reputation.insert("Rats".into(), Reputation::Ami);
    s.monde = Some(m);
    let id = offre_principale(&mut s);
    let r = s.appeler("accepter_mission", json!({"offre": id}));
    assert_eq!(r["mission_principale"], "la mission finale de la campagne");
    let atouts: Vec<&Value> = r["atouts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| &a["atout"])
        .collect();
    assert_eq!(atouts, [&json!(trame::RENFORTS)]);
    assert_eq!(r["atouts"][0]["pnj"], "allie_finale");
    let allie = s.combattant("allie_finale").unwrap();
    assert_eq!(allie.camp, "allies");
    assert_eq!(allie.nom(), "Un allié de Rats");
    assert_eq!(
        r["hommes_de_l_antagoniste"],
        "menace moyenne : combat 55 (creer_pnj)"
    );
    assert_eq!(
        crate::compte_rendu::decrire_monde("accepter_mission", &json!({}), &r)[0],
        "🃏 Atout : des renforts."
    );
    assert_eq!(
        s.personnage.borrow().missions[&id]["offre"]["atouts"],
        json!([trame::RENFORTS])
    );
    let r = s.appeler(
        "clore_fil",
        json!({"identifiant": id, "issue": "Helix cède.", "reussie": true}),
    );
    let fin = &r["trame"]["fin_de_la_campagne"];
    assert_eq!(fin["fin"], "contrat réussi");
    assert_eq!(fin["secret_entier"], json!(SECRET));
    assert!(trame::finie(&trame::trame_de(monde_de(&s)).unwrap()));
    assert_eq!(
        crate::compte_rendu::decrire_monde("clore_fil", &json!({}), &r)
            .last()
            .unwrap(),
        "🏁 Fin de la campagne : contrat réussi."
    );
    assert!(!noms(&s).contains("indice")); // la trame est finie
}

#[test]
fn sans_atout_il_y_va_sans_rien() {
    let mut s = riche(0, imposes(&[]));
    s.monde = Some(avec_trame(NomDeType::Contrat, VETERAN));
    let id = offre_principale(&mut s);
    let r = s.appeler("accepter_mission", json!({"offre": id}));
    assert_eq!(r["atouts"], "aucun : il y va sans rien");
    assert!(
        r["hommes_de_l_antagoniste"]
            .as_str()
            .unwrap()
            .contains("menace élite : combat 80")
    );
    assert!(!s.a_le_pnj("allie_finale"));
    assert!(crate::compte_rendu::decrire_monde("accepter_mission", &json!({}), &r)[0].starts_with("📜"));
}
