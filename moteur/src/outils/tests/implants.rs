//! `test_implants.py` : les implants (REGLES.md 11) par la session des outils du MJ, sur Néo-Tokyo avec le
//! catalogue d'implants de la bibliothèque. Les parts « session » que `implants.rs` laissait de côté (l'univers
//! vérifié en entier, l'armure portée face à l'armure implantée, `armes_du_joueur`, l'outil et son schéma) sont ici.

use serde_json::json;

use super::*;
use crate::combat::FichePnj;
use crate::implants::{ImplantImpossible, RapportPose};
use crate::ressources;

/// Néo-Tokyo, avec le catalogue d'implants de la bibliothèque (sans leurs genres).
fn neo_tokyo_chrome() -> Univers {
    let mut donnees: Value = ressources::lire_univers("cyberpunk.json").unwrap();
    let catalogue: Value = ressources::lire_bibliotheque("implants.json").unwrap();
    let implants: Vec<Value> = catalogue["implants"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            let mut i = i.as_object().unwrap().clone();
            i.shift_remove("genres");
            Value::Object(i)
        })
        .collect();
    donnees["implants"] = json!({"systemes": catalogue["systemes"], "implants": implants});
    Univers::depuis_json(&donnees, false).unwrap()
}

fn session_chrome(des: &[u32]) -> Session {
    let univers = neo_tokyo_chrome();
    let kaito = univers
        .creer_personnage("Netrunner", &[], DEBUTANT, &crate::univers::tests::fiche_kaito())
        .unwrap();
    let options = OptionsSession {
        arme: Some("Pistolet lourd Arasaka".into()),
        armure: Some("Veste renforcée".into()),
        ..OptionsSession::default()
    };
    let mut s = Session::nouvelle(univers, kaito, Des::truques(des), options).unwrap();
    s.appeler(
        "creer_pnj",
        json!({"identifiant": "doc", "nom": "Doc Mori", "camp": "neutres", "combat": 30, "pv": 10,
               "competences": {"Médecine": 70}}),
    );
    s
}

/// Une pose réussie à coup sûr (01), pour tester les règles sans les dés.
fn poser_direct(
    s: &mut Session,
    nom: &str,
    cote: Option<&str>,
    qualite: &str,
) -> Result<RapportPose, ImplantImpossible> {
    s.remplacer_des(Des::truques(&[1]));
    let mut doc: FichePnj = s.combattant("doc").unwrap().fiche.pnj().unwrap().clone();
    let catalogue = s.univers.catalogue();
    let implant = s.univers.implant(nom).unwrap().clone();
    let perso = std::rc::Rc::clone(&s.personnage);
    crate::implants::poser(
        s.des(),
        &mut doc,
        &mut perso.borrow_mut(),
        &catalogue,
        &implant,
        qualite,
        cote,
    )
}

fn origine(s: &mut Session, nom: &str, cote: Option<&str>) -> Result<RapportPose, ImplantImpossible> {
    poser_direct(s, nom, cote, "d'origine")
}

fn refus(r: Result<RapportPose, ImplantImpossible>) -> String {
    r.unwrap_err().0
}

#[test]
fn le_catalogue_est_valide() {
    let univers = neo_tokyo_chrome();
    assert!(univers.verifier(false).is_empty());
    assert!(univers.implants.len() > 50);
}

#[test]
fn une_option_demande_sa_fondation() {
    let mut s = session_chrome(&[]);
    assert!(refus(origine(&mut s, "Lames-mantis", Some("gauche"))).contains("fondation"));
    origine(&mut s, "Bras cybernétique", Some("gauche")).unwrap();
    origine(&mut s, "Lames-mantis", Some("gauche")).unwrap();
    // pas de bras cybernétique à droite
    assert!(refus(origine(&mut s, "Lames-mantis", Some("droit"))).contains("fondation"));
    assert!(refus(origine(&mut s, "Bras cybernétique", None)).contains("côté"));
}

#[test]
fn une_fondation_a_un_nombre_d_options() {
    let mut s = session_chrome(&[]);
    origine(&mut s, "Bras cybernétique", Some("gauche")).unwrap();
    for option in ["Lames-mantis", "Pistolet intégré", "Lance-grappin"] {
        origine(&mut s, option, Some("gauche")).unwrap();
    }
    assert!(refus(origine(&mut s, "Servomoteurs", Some("gauche"))).contains("plus d'emplacement"));
}

#[test]
fn un_seul_systeme_d_exploitation() {
    let mut s = session_chrome(&[]);
    origine(&mut s, "Sandevistan", None).unwrap();
    assert!(refus(origine(&mut s, "Berserk", None)).contains("Un seul système d'exploitation"));
}

#[test]
fn le_cortex_demande_un_neuroport() {
    let mut s = session_chrome(&[]);
    assert!(refus(origine(&mut s, "Mémoire eidétique", None)).contains("neuroport"));
    origine(&mut s, "Neuroport", None).unwrap();
    origine(&mut s, "Mémoire eidétique", None).unwrap();
}

#[test]
fn le_prix_en_sante_mentale() {
    let mut s = session_chrome(&[]);
    assert_eq!(s.personnage.borrow().sm_max(), 50);
    origine(&mut s, "Yeux cybernétiques", None).unwrap(); // standard : 2
    origine(&mut s, "Optiques Kiroshi", None).unwrap(); // militaire : 6
    origine(&mut s, "Tatouages lumineux", None).unwrap(); // esthétique : 0
    assert_eq!(
        (s.personnage.borrow().sm_max(), s.personnage.borrow().sm),
        (42, 42)
    );
    poser_direct(&mut s, "Peau dermique", None, "usé").unwrap(); // standard usé : 2 + 2
    assert_eq!(s.personnage.borrow().sm_max(), 38);
}

#[test]
fn les_bonus_ne_se_cumulent_pas() {
    let mut s = session_chrome(&[]);
    let base = s.personnage.borrow().valeur("Armes à distance").unwrap();
    origine(&mut s, "Yeux cybernétiques", None).unwrap();
    origine(&mut s, "Viseur balistique", None).unwrap();
    assert_eq!(
        s.personnage.borrow().valeur("Armes à distance").unwrap(),
        base + 5
    );
    origine(&mut s, "Optiques Kiroshi", None).unwrap();
    assert_eq!(
        s.personnage.borrow().valeur("Armes à distance").unwrap(),
        base + 10
    ); // le meilleur, pas +15
}

#[test]
fn l_armure_implantee_ne_se_cumule_pas() {
    let mut s = session_chrome(&[]);
    assert_eq!(s.joueur().unwrap().protection(), 1); // la veste renforcée
    s.remplacer_des(Des::truques(&[30]));
    let r = s.appeler(
        "poser_implant",
        json!({"implant": "Ossature blindée", "charcudoc": "doc"}),
    );
    assert_eq!(r["pose"], true);
    assert_eq!(s.joueur().unwrap().protection(), 3); // la meilleure des deux, pas 4
    let discretion = s.personnage.borrow().valeur("Discrétion").unwrap();
    assert_eq!(s.joueur().unwrap().valeur("Discrétion").unwrap(), discretion - 10); // son malus compte
}

#[test]
fn une_arme_implantee_se_degaine() {
    let mut s = session_chrome(&[]);
    origine(&mut s, "Bras cybernétique", Some("droit")).unwrap();
    origine(&mut s, "Lames-mantis", Some("droit")).unwrap();
    assert!(
        s.armes_du_joueur()
            .unwrap()
            .iter()
            .any(|a| a.nom == "Lames-mantis")
    );
}

#[test]
fn l_outil_et_un_echec() {
    let mut s = session_chrome(&[95]);
    let r = s.appeler(
        "poser_implant",
        json!({"implant": "Neuroport", "charcudoc": "doc"}),
    );
    assert_eq!(r["pose"], false);
    assert!(s.personnage.borrow().implants.is_empty());
    assert_eq!(s.personnage.borrow().sm_max(), 50);
    assert!(noms(&s).contains("poser_implant"));
}

#[test]
fn le_nom_d_un_implant_est_verifie_par_le_moteur_pas_par_une_liste() {
    let mut s = session_chrome(&[5]);
    let schemas = s.schemas();
    let schema = &schemas
        .iter()
        .find(|o| o["function"]["name"] == "poser_implant")
        .unwrap()["function"]["parameters"];
    assert!(schema["properties"]["implant"].get("enum").is_none());
    // une faute : les noms proches
    let r = s.appeler(
        "poser_implant",
        json!({"implant": "Neuroporte", "charcudoc": "doc"}),
    );
    let e = erreur(&r);
    assert!(e.contains("n'existe pas dans cet univers") && e.contains("Neuroport"));
    assert!(s.personnage.borrow().implants.is_empty());
    // un écart de casse est pardonné
    let r = s.appeler(
        "poser_implant",
        json!({"implant": "neuroport", "charcudoc": "doc"}),
    );
    assert_eq!(r["implant"], "Neuroport");
    assert_eq!(r["pose"], true);
}

#[test]
fn pas_d_implant_en_combat() {
    let mut s = session_chrome(&[]);
    s.appeler(
        "creer_pnj",
        json!({"identifiant": "ganger", "nom": "Ganger", "camp": "ennemis", "combat": 40, "pv": 10}),
    );
    s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    let r = s.appeler(
        "poser_implant",
        json!({"implant": "Neuroport", "charcudoc": "doc"}),
    );
    assert!(r.get("erreur").is_some());
}

/// `difflib.get_close_matches(mot, noms des implants, n=8, cutoff=0.5)`, relevé avec le vrai Python.
#[test]
fn les_noms_proches_sont_ceux_de_difflib() {
    let univers = neo_tokyo_chrome();
    let noms: Vec<String> = univers.implants.iter().map(|i| i.nom.clone()).collect();
    let attendus: Value = json!({"Neuroporte": ["Neuroport"], "neuroport": ["Neuroport"],
        "Lame mantis": ["Lames-mantis", "Scanner d'implants", "Jambes cybernétiques", "Poigne magnétique"],
        "bras": [], "Yeux": [], "Optique Kiroshy": ["Optiques Kiroshi"], "zzz": [], "Sandevistan": ["Sandevistan"],
        "Peau dermik": ["Peau dermique", "Peau chromée", "Peau caméléon", "Paume d'interface"],
        "Ossature": ["Ossature blindée"], "Cortex": [],
        "Bras cybernetique": ["Bras cybernétique", "Jambes cybernétiques", "Yeux cybernétiques", "Peau dermique"]});
    for (mot, proches) in attendus.as_object().unwrap() {
        let obtenus = crate::outils::argent::noms_proches(mot, &noms, 8, 0.5);
        assert_eq!(json!(obtenus), *proches, "{mot}");
    }
}
