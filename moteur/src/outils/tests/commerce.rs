//! `test_commerce.py` : acheter, vendre, payer, marchander, commander par les outils du MJ ; puis les scénarios de
//! l'argent relevés avec le vrai Python (`releve_argent.py`).

use serde_json::json;

use super::inventaire::{riche, session_yuki};
use super::*;
use crate::commerce::{MARCHE_NOIR, OCCASION, article, stock};
use crate::economie::decaler;
use crate::inventaire::GARNISSEUR;
use crate::temps::{Moment, Periode};

fn a(s: &Session, nom: &str, famille: Option<Famille>) -> bool {
    s.avec_inventaire(|i| Ok(i.a(nom, famille))).unwrap()
}

fn ajouter(s: &Session, nom: &str, famille: Famille, details: Value) {
    let details = details.as_object().cloned().unwrap_or_default();
    s.avec_inventaire(|i| Ok(i.ajouter(nom, famille, None, details).map(|_| ())?))
        .unwrap();
}

fn argent(s: &Session) -> i64 {
    s.personnage.borrow().argent
}

fn vrac(s: &Session) -> i64 {
    s.avec_inventaire(|i| Ok(i.vrac().values().sum())).unwrap()
}

#[test]
fn le_nom_d_un_objet_est_verifie_par_le_moteur_pas_par_une_liste() {
    let mut s = riche(1000, Des::avec_graine(1));
    for outil in ["acheter", "commander"] {
        let schemas = s.schemas();
        let schema =
            &schemas.iter().find(|o| o["function"]["name"] == outil).unwrap()["function"]["parameters"];
        assert!(schema["properties"]["objet"].get("enum").is_none()); // la liste de tout l'univers n'est plus là
    }
    let r = s.appeler("acheter", json!({"objet": "katana"})); // un écart de casse est pardonné
    assert!(r["achete"] == true && r["objet"] == "Katana" && a(&s, "Katana", Some(Famille::Arme)));
    let r = s.appeler("acheter", json!({"objet": "Katanna"})); // une faute : refusé, avec les noms proches
    assert!(erreur(&r).contains("n'existe pas dans cet univers") && erreur(&r).contains("Katana"));
    assert_eq!(argent(&s), 800);
    let r = s.appeler("acheter", json!({"objet": "Sabre laser"})); // rien de proche : le moteur ne laisse pas deviner
    assert!(erreur(&r).contains("n'existe pas dans cet univers") && argent(&s) == 800);
    let r = s.appeler(
        "commander",
        json!({"objet": "Sabre laser", "lieu": "grande ville"}),
    );
    assert!(erreur(&r).contains("n'existe pas dans cet univers"));
    // Les boîtes et les chargeurs ne valent que pour les armes qu'il possède
    assert!(!erreur(&s.appeler("acheter", json!({"objet": "Boîte de cartouches (Katana)"}))).is_empty());
}

#[test]
fn acheter_du_materiel_courant() {
    let mut s = riche(1000, Des::avec_graine(1));
    let r = s.appeler("acheter", json!({"objet": "Katana"}));
    assert!(
        r["achete"] == true && r["prix"] == 200 && r["argent"] == 800 && a(&s, "Katana", Some(Famille::Arme))
    );
    assert_eq!(
        s.appeler(
            "acheter",
            json!({"objet": "Boîte de cartouches (Pistolet lourd)"})
        )["argent"],
        780
    );
    assert_eq!(vrac(&s), 40);
    assert_eq!(
        s.appeler("acheter", json!({"objet": "Chargeur (Pistolet lourd)"}))["argent"],
        730
    );
    let chargeurs: Vec<i64> = s
        .avec_inventaire(|i| Ok(i.chargeurs().iter().map(|c| c.cartouches).collect()))
        .unwrap();
    assert_eq!(chargeurs, [8, 0]); // un chargeur se vend vide
    s.appeler("acheter", json!({"objet": "Gilet tactique moyen"}));
    s.appeler("acheter", json!({"objet": GARNISSEUR}));
    assert!(a(&s, "Gilet tactique moyen", Some(PORTAGE_FAMILLE)) && a(&s, GARNISSEUR, Some(Famille::Outil)));
    assert_eq!(argent(&s), 430);
    assert!(erreur(&s.appeler("acheter", json!({"objet": "Pistolet lourd"}))).contains("Pas assez d'argent"));
    assert_eq!(argent(&s), 430); // rien n'est débité quand l'achat échoue
}

const PORTAGE_FAMILLE: Famille = Famille::Portage;

#[test]
fn le_restreint_et_le_militaire_ne_sont_pas_en_boutique() {
    let mut s = riche(10000, Des::avec_graine(1));
    assert!(erreur(&s.appeler("acheter", json!({"objet": "Fusil d'assaut"}))).contains("restreint"));
    assert!(erreur(&s.appeler("acheter", json!({"objet": "Lance-roquettes"}))).contains("militaire"));
    let r = s.appeler(
        "commander",
        json!({"objet": "Lance-roquettes", "lieu": "grande ville"}),
    );
    assert!(erreur(&r).contains("militaire"));
    assert!(argent(&s) == 10000 && !a(&s, "Fusil d'assaut", None));
    assert!(!erreur(&s.appeler("acheter", json!({"objet": "Sabre laser"}))).is_empty()); // hors de la liste fermée
}

#[test]
fn le_stock_d_un_vendeur_est_tire_et_dure_une_semaine() {
    let u = cyberpunk();
    let occasions = stock(&u, "armurier_okabe", 3, false).unwrap();
    assert_eq!(occasions.len(), 3);
    assert_eq!(stock(&u, "armurier_okabe", 7, false).unwrap(), occasions); // la même semaine
    assert_ne!(stock(&u, "armurier_okabe", 8, false).unwrap(), occasions);
    assert_ne!(stock(&u, "autre_boutique", 3, false).unwrap(), occasions);
    assert!(occasions.iter().all(|l| l.etat == OCCASION || l.etat == "marque"));
    let noir = stock(&u, "contact_ryo", 3, true).unwrap();
    assert!(noir.len() == 4 && noir.iter().all(|l| l.etat == MARCHE_NOIR));
    let mut s = riche(50000, Des::avec_graine(1));
    let vu = s.appeler(
        "voir_boutique",
        json!({"vendeur": "contact_ryo", "marche_noir": true}),
    );
    assert_eq!(vu["stock"], en_json(&noir));
    assert!(vu["rappel"].as_str().unwrap().contains("commande"));
    let choisi = &noir[0];
    let r = s.appeler(
        "acheter",
        json!({"objet": choisi.objet, "etat": MARCHE_NOIR, "vendeur": "un_autre"}),
    );
    assert!(
        erreur(&r).contains("pas dans le stock")
            || stock(&u, "un_autre", 1, true).unwrap()[0].objet == choisi.objet
    );
    let r = s.appeler(
        "acheter",
        json!({"objet": choisi.objet, "etat": MARCHE_NOIR, "vendeur": "contact_ryo"}),
    );
    assert!(r["achete"] == true && r["prix"] == choisi.prix);
    assert_eq!(choisi.prix, decaler(article(&u, &choisi.objet).unwrap().prix, 1));
    if let Some(occasion) = occasions.iter().find(|l| l.etat == OCCASION) {
        let r = s.appeler(
            "acheter",
            json!({"objet": occasion.objet, "etat": OCCASION, "vendeur": "armurier_okabe"}),
        );
        assert_eq!(r["prix"], decaler(article(&u, &occasion.objet).unwrap().prix, -1));
        let qualite = s
            .avec_inventaire(|i| Ok(i.trouver(&occasion.objet, None)?.details.get("qualite").cloned()))
            .unwrap();
        assert_eq!(qualite, Some(json!("usé")));
    }
}

#[test]
fn vendre_a_un_receleur() {
    let mut s = riche(0, Des::avec_graine(1));
    ajouter(&s, "Katana", Famille::Arme, json!({})); // vaut 200 : deux paliers en dessous, 50
    let mut r = s.appeler("vendre", json!({"objet": "Katana"}));
    r["monnaie"] = json!("");
    assert_eq!(
        texte(&r),
        texte(&json!({"objet": "Katana", "vendu": true, "prix": 50, "argent": 50, "monnaie": ""}))
    );
    ajouter(&s, "Katana", Famille::Arme, json!({"qualite": "usé"})); // usé : 100, donc 20
    assert_eq!(s.appeler("vendre", json!({"objet": "Katana"}))["prix"], 20);
    let objet = s
        .avec_inventaire(|i| Ok(i.noms(Some(Famille::Objet))[0].to_string()))
        .unwrap();
    assert!(erreur(&s.appeler("vendre", json!({"objet": objet}))).contains("pas de valeur marchande"));
    assert!(erreur(&s.appeler("vendre", json!({"objet": "Gilet balistique"}))).contains("sur son dos"));
    ajouter(&s, "Lance-roquettes", Famille::Arme, json!({}));
    assert!(erreur(&s.appeler("vendre", json!({"objet": "Lance-roquettes"}))).contains("contact"));
    assert_eq!(
        s.appeler(
            "vendre",
            json!({"objet": "Lance-roquettes", "par_un_contact": true})
        )["prix"],
        5000
    );
    // vendre l'arme qu'on a en main la retire de la main
    assert_eq!(s.joueur().unwrap().arme.as_ref().unwrap().nom, "Pistolet lourd");
    s.appeler("vendre", json!({"objet": "Pistolet lourd"}));
    assert!(s.joueur().unwrap().arme.is_none() && !a(&s, "Pistolet lourd", None));
}

#[test]
fn marchander_un_achat() {
    // critique : un palier en dessous, et le geste ; réussite : une boîte offerte ; échec : le prix affiché ;
    // maladresse : il refuse de vendre
    for (jet, achete, prix, geste) in [
        (1, true, 500, true),
        (30, true, 1000, true),
        (90, true, 1000, false),
        (100, false, 0, false),
    ] {
        let mut s = riche(5000, Des::truques(&[jet]));
        s.personnage
            .borrow_mut()
            .competences
            .insert("Persuasion".into(), 50);
        s.avec_inventaire(|i| Ok(i.retirer("Pistolet lourd", None).map(|_| ())?))
            .unwrap();
        let r = s.appeler(
            "acheter",
            json!({"objet": "Revolver lourd", "marchander": "persuasion", "attitude": "neutre"}),
        );
        assert_eq!(r["achete"], achete, "{jet} : {r}");
        assert_eq!(r.get("prix").cloned().unwrap_or(json!(0)), json!(prix));
        assert_eq!(r.get("geste").is_some(), geste);
        assert!(argent(&s) == 5000 - prix && r.get("attitude").is_none());
        if geste {
            assert_eq!(vrac(&s), 40); // la boîte de départ, et celle qu'il offre
        }
    }
}

#[test]
fn marchander_une_revente_et_par_la_menace() {
    let mut s = riche(0, Des::truques(&[30, 45]));
    {
        let mut p = s.personnage.borrow_mut();
        p.competences.insert("Persuasion".into(), 50);
        p.competences.insert("Intimidation".into(), 50);
    }
    ajouter(&s, "Katana", Famille::Arme, json!({}));
    assert_eq!(
        s.appeler("vendre", json!({"objet": "Katana", "marchander": "persuasion"}))["prix"],
        100
    );
    ajouter(&s, "Katana", Famille::Arme, json!({}));
    let r = s.appeler(
        "vendre",
        json!({"objet": "Katana", "marchander": "menace", "attitude": "hostile"}),
    );
    assert_eq!(r["prix"], 50); // hostile : difficile, le test échoue
    assert!(r["attitude"].as_str().unwrap().contains("lui en veut"));
    let m = crate::commerce::marchander(
        &mut Des::avec_graine(1),
        50,
        "amical",
        crate::commerce::PERSUASION,
    )
    .unwrap();
    assert!(!m.attitude_baisse());
}

#[test]
fn payer_un_service() {
    let mut s = riche(1000, Des::avec_graine(1));
    assert_eq!(
        s.appeler("payer", json!({"service": "un trajet en taxi"}))["argent"],
        980
    );
    assert_eq!(
        s.appeler("payer", json!({"service": "soigner une blessure grave"}))["argent"],
        480
    );
    assert!(erreur(&s.appeler("payer", json!({"service": "un pot-de-vin"}))).contains("palier"));
    // pas un palier permis
    assert!(!erreur(&s.appeler("payer", json!({"service": "un pot-de-vin", "palier": 300}))).is_empty());
    assert_eq!(
        s.appeler("payer", json!({"service": "un pot-de-vin", "palier": 200}))["argent"],
        280
    );
    let r = s.appeler("payer", json!({"service": "une information", "palier": 500}));
    assert!(erreur(&r).contains("Pas assez d'argent"));
    assert_eq!(argent(&s), 280);
}

#[test]
fn se_detendre_une_fois_par_semaine() {
    let mut s = riche(1000, Des::truques(&[4]));
    s.personnage.borrow_mut().sm -= 10;
    let avant = s.personnage.borrow().sm;
    let r = s.appeler("payer", json!({"service": "une soirée de détente"}));
    assert!(r["sm_gagnee"] == 4 && s.personnage.borrow().sm == avant + 4 && r["argent"] == 800);
    assert!(
        erreur(&s.appeler("payer", json!({"service": "une soirée de détente"}))).contains("déjà détendu")
    );
    s.moment = Moment::new(8, Periode::ApresMidi);
    s.remplacer_des(Des::truques(&[6]));
    assert_eq!(
        s.appeler("payer", json!({"service": "une soirée de détente"}))["argent"],
        600
    );
}

#[test]
fn commander_un_objet_restreint() {
    let mut s = riche(10000, Des::truques(&[30, 2])); // le test réussit ; délai : 2 jours
    s.personnage
        .borrow_mut()
        .competences
        .insert("Persuasion".into(), 60);
    let r = s.appeler(
        "commander",
        json!({"objet": "Fusil d'assaut", "lieu": "grande ville"}),
    );
    assert!(r["commande"] == true && r["prix"] == 5000 && r["arrive"] == "jour 3" && argent(&s) == 5000);
    assert!(!a(&s, "Fusil d'assaut", None));
    assert_eq!(
        Value::Array(
            s.personnage
                .borrow()
                .commandes
                .iter()
                .cloned()
                .map(Value::Object)
                .collect()
        ),
        json!([{"objet": "Fusil d'assaut", "prix": 5000, "jour": 3}])
    );
    s.moment = Moment::new(2, Periode::Nuit);
    let arrive = s.appeler("avancer_temps", Value::Null);
    assert_eq!(arrive["commandes_arrivees"], json!(["Fusil d'assaut"]));
    assert!(a(&s, "Fusil d'assaut", None) && s.personnage.borrow().commandes.is_empty());
    assert_eq!(s.joueur().unwrap().munitions.get("Fusil d'assaut"), Some(&30)); // livré chargé
    let r = s.appeler("commander", json!({"objet": "Katana", "lieu": "grande ville"}));
    assert!(erreur(&r).contains("vente libre"));
    let r = s.appeler(
        "commander",
        json!({"objet": "Fusil d'assaut", "lieu": "village ou nature"}),
    );
    assert!(erreur(&r).contains("il faut une ville"));
    s.remplacer_des(Des::truques(&[95]));
    let rate = s.appeler(
        "commander",
        json!({"objet": "Fusil d'assaut", "lieu": "petite ville"}),
    );
    assert!(rate["commande"] == false && argent(&s) == 5000); // rien n'est payé si le contact ne trouve pas
}

#[test]
fn changer_de_niveau_de_vie_par_l_outil() {
    let mut s = riche(2000, Des::avec_graine(1));
    let r = s.appeler("niveau_de_vie", json!({"niveau": "confortable"}));
    assert!(r["niveau_de_vie"] == "confortable" && r["argent"] == 2000);
    assert!(r["visage"].as_str().unwrap().starts_with("un appartement"));
    s.personnage.borrow_mut().semaine_payee = false;
    let r = s.appeler(
        "niveau_de_vie",
        json!({"niveau": "modeste", "payer_maintenant": true}),
    );
    assert_eq!(r["argent"], 1650);
    assert_eq!(
        s.appeler("niveau_de_vie", json!({"niveau": "à la rue"}))["niveau_de_vie"],
        "à la rue"
    );
}

#[test]
fn sans_inventaire_pas_d_outils_d_argent() {
    let s = session_yuki("solo", Des::avec_graine(1));
    let mut p = s.personnage.borrow().clone();
    p.inventaire = None;
    let ancienne = Session::nouvelle(cyberpunk(), p, Des::avec_graine(1), OptionsSession::default()).unwrap();
    let n = noms(&ancienne);
    for outil in [
        "acheter",
        "vendre",
        "payer",
        "commander",
        "voir_boutique",
        "niveau_de_vie",
        "inventaire",
    ] {
        assert!(!n.contains(outil), "{outil}");
    }
    let n = noms(&s);
    for outil in [
        "acheter",
        "vendre",
        "payer",
        "commander",
        "voir_boutique",
        "niveau_de_vie",
    ] {
        assert!(n.contains(outil), "{outil}");
    }
}

/// `difflib.get_close_matches` de CPython, relevé avec le vrai Python.
#[test]
fn les_noms_proches_sont_ceux_de_difflib() {
    let possibles: Vec<String> = [
        "Katana",
        "Kunai",
        "Couteau",
        "Sac de sport",
        "Fusil d'assaut",
        "Fusil à pompe",
        "Pistolet lourd",
    ]
    .iter()
    .map(|x| x.to_string())
    .collect();
    let cas = [
        ("Katanna", vec!["Katana", "Kunai"]),
        ("Fusil d'asaut", vec!["Fusil d'assaut"]),
        ("pistolet", vec!["Pistolet lourd"]),
        ("Sabre laser", vec!["Sac de sport"]),
        ("zzz", vec![]),
        ("Kat", vec!["Katana", "Kunai"]),
        ("a", vec![]),
        ("Kunia", vec!["Kunai"]),
    ];
    for (mot, attendu) in cas {
        assert_eq!(
            crate::outils::argent::noms_proches(mot, &possibles, 8, 0.5),
            attendu,
            "{mot}"
        );
    }
}

#[test]
fn les_outils_de_l_argent_rendent_ce_que_rend_la_0_3() {
    rejouer_scenarios(
        include_str!("../../../tests/donnees/outils/scenarios-argent.json"),
        &|preparation, s| {
            if preparation == "riche" {
                let mut p = s.personnage.borrow_mut();
                p.argent = 20000;
                p.competences.insert("Persuasion".into(), 50);
                p.competences.insert("Intimidation".into(), 50);
            }
        },
    );
}

#[test]
fn la_pose_d_un_implant_se_paie() {
    let mut s = riche(3000, Des::truques(&[20]));
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "doc", "nom": "Doc Mori", "camp": "neutres", "combat": 30, "pv": 10,
               "competences": {"Médecine": 70}}),
    );
    assert!(r.get("erreur").is_none(), "{r}");
    let r = s.appeler(
        "poser_implant",
        json!({"implant": "Neuroport", "charcudoc": "doc"}),
    );
    assert_eq!((&r["pose"], &r["prix"]), (&json!(true), &json!(2000 + 500)));
    assert_eq!(argent(&s), 500);
    let r = s.appeler(
        "poser_implant",
        json!({"implant": "Paume d'interface", "charcudoc": "doc", "cote": "droit"}),
    );
    assert!(erreur(&r).contains("Pas assez d'argent"));
    let r = s.appeler(
        "poser_implant",
        json!({"implant": "Sandevistan", "charcudoc": "doc"}),
    );
    assert!(erreur(&r).contains("militaire"));
    s.remplacer_des(Des::truques(&[20]));
    let offert = s.appeler(
        "poser_implant",
        json!({"implant": "Paume d'interface", "charcudoc": "doc", "cote": "droit", "offert": true}),
    );
    assert!(
        offert.get("prix").is_none() && offert.get("erreur").is_none(),
        "{offert}"
    );
    assert_eq!(argent(&s), 500);
}
