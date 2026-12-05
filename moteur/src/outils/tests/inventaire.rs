//! `test_inventaire.py` : les tests qui passent par la session des outils du MJ (les autres sont dans
//! `inventaire.rs`). Yuki, la Solo des tests de l'économie, est créée en Python par le brouillon de création (pas
//! encore porté) : sa fiche est relevée avec le vrai Python (`releve_argent.py`, `personnages-argent.json`).

use serde_json::json;

use super::*;
use crate::combat::{ActionImpossible, BudgetRound, ReserveCombattant, TypeAction};
use crate::inventaire::{GARNISSEUR, Reserve, a_chargeur};
use crate::personnage::Personnage;
use crate::temps::{Moment, Periode};

const PERSONNAGES: &str = include_str!("../../../tests/donnees/outils/personnages-argent.json");

/// La fiche d'une variante de Yuki (`perso(u, …)` de test_inventaire.py, ou `personnage(u, parcours)` de
/// test_economie.py), avec l'arme et l'armure de son départ.
pub(super) fn yuki(variante: &str) -> (Personnage, Option<String>, Option<String>) {
    let tous: Value = serde_json::from_str(PERSONNAGES).unwrap();
    let v = &tous[variante];
    let p = Personnage::depuis_json(&v["personnage"]).unwrap();
    let texte = |cle: &str| v[cle].as_str().map(str::to_string);
    (p, texte("arme"), texte("armure"))
}

/// `session(u, des, …)` de test_inventaire.py : Yuki l'après-midi du jour 1, avec l'arme et l'armure de son départ.
pub(super) fn session_yuki(variante: &str, des: Des) -> Session {
    let (p, arme, armure) = yuki(variante);
    let options = OptionsSession {
        moment: Moment::new(1, Periode::ApresMidi),
        arme,
        armure,
        ..Default::default()
    };
    Session::nouvelle(cyberpunk(), p, des, options).unwrap()
}

/// `riche(u, argent, des)` de test_commerce.py.
pub(super) fn riche(argent: i64, des: Des) -> Session {
    let s = session_yuki("solo", des);
    s.personnage.borrow_mut().argent = argent;
    s
}

/// `combat(s, combat_pnj)` de test_inventaire.py : un ganger au pistolet léger, et le joueur joue d'abord.
pub(super) fn combat_yuki(s: &mut Session, combat_pnj: i64) {
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "ganger", "nom": "Ganger", "camp": "ennemis", "combat": combat_pnj, "pv": 10,
               "arme": "Pistolet léger"}),
    );
    assert!(r.get("erreur").is_none(), "{r}");
    let r = s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    assert!(r.get("erreur").is_none(), "{r}");
    let j = s.indice(JOUEUR).unwrap();
    s.combat_en_cours_mut().unwrap().ordre.sort_by_key(|&i| i != j); // le joueur d'abord
}

fn joueur_en_combat(s: &mut Session) -> usize {
    s.indice(JOUEUR).unwrap()
}

fn munitions(s: &mut Session, n: i64) {
    let j = s.joueur_mut().unwrap();
    let arme = j.arme.as_ref().unwrap().nom.clone();
    j.munitions.insert(arme, n);
}

fn budget_neuf(s: &mut Session) {
    s.joueur_mut().unwrap().budget = BudgetRound::nouveau();
}

fn cartouches(s: &Session) -> Vec<i64> {
    s.avec_inventaire(|i| Ok(i.chargeurs().iter().map(|c| c.cartouches).collect()))
        .unwrap()
}

fn vrac(s: &Session) -> i64 {
    s.avec_inventaire(|i| Ok(i.vrac().values().sum())).unwrap()
}

fn restants(s: &Session, t: TypeAction) -> i32 {
    s.joueur().unwrap().budget.restants(t)
}

// --- L'équipement de départ ------------------------------------------------------------------------------

#[test]
fn l_equipement_de_depart_entre_dans_l_inventaire() {
    let s = session_yuki("solo", Des::avec_graine(1));
    s.avec_inventaire(|i| {
        assert_eq!(i.noms(Some(Famille::Arme)), ["Pistolet lourd"]);
        assert!(i.est_pret("Pistolet lourd")?);
        let chargeurs: Vec<(i64, i64, bool)> = i
            .chargeurs()
            .iter()
            .map(|c| (c.cartouches, c.capacite, c.rapide))
            .collect();
        assert_eq!(chargeurs, [(8, 8, false)]); // le second : le premier est dans l'arme
        assert_eq!(i.vrac().values().sum::<i64>(), 20);
        assert!(i.trouver("Gilet balistique", None)?.portee() && i.noms(Some(Famille::Objet)).len() == 2);
        assert_eq!(i.capacite(), 10); // 4 + Force 60 ÷ 10
        assert!(i.utilises() == 4.0 && !i.surcharge());
        Ok(())
    })
    .unwrap();
    assert_eq!(s.joueur().unwrap().munitions_restantes(), Some(8));
    let p = s.personnage.borrow();
    assert_eq!(
        Personnage::depuis_json(&p.vers_json()).unwrap().inventaire,
        p.inventaire
    );
}

#[test]
fn un_personnage_sans_inventaire_joue_comme_avant() {
    let (mut p, _, _) = yuki("solo");
    p.inventaire = None;
    let options = OptionsSession {
        arme: Some("Fusil d'assaut".into()),
        ..Default::default()
    };
    let mut s = Session::nouvelle(cyberpunk(), p, Des::avec_graine(1), options).unwrap(); // toute l'armurerie se dégaine
    assert!(!s.a_un_inventaire() && s.joueur().unwrap().reserve.is_none());
    assert!(
        s.appeler("etat", Value::Null)["joueur"]
            .get("inventaire")
            .is_none()
    );
    combat_yuki(&mut s, 40);
    munitions(&mut s, 0);
    let k = joueur_en_combat(&mut s);
    s.combat_en_cours_mut().unwrap().recharger(k).unwrap();
    assert_eq!(s.joueur().unwrap().munitions_restantes(), Some(30)); // sans compter
}

// --- Les munitions comptées -----------------------------------------------------------------------------

#[test]
fn changer_de_chargeur_puis_garnir_a_la_main() {
    let mut s = session_yuki("solo_adistance40", Des::avec_graine(1));
    combat_yuki(&mut s, 40);
    let k = joueur_en_combat(&mut s);
    munitions(&mut s, 3);
    s.combat_en_cours_mut().unwrap().recharger(k).unwrap(); // une action mineure : le chargeur de rechange
    assert_eq!(s.joueur().unwrap().munitions_restantes(), Some(8));
    assert_eq!(restants(&s, TypeAction::Mineure), 0);
    assert_eq!(cartouches(&s), [3]); // celui qu'on a retiré est gardé, entamé
    munitions(&mut s, 0);
    budget_neuf(&mut s);
    s.combat_en_cours_mut().unwrap().recharger(k).unwrap(); // le chargeur entamé : 3 cartouches
    assert_eq!(s.joueur().unwrap().munitions_restantes(), Some(3));
    assert_eq!(cartouches(&s), [0]);
    budget_neuf(&mut s);
    munitions(&mut s, 0);
    let ActionImpossible(message) = s.combat_en_cours_mut().unwrap().recharger(k).unwrap_err();
    assert!(
        message.contains("Plus de chargeur garni sous la main"),
        "{message}"
    );
    assert_eq!(restants(&s, TypeAction::Mineure), 1); // l'action n'est pas perdue
    // Garnir à la main : 3 cartouches par action simple à moins de 50, + 2 avec l'action mineure
    assert_eq!(s.combat_en_cours_mut().unwrap().garnir(k, true).unwrap(), 5);
    assert_eq!(cartouches(&s), [5]);
    assert_eq!(vrac(&s), 15);
    assert_eq!(
        (
            restants(&s, TypeAction::Simple),
            restants(&s, TypeAction::Mineure)
        ),
        (0, 0)
    );
}

#[test]
fn un_tireur_expert_et_un_garnisseur() {
    let mut s = session_yuki("solo_adistance80", Des::avec_graine(1));
    combat_yuki(&mut s, 40);
    let k = joueur_en_combat(&mut s);
    let vider = |s: &Session| {
        s.avec_inventaire(|i| {
            i.chargeurs_mut()[0].cartouches = 0;
            Ok(())
        })
        .unwrap()
    };
    vider(&s);
    assert_eq!(s.combat_en_cours_mut().unwrap().garnir(k, false).unwrap(), 7); // 75 et plus : 7 à la main
    s.avec_inventaire(|i| {
        Ok(i.ajouter(GARNISSEUR, Famille::Outil, None, Dict::new())
            .map(|_| ())?)
    })
    .unwrap();
    vider(&s);
    budget_neuf(&mut s);
    // 14 avec le garnisseur, mais le chargeur n'en tient que 8
    assert_eq!(s.combat_en_cours_mut().unwrap().garnir(k, false).unwrap(), 8);
}

#[test]
fn une_arme_sans_chargeur_se_garnit_directement() {
    let mut s = session_yuki("pompe60", Des::avec_graine(1));
    combat_yuki(&mut s, 40);
    let k = joueur_en_combat(&mut s);
    assert!(!a_chargeur(s.joueur().unwrap().arme.as_ref().unwrap()) && cartouches(&s).is_empty());
    munitions(&mut s, 0);
    s.combat_en_cours_mut().unwrap().recharger(k).unwrap(); // pas de chargeur : on garnit, 5 cartouches à 60
    assert_eq!(s.joueur().unwrap().munitions_restantes(), Some(5));
    assert_eq!(restants(&s, TypeAction::Simple), 0);
    budget_neuf(&mut s);
    assert_eq!(s.combat_en_cours_mut().unwrap().garnir(k, false).unwrap(), 1);
    assert_eq!(s.joueur().unwrap().munitions_restantes(), Some(6)); // l'arme est pleine
    s.avec_inventaire(|i| {
        i.vrac_mut().clear();
        Ok(())
    })
    .unwrap();
    munitions(&mut s, 0);
    budget_neuf(&mut s);
    let ActionImpossible(message) = s.combat_en_cours_mut().unwrap().recharger(k).unwrap_err();
    assert!(message.contains("Plus de cartouches en vrac"), "{message}");
}

#[test]
fn les_pnj_comptent_aussi_leurs_chargeurs() {
    let mut s = session_yuki("solo", Des::avec_graine(1));
    combat_yuki(&mut s, 40);
    let ganger = s.combattant_mut("ganger").unwrap();
    let arme = ganger.arme.clone().unwrap();
    let Some(ReserveCombattant::Pnj(reserve)) = &mut ganger.reserve else {
        panic!("le ganger compte ses chargeurs");
    };
    assert_eq!(reserve.chargeurs_restants, [12, 12]);
    for attendu in [2, 1] {
        assert_eq!(reserve.chargeurs_restants.len(), attendu);
        reserve.changer_chargeur(&arme, 0).unwrap();
    }
    assert!(reserve.changer_chargeur(&arme, 0).is_err());
}

// --- La session et les outils du MJ ---------------------------------------------------------------------

#[test]
fn seules_les_armes_possedees_se_degainent() {
    let mut s = session_yuki("solo", Des::avec_graine(1));
    let armes: Vec<String> = s
        .armes_du_joueur()
        .unwrap()
        .into_iter()
        .map(|a| a.nom)
        .filter(|n| !n.starts_with("Lames"))
        .collect();
    assert_eq!(armes.first().map(String::as_str), Some("Pistolet lourd"));
    combat_yuki(&mut s, 40);
    let r = s.appeler(
        "action_combat",
        json!({"qui": "joueur", "action": "degainer", "arme": "Fusil d'assaut"}),
    );
    assert!(r.get("erreur").is_some());
    s.avec_inventaire(|i| {
        Ok(i.ajouter("Katana", Famille::Arme, Some(false), Dict::new())
            .map(|_| ())?)
    })
    .unwrap();
    let r = s.appeler(
        "action_combat",
        json!({"qui": "joueur", "action": "degainer", "arme": "Katana"}),
    );
    assert!(r.get("erreur").is_none(), "{r}");
    assert_eq!(s.joueur().unwrap().arme.as_ref().unwrap().nom, "Katana");
    assert_eq!(restants(&s, TypeAction::Simple), 0); // il était au fond du sac : une action simple
    assert!(s.combat.is_some());
}

#[test]
fn l_outil_inventaire() {
    let mut s = session_yuki("solo", Des::avec_graine(1));
    assert!(noms(&s).contains("inventaire"));
    s.avec_inventaire(|i| {
        i.ajouter("Katana", Famille::Arme, Some(false), Dict::new())?;
        for objet in i.objets_mut() {
            if objet.famille == Famille::Objet {
                objet.pret = false; // de la place sous la main
            }
        }
        Ok(())
    })
    .unwrap();
    let r = s.appeler("inventaire", json!({"action": "preparer", "objet": "Katana"}));
    assert!(r["prets"].as_array().unwrap().contains(&json!("Katana")));
    assert!(
        s.appeler("inventaire", json!({"action": "preparer", "objet": "Katana"}))
            .get("erreur")
            .is_some()
    );
    let r = s.appeler("inventaire", json!({"action": "ranger", "objet": "Katana"}));
    assert!(r["ranges"].as_array().unwrap().contains(&json!("Katana")));
    let r = s.appeler("inventaire", json!({"action": "poser", "objet": "Katana"}));
    assert!(!s.avec_inventaire(|i| Ok(i.a("Katana", None))).unwrap());
    assert_eq!(r["portes"], json!(["Gilet balistique"]));
    assert!(
        !r["ranges"]
            .as_array()
            .unwrap()
            .contains(&json!("Gilet balistique"))
    );
    s.avec_inventaire(|i| {
        i.chargeurs_mut()[0].cartouches = 2;
        Ok(())
    })
    .unwrap();
    let r = s.appeler("inventaire", json!({"action": "regarnir"}));
    assert_eq!(r["cartouches_garnies"], json!({"Pistolet lourd": 6}));
    assert_eq!(vrac(&s), 14);
    combat_yuki(&mut s, 40);
    assert!(
        s.appeler("inventaire", json!({"action": "regarnir"}))
            .get("erreur")
            .is_some()
    ); // en combat, à la main
    let r = s.appeler("action_combat", json!({"qui": "joueur", "action": "recharger"}));
    assert_eq!(r["munitions"], 8);
    assert!(
        r["chargeurs"].as_array().is_some_and(|c| !c.is_empty()) && r.get("cartouches_en_vrac").is_some()
    );
    let etat = s.appeler("etat", Value::Null);
    assert!(
        etat["joueur"]["inventaire"]["emplacements"]
            .as_str()
            .unwrap()
            .ends_with("/ 10")
    );
}

#[test]
fn le_contenu_de_l_arme_survit_a_la_sauvegarde() {
    let mut s = session_yuki("solo", Des::avec_graine(1));
    munitions(&mut s, 2);
    s.noter_les_charges().unwrap();
    let relu = Personnage::depuis_json(&s.personnage.borrow().vers_json()).unwrap();
    let options = OptionsSession {
        arme: Some("Pistolet lourd".into()),
        armure: Some("Gilet balistique".into()),
        ..Default::default()
    };
    let reprise = Session::nouvelle(cyberpunk(), relu, Des::avec_graine(1), options).unwrap();
    assert_eq!(reprise.joueur().unwrap().munitions_restantes(), Some(2));
    assert_eq!(cartouches(&reprise).len(), 1);
}

#[test]
fn une_grenade_lancee_quitte_l_inventaire() {
    let mut s = session_yuki("solo", Des::avec_graine(3));
    s.avec_inventaire(|i| {
        Ok(
            i.ajouter("Grenade à fragmentation", Famille::Arme, None, Dict::new())
                .map(|_| ())?,
        )
    })
    .unwrap();
    combat_yuki(&mut s, 40);
    let r = s.appeler(
        "attaquer_zone",
        json!({"attaquant": "joueur", "cibles": ["ganger"], "arme": "Grenade à fragmentation"}),
    );
    assert!(r.get("erreur").is_none(), "{r}");
    assert!(
        !s.avec_inventaire(|i| Ok(i.a("Grenade à fragmentation", None)))
            .unwrap()
    );
}
