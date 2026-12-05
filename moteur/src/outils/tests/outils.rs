//! `test_outils.py` : les outils du MJ, appelés comme le ferait le LLM, par leur nom, avec des arguments JSON. Puis
//! la comparaison avec la 0.3 : les schémas et les résultats de scénarios à graine, relevés avec le vrai Python.

use serde_json::json;

use super::*;
use crate::campagne::Campagne;
use crate::personnage::Etat;
use crate::temps::{Moment, Periode};

fn ganger(s: &mut Session, identifiant: &str, profil: Value) {
    let mut arguments = json!({"identifiant": identifiant, "nom": "Ganger", "camp": "ennemis", "combat": 45,
                               "pv": 10, "arme": "Couteau", "dexterite": 55});
    for (cle, v) in profil.as_object().unwrap() {
        arguments[cle] = v.clone();
    }
    let r = s.appeler("creer_pnj", arguments);
    assert!(r.get("erreur").is_none(), "{r}");
}

fn listes_fermees(schema: &Value) -> Vec<Value> {
    match schema {
        Value::Array(l) => l.iter().flat_map(listes_fermees).collect(),
        Value::Object(d) => {
            let mut listes: Vec<Value> = d.get("enum").cloned().into_iter().collect();
            listes.extend(d.values().flat_map(listes_fermees));
            listes
        }
        _ => Vec::new(),
    }
}

fn schema_de<'a>(schemas: &'a [Value], nom: &str) -> &'a Value {
    schemas.iter().find(|o| o["function"]["name"] == nom).unwrap()
}

// --- Catalogue et garde-fous ---------------------------------------------------------------------------------

#[test]
fn aucune_liste_fermee_vide_ne_part_au_serveur() {
    let mut s = session(&[]); // aucun PNJ dans la scène : la liste des PNJ de debut_combat est vide
    let brut = (outil("debut_combat").unwrap().parametres)(&s);
    assert_eq!(brut["properties"]["pnj"]["items"]["enum"], json!([]));
    let listes = listes_fermees(&Value::Array(s.schemas()));
    assert!(!listes.is_empty() && listes.iter().all(|l| l.as_array().is_some_and(|l| !l.is_empty())));
    let schemas = s.schemas();
    let pnj = &schema_de(&schemas, "debut_combat")["function"]["parameters"]["properties"]["pnj"];
    assert!(pnj["items"].get("enum").is_none());
    assert!(
        pnj["items"]["description"]
            .as_str()
            .unwrap()
            .contains("Aucune valeur possible")
    );
    assert_eq!(pnj["description"], "Les PNJ qui combattent.");
    assert!(!erreur(&s.appeler("debut_combat", json!({"pnj": ["inconnu"]}))).is_empty());
    ganger(&mut s, "ganger", json!({}));
    let schemas = s.schemas();
    let pnj = &schema_de(&schemas, "debut_combat")["function"]["parameters"]["properties"]["pnj"];
    assert_eq!(pnj["items"]["enum"], json!(["ganger"]));
}

#[test]
fn un_identifiant_mal_forme_est_refuse() {
    let longs = "g".repeat(41);
    for identifiant in ["ganger 2", "Ganger", "ganger\n<arg>", "", longs.as_str()] {
        let mut s = session(&[]);
        let r = s.appeler(
            "creer_pnj",
            json!({"identifiant": identifiant, "nom": "Ganger", "camp": "ennemis", "combat": 45, "pv": 10}),
        );
        assert!(
            erreur(&r).contains("Identifiant invalide") && s.pnj().is_empty(),
            "{identifiant:?} : {r}"
        );
        ganger(&mut s, "ganger_2", json!({})); // minuscules, chiffres et _ : accepté
    }
}

#[test]
fn schemas_au_format_openai() {
    let schemas = session(&[]).schemas();
    let attendus: BTreeSet<&str> = outils()
        .iter()
        .map(|o| o.nom)
        .filter(|n| {
            ![
                "lancer_sort",
                "attaquer_zone",
                "piloter",
                "reparer",
                "round_poursuite",
                "fin_poursuite",
                "tirer_sur_vehicule",
                "eperonner",
                "tirer_arme_montee",
                "lance_fumigenes",
                "inventaire",
                "monde",
                "melee",
                "reputation",
                "accepter_mission",
                "indice",
                "voir_boutique",
                "acheter",
                "vendre",
                "payer",
                "commander",
                "niveau_de_vie",
                "ouvrir_mission",
                "fouiller",
                "prendre",
                "semaine_de_travail",
                "emprunter",
                "outils",
            ]
            .contains(n)
        })
        .collect();
    // ni magie, ni grenade en main, ni véhicule à Kaito, ni combat, ni poursuite, ni inventaire, ni économie ici
    let obtenus: BTreeSet<&str> = schemas
        .iter()
        .map(|s| s["function"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(obtenus, attendus);
    for schema in &schemas {
        assert_eq!(schema["type"], "function");
        assert_eq!(schema["function"]["parameters"]["type"], "object");
        serde_json::to_string(schema).unwrap(); // sérialisable tel quel pour l'API
    }
}

#[test]
fn les_competences_sont_proposees_avec_les_noms_de_l_univers() {
    let schemas = session(&[]).schemas();
    let competences =
        &schema_de(&schemas, "test_competence")["function"]["parameters"]["properties"]["competence"];
    let liste: Vec<&str> = competences["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(liste.contains(&"Piratage") && !liste.contains(&"Technologie"));
    assert!(liste.contains(&"Cybernétique"));
}

#[test]
fn appels_refuses_sans_planter() {
    let cas = [
        ("lancer_un_d20", json!({}), "Outil inconnu"),
        (
            "test_competence",
            json!({"competence": "Piratage"}),
            "obligatoire manquant : « difficulte »",
        ),
        (
            "test_competence",
            json!({"competence": "Piratage", "difficulte": "-35"}),
            "doit être l'une de ces valeurs",
        ),
        (
            "test_competence",
            json!({"competence": "Être génial", "difficulte": "normale"}),
            "doit être l'une",
        ),
        (
            "test_competence",
            json!({"competence": "Piratage", "difficulte": "normale", "bonus": 50}),
            "Paramètre inconnu",
        ),
        (
            "creer_pnj",
            json!({"identifiant": "x", "nom": "X", "camp": "ennemis", "combat": 200, "pv": 10}),
            "au plus 85",
        ),
        (
            "creer_pnj",
            json!({"identifiant": "x", "nom": "X", "camp": "ennemis", "combat": "45", "pv": 10}),
            "integer",
        ),
        (
            "attaquer",
            json!({"attaquant": "joueur", "cible": "fantome"}),
            "doit être l'une",
        ),
        (
            "attaquer",
            json!({"attaquant": "joueur", "cible": "joueur"}),
            "pas soi-même",
        ),
        ("fin_de_tour", json!({}), "Aucun combat en cours"),
        ("forcer_jet", json!({}), "Aucun test à forcer"),
    ];
    for (nom, arguments, morceau) in cas {
        let r = session(&[]).appeler(nom, arguments);
        assert!(erreur(&r).contains(morceau), "{nom} : {r}");
    }
}

#[test]
fn arguments_en_texte_json() {
    let mut s = session(&[30]);
    assert_eq!(
        s.appeler(
            "test_competence",
            r#"{"competence": "Piratage", "difficulte": "normale"}"#
        )["reussi"],
        true
    );
    assert!(erreur(&s.appeler("test_competence", "{pas du json")).contains("JSON invalide"));
}

#[test]
fn le_journal_garde_chaque_appel() {
    let mut s = session(&[30]);
    s.appeler(
        "test_competence",
        json!({"competence": "Piratage", "difficulte": "normale"}),
    );
    s.appeler("lancer_un_d20", Value::Null);
    let outils: Vec<&str> = s.journal.iter().map(|e| e.outil.as_str()).collect();
    assert_eq!(outils, ["test_competence", "lancer_un_d20"]);
    assert!(s.journal[1].resultat.get("erreur").is_some());
}

// --- Hors combat ---------------------------------------------------------------------------------------------

#[test]
fn test_de_competence() {
    let mut s = session(&[70]);
    let r = s.appeler(
        "test_competence",
        json!({"competence": "Piratage", "difficulte": "difficile", "pourquoi": "Ouvrir la porte"}),
    );
    assert_eq!(
        (&r["jet"], &r["valeur"], &r["degre"], &r["reussi"]),
        (&json!(70), &json!(55), &json!("échec"), &json!(false))
    );
}

#[test]
fn nom_de_socle_accepte_aussi() {
    let r = session(&[10]).appeler(
        "test_competence",
        json!({"competence": "Technologie", "difficulte": "normale"}),
    );
    assert_eq!(r["competence"], "Piratage");
    assert_eq!(r["reussi"], true);
}

#[test]
fn reussite_cochee_pour_la_progression() {
    let mut s = session(&[30]);
    s.appeler(
        "test_competence",
        json!({"competence": "Piratage", "difficulte": "normale"}),
    );
    let cochees: Vec<String> = s
        .personnage
        .borrow()
        .competences_cochees
        .iter()
        .cloned()
        .collect();
    assert_eq!(cochees, ["Technologie"]);
}

#[test]
fn forcer_le_jet() {
    let mut s = session(&[90, 40]);
    s.appeler(
        "test_competence",
        json!({"competence": "Piratage", "difficulte": "normale"}),
    );
    let r = s.appeler("forcer_jet", Value::Null);
    assert_eq!(r["reussi"], true);
    assert_eq!(r["consequence_grave"], false);
    assert!(!erreur(&s.appeler("forcer_jet", Value::Null)).is_empty()); // une seule fois
}

#[test]
fn test_de_caracteristique() {
    let r = session(&[80]).appeler(
        "test_caracteristique",
        json!({"caracteristique": "Intelligence", "difficulte": "normale"}),
    );
    assert_eq!((&r["valeur"], &r["reussi"]), (&json!(75), &json!(false)));
}

#[test]
fn choc() {
    let r = session(&[70, 6, 2, 4]).appeler("choc", json!({"choc": "TORTURE"}));
    assert_eq!(
        (&r["gravite"], &r["perte"], &r["sante_mentale"]),
        (&json!("serieux"), &json!(6), &json!(44))
    );
    assert_eq!(r["crise"], json!({"type": "paralysie", "rounds": 4}));
}

#[test]
fn choc_sans_test_dans_un_monde_impitoyable() {
    let r = session(&[]).appeler("choc", json!({"choc": "CADAVRE_INCONNU"}));
    assert_eq!(r["test"], false);
}

#[test]
fn soins_par_un_pnj_puis_repos() {
    let mut s = session_avec(
        &[40, 3],
        OptionsSession {
            moment: Moment::new(1, Periode::ApresMidi),
            ..Default::default()
        },
    );
    s.personnage.borrow_mut().pv = 5;
    s.appeler(
        "creer_pnj",
        json!({"identifiant": "doc", "nom": "Doc Mori", "camp": "neutres", "combat": 20, "pv": 10,
               "competences": {"Médecine": 70}}),
    );
    assert_eq!(s.appeler("soigner", json!({"soigneur": "doc"}))["pv"], 8);
    assert_eq!(s.appeler("repos", json!({"type": "moyen"}))["pv"], 19); // + la moitié de 23
    assert!(!erreur(&s.appeler("repos", json!({"type": "long"}))).is_empty()); // pas la nuit
    s.appeler("avancer_temps", Value::Null);
    assert_eq!(s.appeler("repos", json!({"type": "long"}))["pv"], 23);
}

#[test]
fn competence_de_pnj_hors_bornes() {
    let r = session(&[]).appeler(
        "creer_pnj",
        json!({"identifiant": "doc", "nom": "Doc", "camp": "neutres", "combat": 20, "pv": 10,
               "competences": {"Médecine": 150}}),
    );
    assert!(erreur(&r).contains("va de 0 à 90"));
}

#[test]
fn sante_mentale_et_jalon() {
    let mut s = session(&[2, 5, 3, 3, 4]);
    s.personnage.borrow_mut().sm = 30;
    assert_eq!(
        s.appeler("recuperer_sante_mentale", json!({"source": "discussion"}))["sante_mentale"],
        32
    );
    assert!(!erreur(&s.appeler("recuperer_sante_mentale", json!({"source": "thérapie"}))).is_empty()); // pas la nuit
    s.moment = Moment::new(1, Periode::Nuit);
    assert_eq!(
        s.appeler("recuperer_sante_mentale", json!({"source": "thérapie"}))["sm_gagnee"],
        6
    ); // critique : 3 + 3
    let r = s.appeler("jalon", json!({"jalon": "objectif"}));
    assert_eq!((&r["sm_gagnee"], &r["xp_gagnee"]), (&json!(4), &json!(0)));
}

#[test]
fn etat() {
    let r = session(&[]).appeler("etat", Value::Null);
    assert_eq!(r["joueur"]["pv"], 23);
    assert_eq!(r["joueur"]["arme"], "Pistolet lourd Arasaka");
    assert_eq!(r["joueur"]["munitions"], 8);
    assert!(r.get("combat").is_none());
}

// --- Combat --------------------------------------------------------------------------------------------------

#[test]
fn un_combat_complet() {
    // Kaito tire (30 : réussite, 1d10 = 6, +1 de l'Arasaka), le ganger réussit sa Constitution (10), puis le ganger
    // frappe (82 : échec) et Kaito esquive (26).
    let mut s = session(&[30, 6, 10, 82, 26]);
    ganger(&mut s, "ganger", json!({}));
    let debut = s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    assert_eq!(debut["ordre_initiative"], json!(["Kaito", "Ganger"]));
    let tir = s.appeler("attaquer", json!({"attaquant": "joueur", "cible": "ganger"}));
    let mut touche = tir["touche"].as_object().unwrap().clone();
    assert_eq!(touche.shift_remove("test_constitution").unwrap()["reussi"], true);
    assert_eq!(
        Value::Object(touche),
        json!({"qui": "Ganger", "degats_bruts": 7, "armure": 0, "degats": 7, "pv": 3, "blessure_grave": true,
               "etat": "actif"})
    );
    assert!(
        erreur(&s.appeler("attaquer", json!({"attaquant": "ganger", "cible": "joueur"})))
            .contains("pas le tour de Ganger")
    );
    assert_eq!(s.appeler("fin_de_tour", Value::Null)["au_tour_de"], "ganger");
    let coup = s.appeler(
        "attaquer",
        json!({"attaquant": "ganger", "cible": "joueur", "defense": "esquive"}),
    );
    assert_eq!(coup["issue"], "défenseur");
    assert_eq!(s.appeler("etat", Value::Null)["combat"]["round"], 1);
    let fin = s.appeler("fin_de_tour", Value::Null);
    assert_eq!(
        (&fin["round"], &fin["nouveau_round"], &fin["au_tour_de"]),
        (&json!(2), &json!(true), &json!("joueur"))
    );
    let fiche = fin["fiche"].as_str().unwrap();
    assert!(fiche.contains("Ganger : 3/5 PV, actif, blessure grave") && fiche.contains("## Round 1"));
    assert!(
        s.appeler(
            "fin_combat",
            json!({"moments_forts": "Kaito blesse le ganger, qui rate son coup."})
        )
        .get("etats")
        .is_some()
    );
    assert!(!erreur(&s.appeler("fin_de_tour", Value::Null)).is_empty());
}

#[test]
fn budget_du_round_respecte() {
    let mut s = session(&[30, 6, 10]);
    ganger(&mut s, "ganger", json!({}));
    s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    s.appeler("attaquer", json!({"attaquant": "joueur", "cible": "ganger"}));
    let r = s.appeler("attaquer", json!({"attaquant": "joueur", "cible": "ganger"}));
    assert!(erreur(&r).contains("budget du round"));
}

#[test]
fn viser_recharger_degainer() {
    let mut s = session(&[80]);
    ganger(&mut s, "ganger", json!({}));
    s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    let r = s.appeler("action_combat", json!({"qui": "joueur", "action": "viser"}));
    assert_eq!(r["budget_restant"]["action mineure"], 0);
    assert_eq!(
        s.appeler("attaquer", json!({"attaquant": "joueur", "cible": "ganger"}))["attaque"]["valeur"],
        70
    );
    assert!(!erreur(&s.appeler("action_combat", json!({"qui": "joueur", "action": "deplacer"}))).is_empty()); // a visé
    s.appeler("fin_de_tour", Value::Null);
    s.appeler("fin_de_tour", Value::Null); // le ganger ne fait rien : retour au round 2, au tour de Kaito
    let r = s.appeler(
        "action_combat",
        json!({"qui": "joueur", "action": "degainer", "arme": "Couteau"}),
    );
    assert_eq!(s.joueur().unwrap().arme.as_ref().unwrap().nom, "Couteau");
    assert!(r.get("munitions").is_none());
}

#[test]
fn embuscade_et_surprise() {
    let mut s = session(&[10, 40]);
    ganger(&mut s, "ganger", json!({}));
    assert_eq!(
        s.appeler("embuscade", json!({"discretion_agresseurs": 60}))["joueur_surpris"],
        true
    );
    s.appeler("debut_combat", json!({"pnj": ["ganger"], "surpris": "joueur"}));
    assert!(
        erreur(&s.appeler("attaquer", json!({"attaquant": "joueur", "cible": "ganger"})))
            .contains("ne peut pas agir")
    );
}

#[test]
fn mourant_stabilise_et_destin() {
    let mut s = session(&[3, 60]);
    ganger(&mut s, "ganger", json!({}));
    s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    let g = s.combattant_mut("ganger").unwrap();
    g.fiche.set_pv(0);
    g.fiche.set_etat(Etat::Mourant);
    s.personnage
        .borrow_mut()
        .competences
        .insert("Médecine".into(), 40);
    assert_eq!(
        s.appeler("stabiliser", json!({"soigneur": "joueur", "mourant": "ganger"}))["etat"],
        "stable"
    );
    {
        let mut p = s.personnage.borrow_mut();
        p.etat = Etat::Mort;
        p.pv = 0;
    }
    let r = s.appeler("point_de_destin", json!({"usage": "laisse_pour_mort"}));
    assert_eq!(
        (&r["etat"], &r["points_destin_restants"]),
        (&json!("stable"), &json!(1))
    );
}

#[test]
fn deux_combats_d_affilee() {
    let mut s = session(&[30, 6, 10, 30, 3]);
    ganger(&mut s, "ganger", json!({}));
    s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    s.appeler("attaquer", json!({"attaquant": "joueur", "cible": "ganger"}));
    s.appeler("fin_combat", json!({"moments_forts": "Kaito abat le ganger."}));
    ganger(&mut s, "ganger2", json!({}));
    s.appeler("debut_combat", json!({"pnj": ["ganger2"]}));
    // budget remis à neuf
    assert!(
        s.appeler("attaquer", json!({"attaquant": "joueur", "cible": "ganger2"}))
            .get("erreur")
            .is_none()
    );
}

// --- Le tour de parole, la fiche du combat et les souvenirs ----------------------------------------------------

fn combat_en_cours(dossier: Option<&std::path::Path>, des: &[u32]) -> Session {
    let options = OptionsSession {
        campagne: dossier.map(Campagne::new),
        ..Default::default()
    };
    let mut s = session_avec(des, options);
    ganger(&mut s, "ganger", json!({}));
    s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    s
}

/// Un dossier temporaire neuf pour une campagne de test.
fn dossier(nom: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("aria-outils-{nom}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn le_tour_du_joueur_ne_se_saute_pas() {
    let mut s = combat_en_cours(None, &[]);
    let r = s.appeler("fin_de_tour", Value::Null);
    assert!(erreur(&r).contains("rends-lui la main"));
    assert_eq!(
        s.appeler("fin_de_tour", json!({"passe": true}))["au_tour_de"],
        "ganger"
    );
}

#[test]
fn la_consigne_dit_qui_joue() {
    let mut s = combat_en_cours(None, &[10]); // 10 : la Constitution de Kaito, mourant, à la fin du round 1
    let debut = &s
        .journal
        .iter()
        .find(|e| e.outil == "debut_combat")
        .unwrap()
        .resultat;
    assert_eq!(debut["au_tour_de"], "joueur");
    assert!(
        debut["consigne"]
            .as_str()
            .unwrap()
            .contains("Ne joue pas son tour à sa place")
    );
    assert_eq!(s.appeler("etat", Value::Null)["combat"]["au_tour_de"], "Kaito");
    let r = s.appeler("fin_de_tour", json!({"passe": true}));
    let consigne = r["consigne"].as_str().unwrap();
    assert!(consigne.contains("C'est au tour de Ganger (ganger)") && !consigne.contains("hors de combat"));
    s.personnage.borrow_mut().etat = Etat::Mourant;
    let r = s.appeler("fin_de_tour", Value::Null); // round 2 : Kaito ne peut plus agir, on passe directement au ganger
    assert_eq!(r["au_tour_de"], "ganger");
    assert!(r["consigne"].as_str().unwrap().contains("hors de combat"));
}

#[test]
fn la_fiche_est_ecrite_a_chaque_round() {
    let d = dossier("fiche");
    let mut s = combat_en_cours(Some(&d), &[80]);
    s.appeler("attaquer", json!({"attaquant": "joueur", "cible": "ganger"}));
    s.appeler("fin_de_tour", Value::Null);
    assert!(!d.join("combat.md").exists()); // le round n'est pas fini
    s.appeler("fin_de_tour", Value::Null);
    let fiche = crate::campagne::lire_texte(&d.join("combat.md")).unwrap();
    assert!(fiche.starts_with("# Combat — round 2"));
    assert!(fiche.contains("- → Kaito : 23/23 PV") && fiche.contains("⚔️ Kaito attaque Ganger : 80"));
    assert!(fiche.contains("  - → Raté."));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn fin_combat_verse_le_combat_dans_les_souvenirs() {
    let d = dossier("souvenirs");
    let mut s = combat_en_cours(Some(&d), &[80]);
    s.appeler("attaquer", json!({"attaquant": "joueur", "cible": "ganger"}));
    s.appeler("fin_de_tour", Value::Null);
    s.appeler("fin_de_tour", Value::Null);
    assert!(!erreur(&s.appeler("fin_combat", json!({"moments_forts": "  "}))).is_empty());
    assert!(
        erreur(&s.appeler("fin_combat", json!({"moments_forts": "Bla. ".repeat(200)}))).contains("Trop long")
    );
    let r = s.appeler(
        "fin_combat",
        json!({"moments_forts": "Kaito rate son tir, le ganger s'enfuit sous la pluie."}),
    );
    let souvenirs = crate::campagne::lire_texte(&d.join("souvenirs.md")).unwrap();
    assert!(souvenirs.starts_with("# Souvenirs de la campagne"));
    assert!(souvenirs.contains("## Jour 1, matin — Combat contre Ganger (2 rounds)"));
    assert!(
        souvenirs.contains("le ganger s'enfuit sous la pluie.")
            && souvenirs.contains("- Ganger : actif, 10/10 PV")
    );
    assert!(souvenirs.contains(r["souvenir"].as_str().unwrap()));
    assert!(!d.join("combat.md").exists()); // la fiche est effacée une fois le souvenir écrit
    assert!(s.combat.is_none());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn si_le_souvenir_ne_s_ecrit_pas_le_combat_reste() {
    let d = dossier("disque-plein");
    let mut s = combat_en_cours(Some(&d), &[80]);
    s.appeler("attaquer", json!({"attaquant": "joueur", "cible": "ganger"}));
    s.appeler("fin_de_tour", Value::Null);
    s.appeler("fin_de_tour", Value::Null);
    // Le Python remplace ajouter_souvenir par une fonction qui lève OSError ; ici, souvenirs.md est un dossier.
    std::fs::create_dir_all(d.join("souvenirs.md")).unwrap();
    assert!(
        erreur(&s.appeler("fin_combat", json!({"moments_forts": "Kaito rate."})))
            .contains("le combat reste ouvert")
    );
    assert!(s.combat.is_some() && d.join("combat.md").exists());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn un_pnj_hors_du_combat_est_refuse_puis_rejoint() {
    let mut s = combat_en_cours(None, &[80]);
    ganger(
        &mut s,
        "tireur",
        json!({"nom": "Tireur", "arme": "Pistolet lourd"}),
    );
    let r = s.appeler("attaquer", json!({"attaquant": "joueur", "cible": "tireur"}));
    assert!(erreur(&r).contains("ne fait pas partie du combat") && erreur(&r).contains("rejoindre_combat"));
    let r = s.appeler("rejoindre_combat", json!({"pnj": ["tireur"]}));
    assert_eq!(r["ordre_initiative"], json!(["Kaito", "Ganger", "Tireur"]));
    assert_eq!(r["au_tour_de"], "joueur");
    assert!(
        s.appeler("attaquer", json!({"attaquant": "joueur", "cible": "tireur"}))
            .get("erreur")
            .is_none()
    );
    assert!(
        erreur(&s.appeler("rejoindre_combat", json!({"pnj": ["tireur"]}))).contains("déjà dans le combat")
    );
}

#[test]
fn un_identifiant_deja_pris_propose_un_identifiant_libre() {
    let mut s = session(&[]);
    ganger(&mut s, "ganger", json!({}));
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "ganger", "nom": "Ganger au pistolet", "camp": "ennemis", "combat": 50, "pv": 10}),
    );
    assert!(erreur(&r).contains("PNJ existants : ganger (Ganger)") && erreur(&r).contains("« ganger_2 »"));
}

#[test]
fn un_test_reussi_rappelle_qu_il_ne_se_relance_pas() {
    let mut s = session(&[30, 95]);
    let r = s.appeler(
        "test_competence",
        json!({"competence": "Piratage", "difficulte": "normale"}),
    );
    assert!(r["consigne"].as_str().unwrap().contains("ne se relance pas"));
    let r = s.appeler(
        "test_caracteristique",
        json!({"caracteristique": "Force", "difficulte": "normale"}),
    );
    assert!(r.get("consigne").is_none());
}

// --- Mémoire de la campagne ------------------------------------------------------------------------------------

#[test]
fn le_mj_note_pnj_et_fils() {
    let d = dossier("memoire");
    let mut s = session_avec(
        &[],
        OptionsSession {
            campagne: Some(Campagne::new(&d)),
            ..Default::default()
        },
    );
    let r = s.appeler(
        "noter_pnj",
        json!({"identifiant": "doc_mori", "nom": "Doc Mori", "role": "charcudoc", "attitude": "amical"}),
    );
    assert_eq!(r["etat"], "vivant");
    assert!(
        crate::campagne::lire_texte(&d.join("pnj.md"))
            .unwrap()
            .contains("Doc Mori (doc_mori)")
    );
    assert!(
        erreur(&s.appeler("ouvrir_fil", json!({"identifiant": "Dette Mori", "fil": "…"})))
            .contains("Identifiant invalide")
    );
    assert!(
        s.appeler(
            "ouvrir_fil",
            json!({"identifiant": "dette_mori", "fil": "Mori doit un service."})
        )
        .get("erreur")
        .is_none()
    );
    let schema = (outil("clore_fil").unwrap().parametres)(&s);
    assert_eq!(schema["properties"]["identifiant"]["enum"], json!(["dette_mori"])); // le MJ ne peut clore qu'un fil ouvert
    let r = s.appeler(
        "clore_fil",
        json!({"identifiant": "dette_mori", "issue": "Mori a recousu Kaito."}),
    );
    assert_eq!(r["issue"], "Mori a recousu Kaito.");
    assert!(
        crate::campagne::lire_texte(&d.join("fils.md"))
            .unwrap()
            .contains("- Issue : Mori a recousu Kaito.")
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn fin_scene_va_dans_les_souvenirs() {
    let d = dossier("scene");
    let mut s = session_avec(
        &[],
        OptionsSession {
            campagne: Some(Campagne::new(&d)),
            ..Default::default()
        },
    );
    assert!(
        erreur(&s.appeler("fin_scene", json!({"titre": "  ", "moments_forts": "Rien."}))).contains("titre")
    );
    let r = s.appeler(
        "fin_scene",
        json!({"titre": "Chez Doc Mori", "moments_forts": "Mori recoud Kaito et lui doit un service."}),
    );
    assert!(
        r["souvenir"]
            .as_str()
            .unwrap()
            .starts_with("## Jour 1, matin — Chez Doc Mori")
    );
    assert!(
        crate::campagne::lire_texte(&d.join("souvenirs.md"))
            .unwrap()
            .contains("Mori recoud Kaito")
    );
    assert_eq!(s.memoire.souvenirs, [r["souvenir"].as_str().unwrap().trim()]);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn pas_de_fin_de_scene_en_plein_combat() {
    let mut s = combat_en_cours(None, &[80]);
    let r = s.appeler(
        "fin_scene",
        json!({"titre": "La ruelle", "moments_forts": "Kaito fuit."}),
    );
    assert!(erreur(&r).contains("fin_combat"));
}

#[test]
fn un_pnj_mort_reste_mort() {
    let mut s = combat_en_cours(None, &[80]);
    s.appeler(
        "noter_pnj",
        json!({"identifiant": "ganger", "nom": "Ganger", "role": "voyou", "attitude": "hostile"}),
    );
    s.combattant_mut("ganger").unwrap().fiche.set_etat(Etat::Mort);
    assert!(
        s.appeler("fin_combat", json!({"moments_forts": "Kaito abat le ganger."}))
            .get("erreur")
            .is_none()
    );
    assert!(s.memoire.est_mort("ganger"));
    s.oublier_les_pnj();
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "ganger", "nom": "Ganger", "camp": "ennemis", "combat": 45, "pv": 10}),
    );
    assert!(erreur(&r).contains("est mort"));
}

// --- La 0.3, relevée avec le vrai Python ---------------------------------------------------------------------

#[test]
fn les_schemas_sont_ceux_de_la_0_3() {
    let reference: Value =
        serde_json::from_str(include_str!("../../../tests/donnees/outils/schemas.json")).unwrap();
    let mut ecarts = Vec::new();
    for (cle, attendus) in reference.as_object().unwrap() {
        let morceaux: Vec<&str> = cle.split('/').collect();
        let univers = morceaux[0];
        let mut s = session_de_reference(univers, 1);
        match &morceaux[1..] {
            ["fermees"] => {}
            ["ouverte", famille] => {
                s.appeler("outils", json!({"famille": famille}));
            }
            ["eteintes", reste @ ..] => {
                s.familles = false;
                if !reste.is_empty() {
                    let r = if s.monde.is_some() {
                        let role = crate::pnj::noms_des_roles(s.monde.as_ref().unwrap()).unwrap()[0].clone();
                        s.appeler(
                            "creer_pnj",
                            json!({"identifiant": "ganger", "sexe": "homme", "camp": "ennemis", "role": role,
                                   "menace": "faible"}),
                        )
                    } else {
                        let arme = s.univers.armes[0].nom.clone();
                        s.appeler(
                            "creer_pnj",
                            json!({"identifiant": "ganger", "nom": "Ganger", "camp": "ennemis", "combat": 45,
                                   "pv": 10, "arme": arme}),
                        )
                    };
                    assert!(r.get("erreur").is_none(), "{r}");
                }
                if reste == ["combat"] {
                    let r = s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
                    assert!(r.get("erreur").is_none(), "{r}");
                }
            }
            autre => panic!("cas inconnu : {autre:?}"),
        }
        let obtenus = s.schemas();
        let attendus = attendus.as_array().unwrap();
        let noms = |l: &[Value]| -> Vec<String> {
            l.iter()
                .map(|o| o["function"]["name"].as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(noms(&obtenus), noms(attendus), "{cle} : les outils et leur ordre");
        for (o, a) in obtenus.iter().zip(attendus) {
            if texte(o) != texte(a) {
                ecarts.push(format!("{cle} : {}", a["function"]["name"]));
            }
        }
    }
    assert!(
        ecarts.is_empty(),
        "schémas différents de la 0.3 :\n{}",
        ecarts.join("\n")
    );
}

#[test]
fn les_outils_du_socle_rendent_ce_que_rend_la_0_3() {
    rejouer_scenarios(
        include_str!("../../../tests/donnees/outils/scenarios-socle.json"),
        &|_, _| {},
    );
}

#[test]
fn le_combat_rend_ce_que_rend_la_0_3() {
    rejouer_scenarios(
        include_str!("../../../tests/donnees/outils/scenarios-combat.json"),
        &|_, _| {},
    );
}
