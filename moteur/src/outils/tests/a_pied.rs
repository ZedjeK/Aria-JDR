//! Les tests de `test_combat_partie.py` et de `test_combat_sur_carte.py` qui ne passent que par la session des
//! outils du MJ : ce que le MJ a sous la main pendant un combat à pied mené par le code, et la carte que
//! debut_combat dessine. Ceux qui passent par la partie de combat (`combat_partie`), la table ou le menu du joueur
//! (`combat_joueur`) restent à porter avec ces modules.

use serde_json::json;

use super::*;
use crate::combat::{Decor, Pion};
use crate::grille::voisins;

fn creer_ganger(s: &mut Session, identifiant: &str, profil: Value) {
    let mut arguments = json!({"identifiant": identifiant, "nom": "Ganger", "camp": "ennemis", "combat": 45,
                               "pv": 10, "arme": "Couteau", "dexterite": 55});
    for (cle, v) in profil.as_object().unwrap() {
        arguments[cle] = v.clone();
    }
    let r = s.appeler("creer_pnj", arguments);
    assert!(r.get("erreur").is_none(), "{r}");
}

/// Le pion d'un combattant du combat en cours.
fn pion(s: &Session, identifiant: &str) -> Pion {
    let i = s.indice(identifiant).unwrap();
    s.combat.as_ref().unwrap().pion(i).unwrap()
}

/// `combat_a_pied` de test_combat_partie.py : Kaito contre un ganger, dans une session où le code mène les combats
/// à pied ; sur une carte nue, le ganger au contact de Kaito.
fn combat_a_pied() -> Session {
    let mut s = session(&[]);
    s.combat_par_le_code = true;
    creer_ganger(&mut s, "ganger", json!({}));
    s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    let (joueur, ganger) = (pion(&s, JOUEUR), pion(&s, "ganger"));
    let carte = s.combat.as_mut().unwrap().carte.as_mut().unwrap();
    carte.terrain.clear();
    let ici = carte.position(&joueur).unwrap();
    let voisin = voisins(ici).into_iter().find(|v| carte.dans(*v)).unwrap();
    carte.positions.insert(ganger, voisin);
    s
}

/// `session_a_pied` de test_combat_sur_carte.py : sans dés pour le jeu, ceux des cartes à la graine 7.
fn session_a_pied() -> Session {
    let mut s = session(&[]);
    s.combat_par_le_code = true;
    s.des_des_cartes = Des::avec_graine(7);
    creer_ganger(&mut s, "ganger", json!({}));
    s
}

// --- test_combat_partie.py : ce que le MJ a sous la main ----------------------------------------------------

#[test]
fn en_combat_a_pied_le_mj_n_a_ni_attaque_ni_tour_de_parole() {
    let s = combat_a_pied();
    let n = noms(&s);
    assert!(n.iter().all(|x| OUTILS_A_PIED.contains(&x.as_str())));
    for nom in ["fin_combat", "test_competence", "rejoindre_combat"] {
        assert!(n.contains(nom), "{nom}");
    }
    for nom in [
        "attaquer",
        "action_combat",
        "fin_de_tour",
        "stabiliser",
        "attaquer_zone",
        "lancer_sort",
        "lancer_drone",
        "debut_combat",
        "outils",
    ] {
        assert!(!n.contains(nom), "{nom}");
    }
}

#[test]
fn appeler_un_outil_retire_dit_que_le_code_mene_le_combat() {
    let mut s = combat_a_pied();
    let r = s.appeler("attaquer", json!({"attaquant": "joueur", "cible": "ganger"}));
    assert!(erreur(&r).contains("Le code mène ce combat") && erreur(&r).contains("fin_combat"));
    assert_eq!(
        s.joueur()
            .unwrap()
            .budget
            .utilise(crate::combat::TypeAction::Deplacement),
        0
    );
}

#[test]
fn sans_menu_a_poser_le_mj_garde_tous_ses_outils_comme_avant() {
    let mut s = session(&[]);
    creer_ganger(&mut s, "ganger", json!({}));
    s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    // la partie ne mène pas : c'est le banc, ou l'ancien jeu
    assert!(s.mode_combat == Some(ModeCombat::APied) && !s.a_pied());
    assert!(noms(&s).contains("attaquer") && noms(&s).contains("fin_de_tour"));
}

#[test]
fn un_combat_classique_laisse_au_mj_ses_outils_meme_dans_une_partie_menee_par_le_code() {
    let mut s = session(&[]);
    s.combat_par_le_code = true;
    creer_ganger(&mut s, "ganger", json!({"arme": "Grenade à fragmentation"}));
    s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    assert!(s.mode_combat == Some(ModeCombat::Classique) && !s.a_pied());
    assert!(noms(&s).contains("attaquer"));
}

#[test]
fn la_main_du_mj_peut_etre_reduite_ou_elargie_le_temps_d_une_action() {
    let mut s = combat_a_pied();
    s.main_du_mj = Some(BTreeSet::from(["fin_combat".to_string()]));
    assert_eq!(noms(&s), BTreeSet::from(["fin_combat".to_string()]));
    let mut main: BTreeSet<String> = OUTILS_A_PIED.iter().map(|x| x.to_string()).collect();
    main.insert("debut_poursuite".into());
    s.main_du_mj = Some(main);
    assert!(noms(&s).contains("debut_poursuite"));
}

#[test]
fn debut_combat_a_pied_dit_au_mj_de_raconter_l_ouverture_sans_fiche() {
    let mut s = session(&[]);
    s.combat_par_le_code = true;
    creer_ganger(&mut s, "ganger", json!({}));
    let r = s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    assert!(r["consigne"].as_str().unwrap().contains("Le code mène ce combat"));
    assert!(r.get("fiche").is_none() && r.get("au_tour_de").is_none());
}

// --- test_combat_sur_carte.py : l'ouverture du combat par le MJ ----------------------------------------------

#[test]
fn un_combat_a_pied_mene_par_le_code_se_joue_sur_une_carte() {
    let mut s = session_a_pied();
    let r = s.appeler(
        "debut_combat",
        json!({"pnj": ["ganger"], "lieu": "entrepôt", "decor": "fortifié"}),
    );
    assert!(
        r.get("erreur").is_none() && r["lieu"] == "entrepôt (fortifié)",
        "{r}"
    );
    let (joueur, ganger) = (pion(&s, JOUEUR), pion(&s, "ganger"));
    let combat = s.combat.as_ref().unwrap();
    let carte = combat.carte.as_ref().unwrap();
    assert!(carte.lieu == "entrepôt" && combat.decor == Decor::Fortifie);
    assert_eq!(carte.ecart(&joueur, &ganger).unwrap(), 12);
}

#[test]
fn par_defaut_une_ruelle_encombree() {
    let mut s = session_a_pied();
    s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    let combat = s.combat.as_ref().unwrap();
    assert!(combat.carte.as_ref().unwrap().lieu == "ruelle" && combat.decor == Decor::Encombre);
}

#[test]
fn en_embuscade_les_camps_commencent_a_six_cases() {
    let mut s = session_a_pied();
    s.appeler("debut_combat", json!({"pnj": ["ganger"], "surpris": "joueur"}));
    let (joueur, ganger) = (pion(&s, JOUEUR), pion(&s, "ganger"));
    let carte = s.combat.as_ref().unwrap().carte.as_ref().unwrap();
    assert_eq!(carte.ecart(&joueur, &ganger).unwrap(), 6);
}

#[test]
fn dessiner_la_carte_ne_consomme_pas_les_des_du_jeu() {
    let mut s = session_a_pied(); // des dés truqués sans aucune valeur : le moindre jet ferait échouer le test
    assert!(
        s.appeler("debut_combat", json!({"pnj": ["ganger"]}))
            .get("erreur")
            .is_none()
    );
}

#[test]
fn sans_menu_ni_mode_a_pied_pas_de_carte() {
    let mut s = session(&[]);
    creer_ganger(&mut s, "ganger", json!({}));
    s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    assert!(s.combat.as_ref().unwrap().carte.is_none());
}

#[test]
fn un_lieu_ou_un_decor_inconnu_est_refuse() {
    for (arguments, mot) in [
        (json!({"lieu": "cathédrale"}), "cathédrale"),
        (json!({"decor": "baroque"}), "baroque"),
    ] {
        let mut s = session_a_pied();
        let mut tout = json!({"pnj": ["ganger"]});
        for (cle, v) in arguments.as_object().unwrap() {
            tout[cle] = v.clone();
        }
        let r = s.appeler("debut_combat", tout);
        assert!(erreur(&r).contains(mot) && s.combat.is_none(), "{r}");
    }
}

#[test]
fn un_renfort_entre_par_le_bord_de_son_cote() {
    let mut s = session_a_pied();
    s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    creer_ganger(&mut s, "renfort", json!({}));
    s.appeler("rejoindre_combat", json!({"pnj": ["renfort"]}));
    let renfort = pion(&s, "renfort");
    let carte = s.combat.as_ref().unwrap().carte.as_ref().unwrap();
    assert!(carte.positions.contains_key(&renfort));
    let (q, r) = carte.position(&renfort).unwrap();
    assert!(q + r.div_euclid(2) >= carte.largeur - 3);
}
