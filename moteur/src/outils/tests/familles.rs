//! `test_familles.py` : les familles d'outils du MJ (`familles`) : le socle, ce que le moteur ouvre seul, ce que le
//! MJ ouvre. La session est celle du banc (`banc.nouvelle_session(1)`), reconstruite sans le banc.

use serde_json::json;

use super::*;
use crate::familles::{COMBAT, COMMERCE, FAMILLES, MAGIE, MISSIONS, POURSUITE, SOINS, famille_de};

const SOCLE: [&str; 20] = [
    "etat",
    "monde",
    "inventaire",
    "test_competence",
    "test_caracteristique",
    "forcer_jet",
    "attaquer",
    "creer_pnj",
    "noter_pnj",
    "debut_combat",
    "embuscade",
    "avancer_temps",
    "fin_scene",
    "ouvrir_fil",
    "clore_fil",
    "jalon",
    "point_de_destin",
    "fouiller",
    "prendre",
    "choc",
];

fn session_familles(allumees: bool) -> Session {
    let mut s = session_du_banc(Des::avec_graine(1));
    s.familles = allumees;
    s
}

fn ganger_familles(s: &mut Session) {
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "ganger", "nom": "Ganger", "camp": "ennemis", "combat": 40, "pv": 10}),
    );
    assert!(r.get("erreur").is_none(), "{r}");
}

fn fermees(s: &Session) -> Vec<String> {
    s.familles_fermees()
}

#[test]
fn chaque_outil_a_sa_place() {
    let ranges: Vec<&str> = FAMILLES.iter().flat_map(|f| f.outils.iter().copied()).collect();
    let uniques: BTreeSet<&str> = ranges.iter().copied().collect();
    assert_eq!(ranges.len(), 34);
    assert_eq!(uniques.len(), 34);
    let tous: BTreeSet<&str> = outils().iter().map(|o| o.nom).collect();
    assert!(uniques.is_subset(&tous));
    // le socle : 20 outils, plus celui qui ouvre les familles
    let reste: BTreeSet<&str> = tous.difference(&uniques).copied().collect();
    let mut socle: BTreeSet<&str> = SOCLE.into_iter().collect();
    socle.insert("outils");
    assert_eq!(reste, socle);
    assert_eq!(famille_de("acheter"), Some(COMMERCE));
    assert_eq!(famille_de("etat"), None);
}

#[test]
fn allumees_le_mj_n_a_que_le_socle() {
    let s = session_familles(true);
    let n = noms(&s);
    let mut socle: BTreeSet<String> = SOCLE.iter().map(|x| x.to_string()).collect();
    socle.insert("outils".into());
    assert!(n.is_subset(&socle));
    for nom in ["etat", "test_competence", "creer_pnj", "fin_scene", "outils"] {
        assert!(n.contains(nom), "{nom}");
    }
    let schemas = s.schemas();
    let schema = &schemas
        .iter()
        .find(|o| o["function"]["name"] == "outils")
        .unwrap()["function"]["parameters"];
    assert_eq!(schema["properties"]["famille"]["enum"], json!(fermees(&s)));
    assert!(fermees(&s).contains(&COMMERCE.to_string()) && fermees(&s).contains(&SOINS.to_string()));
    assert!(!fermees(&s).contains(&MAGIE.to_string())); // Kaito n'a pas la magie : rien à ouvrir
    assert!(s.familles_ouvertes().is_empty());
}

#[test]
fn le_mj_ouvre_une_famille() {
    let mut s = session_familles(true);
    let r = s.appeler("outils", json!({"famille": COMMERCE}));
    assert_eq!(r["famille_ouverte"], COMMERCE);
    assert!(
        r["outils"].as_array().unwrap().contains(&json!("acheter")) && r.get("famille_refermee").is_none()
    );
    let n = noms(&s);
    for nom in ["acheter", "vendre", "payer", "voir_boutique"] {
        assert!(n.contains(nom), "{nom}");
    }
    assert!(!n.contains("soigner"));
    assert!(!fermees(&s).contains(&COMMERCE.to_string()));
    assert_eq!(s.familles_ouvertes(), [COMMERCE]);
    // Une famille déjà ouverte n'est plus proposée
    assert!(
        s.appeler("outils", json!({"famille": COMMERCE}))
            .get("erreur")
            .is_some()
    );
}

#[test]
fn deux_familles_au_plus_la_troisieme_referme_la_plus_ancienne() {
    let mut s = session_familles(true);
    s.appeler("outils", json!({"famille": COMMERCE}));
    s.appeler("outils", json!({"famille": SOINS}));
    let r = s.appeler("outils", json!({"famille": POURSUITE}));
    assert_eq!(r["famille_refermee"], COMMERCE);
    assert_eq!(s.ouvertes, [SOINS, POURSUITE]);
    assert!(!noms(&s).contains("acheter") && noms(&s).contains("soigner"));
}

#[test]
fn le_moteur_ouvre_seul_ce_que_l_etat_impose() {
    let mut s = session_familles(true);
    assert!(s.familles_imposees().is_empty());
    ganger_familles(&mut s);
    s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    assert!(s.familles_imposees().contains(COMBAT));
    for nom in ["action_combat", "fin_de_tour", "fin_combat"] {
        assert!(noms(&s).contains(nom), "{nom}");
    }
    assert!(s.ouvertes.is_empty() && s.familles_ouvertes() == [COMBAT]);
    // En plein combat, le commerce ne sert pas : le MJ ne peut pas l'ouvrir, et l'appeler reste refusé
    assert!(!fermees(&s).contains(&COMMERCE.to_string()));
    for (outil, arguments) in [
        ("acheter", json!({"objet": "Katana"})),
        (
            "poser_implant",
            json!({"implant": "Neuroport", "charcudoc": "ganger"}),
        ),
    ] {
        let r = s.appeler(outil, arguments);
        assert!(
            r.get("erreur").is_some() && r.get("famille_ouverte").is_none(),
            "{outil} : {r}"
        );
        assert!(s.ouvertes.is_empty() && !noms(&s).contains(outil));
    }
    s.abandonner_combat();
    assert!(!s.familles_imposees().contains(COMBAT) && !noms(&s).contains("fin_de_tour"));
}

#[test]
fn blesse_en_mission_ou_fou_les_familles_s_ouvrent_seules() {
    let mut s = session_familles(true);
    s.personnage.borrow_mut().pv -= 3;
    assert_eq!(s.familles_imposees(), BTreeSet::from([SOINS]));
    assert!(noms(&s).contains("soigner"));
    let pv_max = s.personnage.borrow().pv_max();
    s.personnage.borrow_mut().pv = pv_max;
    assert!(s.familles_imposees().is_empty());
    s.personnage.borrow_mut().folie = true;
    assert!(s.familles_imposees().contains(SOINS));
    s.personnage.borrow_mut().folie = false;
    s.personnage.borrow_mut().missions.insert(
        "extraction".into(),
        json!({"recompense": 500, "avance": 0, "danger": "simple"}),
    );
    assert_eq!(s.familles_imposees(), BTreeSet::from([MISSIONS]));
    assert!(noms(&s).contains("ouvrir_mission"));
    // Une famille imposée ne compte pas dans les deux du MJ, et l'ouvrir ne change rien
    assert_eq!(s.ouvrir_famille(MISSIONS), None);
    assert!(s.ouvertes.is_empty());
}

#[test]
fn un_allie_blesse_ouvre_les_soins_pas_un_ennemi() {
    let mut s = session_familles(true);
    ganger_familles(&mut s);
    let g = s.combattant_mut("ganger").unwrap();
    let pv = g.fiche.pv();
    g.fiche.set_pv(pv - 2);
    assert!(!s.familles_imposees().contains(SOINS));
    s.appeler(
        "creer_pnj",
        json!({"identifiant": "hana", "nom": "Hana", "camp": "allies", "combat": 30, "pv": 8}),
    );
    let h = s.combattant_mut("hana").unwrap();
    let pv = h.fiche.pv();
    h.fiche.set_pv(pv - 2);
    assert!(s.familles_imposees().contains(SOINS));
}

#[test]
fn la_fin_de_scene_referme_ce_que_le_mj_a_ouvert() {
    let mut s = session_familles(true);
    s.appeler("outils", json!({"famille": COMMERCE}));
    let r = s.appeler(
        "fin_scene",
        json!({"titre": "Au marché", "moments_forts": "Kaito a regardé les étals."}),
    );
    assert!(r.get("erreur").is_none() && s.ouvertes.is_empty() && !noms(&s).contains("acheter"));
}

#[test]
fn eteintes_rien_ne_change() {
    let mut s = session_familles(false);
    let disponibles: BTreeSet<String> = outils()
        .iter()
        .filter(|o| (o.disponible)(&s))
        .map(|o| o.nom.to_string())
        .collect();
    assert!(noms(&s) == disponibles && !noms(&s).contains("outils"));
    assert!(fermees(&s).is_empty() && noms(&s).contains("voir_boutique"));
    let r = s.appeler("voir_boutique", json!({"vendeur": "armurier"}));
    assert!(r.get("erreur").is_none() && r.get("famille_ouverte").is_none() && s.ouvertes.is_empty());
}

#[test]
fn le_moteur_est_indulgent_un_outil_d_une_famille_fermee_l_ouvre() {
    let mut s = session_familles(true);
    let r = s.appeler("voir_boutique", json!({"vendeur": "armurier"})); // le MJ s'en souvient et l'appelle
    assert!(r.get("stock").is_some() && r["famille_ouverte"] == COMMERCE && s.ouvertes == [COMMERCE]);
    // Des arguments faux : l'erreur habituelle, et la famille reste ouverte pour qu'il recommence
    let r = s.appeler("soigner", json!({"n_importe_quoi": 1}));
    assert!(r.get("erreur").is_some() && r["famille_ouverte"] == SOINS && noms(&s).contains("soigner"));
    // Un outil qui n'existe pas reste inconnu, et la liste ne montre que ce qu'il a sous la main
    let r = s.appeler("teleporter", json!({}));
    assert!(erreur(&r).contains("Outil inconnu") && r.get("famille_ouverte").is_none());
    assert!(erreur(&r).contains("'niveau_de_vie'"));
}
