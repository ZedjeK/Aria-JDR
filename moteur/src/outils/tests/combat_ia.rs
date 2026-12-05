//! `test_combat_ia.py` : les tests qui passent par la session des outils du MJ (le mode du combat, choisi à son
//! ouverture). Les autres sont dans `combat_auto.rs`.

use serde_json::json;

use super::*;

fn ganger_arme(s: &mut Session, arme: &str) {
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "ganger", "nom": "Ganger", "camp": "ennemis", "combat": 45, "pv": 10, "arme": arme,
               "dexterite": 55}),
    );
    assert!(r.get("erreur").is_none(), "{r}");
}

#[test]
fn debut_combat_choisit_le_mode_et_fin_combat_l_efface() {
    let mut s = session(&[]);
    ganger_arme(&mut s, "Couteau");
    assert_eq!(s.mode_combat, None);
    s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    assert_eq!(s.mode_combat, Some(ModeCombat::APied));
    s.appeler("fin_combat", json!({"moments_forts": "Un coup d'essai."}));
    assert_eq!(s.mode_combat, None);
}

#[test]
fn debut_combat_laisse_au_mj_un_combat_avec_une_grenade() {
    let mut s = session(&[]);
    ganger_arme(&mut s, "Grenade à fragmentation");
    s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    assert_eq!(s.mode_combat, Some(ModeCombat::Classique));
}
