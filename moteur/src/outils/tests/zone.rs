//! `test_zone.py` : le test qui passe par la session des outils du MJ (la grenade prise à la ceinture).

use serde_json::json;

use super::*;
use crate::combat::TypeAction;
use crate::compte_rendu::decrire;

#[test]
fn l_outil_prend_la_grenade_a_la_ceinture() {
    // 1 : critique, 3d6 = 6, le ganger rate son esquive (90) puis tient sa Constitution (10).
    let mut s = session(&[1, 2, 2, 2, 90, 10]);
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "ganger", "nom": "Ganger", "camp": "ennemis", "combat": 45, "pv": 10,
               "arme": "Couteau", "dexterite": 55}),
    );
    assert!(r.get("erreur").is_none(), "{r}");
    assert!(!noms(&s).contains("attaquer_zone")); // pas de combat
    s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    // l'univers a des grenades : l'outil est là, même sans grenade en main
    assert!(noms(&s).contains("attaquer_zone"));
    let r = s.appeler(
        "attaquer_zone",
        json!({"attaquant": "joueur", "arme": "Grenade à fragmentation", "cibles": ["ganger"]}),
    );
    assert_eq!(r["issue"], "réussite");
    assert_eq!(
        (&r["cibles"][0]["degats"], &r["cibles"][0]["pv"]),
        (&json!(6), &json!(4))
    );
    // la prendre en main a coûté l'action mineure
    assert_eq!(s.joueur().unwrap().budget.restants(TypeAction::Mineure), 0);
    assert!(s.joueur().unwrap().arme.is_none()); // la grenade est partie
    let lignes = decrire("attaquer_zone", &json!({}), &r, &s);
    assert!(lignes[0].starts_with("💥 Kaito, Grenade à fragmentation") && lignes[0].contains("6 dégâts"));
}
