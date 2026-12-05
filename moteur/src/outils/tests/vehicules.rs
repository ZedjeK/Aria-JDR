//! `test_vehicules.py` : les tests qui passent par la session des outils du MJ (une poursuite, un accident, une
//! réparation et la sauvegarde du véhicule), plus la neige dans une poursuite à pied (`test_meteo.py`), et le
//! relevé à graine des outils des véhicules (`scenarios-vehicules.json`, relevé avec le vrai Python).

use serde_json::json;

use super::*;
use crate::compte_rendu::decrire;
use crate::sauvegarde::Partie;
use crate::univers::tests::donnees_cyberpunk;
use crate::vehicules::Engin;

/// `session_motarde` : Kaito à Néo-Tokyo, sans arme, sur une moto sportive (l'univers reçoit aussi une berline).
pub(crate) fn session_motarde(des: &[u32]) -> Session {
    let mut donnees = donnees_cyberpunk();
    let vehicules = donnees["vehicules"].as_array_mut().unwrap();
    vehicules.push(
        json!({"nom": "Moto sportive", "type": "terrestre", "gabarit": "léger", "vitesse": "très rapide",
                          "maniabilite": 10, "structure": 15, "blindage": 1, "places": 2}),
    );
    vehicules.push(
        json!({"nom": "Berline", "type": "terrestre", "gabarit": "moyen", "vitesse": "rapide",
                          "maniabilite": 0, "structure": 30, "blindage": 2, "places": 4}),
    );
    let univers = crate::univers::Univers::depuis_json(&donnees, false).unwrap();
    assert_eq!(univers.verifier(false), Vec::<String>::new());
    let kaito = univers
        .creer_personnage("Netrunner", &[], DEBUTANT, &fiche_kaito())
        .unwrap();
    let options = OptionsSession {
        vehicule: Some(VehiculeDeDepart::Nom("Moto sportive".into())),
        ..OptionsSession::default()
    };
    Session::nouvelle(univers, kaito, Des::truques(des), options).unwrap()
}

fn noms_des_outils(s: &Session) -> BTreeSet<String> {
    s.schemas()
        .iter()
        .map(|x| x["function"]["name"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn une_poursuite_par_les_outils() {
    let mut s = session_motarde(&[1, 1, 90]);
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "flic", "nom": "Flic", "camp": "ennemis", "combat": 45, "pv": 10,
               "vehicule": "Berline", "competences": {"Conduite": 50}}),
    );
    assert!(r.get("erreur").is_none(), "{r}");
    let noms = noms_des_outils(&s);
    for nom in ["debut_poursuite", "piloter", "reparer"] {
        assert!(noms.contains(nom), "{nom}");
    }
    assert!(!noms.contains("round_poursuite"));
    let debut = s.appeler(
        "debut_poursuite",
        json!({"fuyard": "joueur", "poursuivants": ["flic"], "zone": "Autoroute"}),
    );
    assert_eq!(
        debut["vehicules"],
        json!({"joueur": "Moto sportive", "flic": "Berline"})
    );
    let r = s.appeler("round_poursuite", json!({}));
    assert_eq!(r["evenement"], "voie dégagée");
    assert_eq!(r["duels"][0]["gagnant"], "Kaito");
    assert_eq!(r["issue"], "semé");
    assert_eq!(r["duels"][0]["jet_poursuivant"]["valeur"], 50);
    let lignes = decrire("round_poursuite", &json!({}), &r, &s);
    assert_eq!(lignes[0], "🏁 Round 1 de poursuite, Autoroute : voie dégagée");
    assert!(lignes.last().unwrap().contains("semé"));
    assert_eq!(s.appeler("etat", Value::Null)["poursuite"]["issue"], "semé");
    s.appeler("fin_poursuite", Value::Null);
    assert!(s.poursuite.is_none());
}

#[test]
fn accident_reparation_et_sauvegarde() {
    let mut s = session_motarde(&[100, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]);
    let pv = s.personnage.borrow().pv;
    let r = s.appeler("piloter", json!({"difficulte": "difficile"}));
    assert_eq!(r["accident"]["structure_perdue"], 4);
    assert_eq!(r["accident"]["occupants"][0]["degats"], 4);
    assert_eq!(s.personnage.borrow().pv, pv - 4);
    assert_eq!(s.vehicule.as_ref().unwrap().structure, 11);
    let r = s.appeler("reparer", json!({"reparateur": "joueur", "atelier": true}));
    assert_eq!((&r["structure_rendue"], &r["structure"]), (&json!(4), &json!(15)));
    assert!(erreur(&s.appeler("reparer", json!({"reparateur": "joueur"}))).contains("déjà"));
    s.vehicule.as_mut().unwrap().structure = 9;
    let mut partie = Partie::nouvelle(s.personnage.borrow().clone(), s.univers.clone());
    partie.moment = s.moment;
    partie.vehicule = s.vehicule.as_ref().unwrap().vers_json().as_object().cloned();
    let partie = Partie::depuis_json(&partie.vers_json()).unwrap();
    let options = OptionsSession {
        moment: partie.moment,
        vehicule: partie
            .vehicule
            .map(|v| VehiculeDeDepart::Sauvegarde(Value::Object(v))),
        ..OptionsSession::default()
    };
    let reprise = Session::nouvelle(partie.univers, partie.personnage, Des::truques(&[]), options).unwrap();
    let engin = reprise.vehicule.as_ref().unwrap();
    assert_eq!(engin.structure, 9);
    assert_eq!(engin.derniere_reparation, Some(s.moment));
}

/// `test_meteo.py::test_la_neige_dans_une_poursuite_a_pied` : dehors, la neige gêne ceux qui courent.
#[test]
fn la_neige_dans_une_poursuite_a_pied() {
    use crate::noms::essais::{imposes, petit};
    let mut etat = petit();
    crate::meteo::installer(
        &mut etat,
        &mut imposes(&[3, 3]),
        "Cyberpunk",
        "Osaka sous la pluie acide",
        1,
    );
    let mut m = crate::meteo::lire(&etat).unwrap();
    m.temps = Some("neige".into());
    crate::meteo::ecrire(&mut etat, &m);
    let mut s = session_avec(
        &[50],
        OptionsSession {
            monde: Some(etat),
            ..OptionsSession::default()
        },
    );
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "ganger", "nom": "Ganger", "camp": "ennemis", "combat": 45, "pv": 10,
               "arme": "Couteau", "dexterite": 55}),
    );
    assert!(r.get("erreur").is_none(), "{r}");
    let r = s.appeler(
        "debut_poursuite",
        json!({"fuyard": "joueur", "poursuivants": ["ganger"], "zone": "Centre-ville", "dehors": true}),
    );
    assert_eq!(s.poursuite.as_ref().unwrap().malus_a_pied, -10);
    assert!(r["meteo"].as_str().unwrap().contains("neige"));
    s.poursuite = None;
    let r = s.appeler(
        "debut_poursuite",
        json!({"fuyard": "joueur", "poursuivants": ["ganger"], "zone": "Centre-ville"}),
    );
    assert_eq!(s.poursuite.as_ref().unwrap().malus_a_pied, 0);
    assert!(r.get("meteo").is_none());
}

// --- La 0.3, relevée avec le vrai Python ---------------------------------------------------------------------

/// Les préparations de `releve_vehicules.py` : le joueur reçoit un véhicule de l'univers.
fn preparer(nom: &str, s: &mut Session) {
    let vehicule = match nom {
        "" => return,
        "moto" => "Moto sportive",
        "blinde" => "Blindé de transport",
        autre => panic!("préparation inconnue : {autre}"),
    };
    s.vehicule = Some(Engin::nouveau(s.univers.vehicule(vehicule).unwrap().clone()));
}

#[test]
fn les_vehicules_rendent_ce_que_rend_la_0_3() {
    rejouer_scenarios(
        include_str!("../../../tests/donnees/outils/scenarios-vehicules.json"),
        &preparer,
    );
}

#[test]
fn les_schemas_des_vehicules_sont_ceux_de_la_0_3() {
    let reference: Value = serde_json::from_str(include_str!(
        "../../../tests/donnees/outils/schemas-vehicules.json"
    ))
    .unwrap();
    let scenario = reference["appels"].as_array().unwrap();
    let mut s = session_de_reference("kaito", 1);
    s.familles = false;
    preparer("blinde", &mut s);
    for (k, (appel, attendus)) in scenario
        .iter()
        .zip(reference["schemas"].as_array().unwrap())
        .enumerate()
    {
        if let Some(outil) = appel[0].as_str() {
            let r = s.appeler(outil, appel[1].clone());
            assert!(r.get("erreur").is_none(), "{r}");
        }
        let obtenus = s.schemas();
        let attendus = attendus.as_array().unwrap();
        let noms = |l: &[Value]| -> Vec<String> {
            l.iter()
                .map(|o| o["function"]["name"].as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(
            noms(&obtenus),
            noms(attendus),
            "étape {k} : les outils et leur ordre"
        );
        // Les outils des véhicules et des poursuites (les autres sont comparés par `les_schemas_sont_ceux_de_la_0_3`)
        for (o, a) in obtenus.iter().zip(attendus) {
            let nom = a["function"]["name"].as_str().unwrap();
            if crate::familles::famille_de(nom) == Some(crate::familles::POURSUITE) || nom == "lancer_drone" {
                assert_eq!(texte(o), texte(a), "étape {k} : {nom}");
            }
        }
    }
}
