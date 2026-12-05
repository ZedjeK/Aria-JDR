//! `test_gains.py` : les missions payées, le métier, les dettes, le lien à charge et le butin, par les outils du MJ
//! (les tests du module seul sont dans `gains.rs`).

use serde_json::json;

use super::inventaire::{combat_yuki, session_yuki};
use super::*;
use crate::economie::{self, passer_les_echeances};
use crate::personnage::{Etat, Personnage};
use crate::temps::{Moment, Periode};

/// `partie(u, argent, des, …)` de test_gains.py.
fn partie(argent: i64, des: Des, variante: &str) -> Session {
    let s = session_yuki(variante, des);
    s.personnage.borrow_mut().argent = argent;
    s
}

fn argent(s: &Session) -> i64 {
    s.personnage.borrow().argent
}

// --- Les missions ---------------------------------------------------------------------------------------

#[test]
fn une_mission_est_payee_a_la_cloture() {
    let mut s = partie(1000, Des::avec_graine(1), "solo");
    let r = s.appeler(
        "ouvrir_mission",
        json!({"identifiant": "extraction", "fil": "Sortir Tanaka de sa tour.", "danger": "risquée"}),
    );
    assert!(r["recompense"] == 2000 && r["avance"] == 0 && s.memoire.fils["extraction"].ouvert());
    assert_eq!(
        s.appeler("etat", Value::Null)["joueur"]["missions"],
        json!({"extraction": 2000})
    );
    let r = s.appeler(
        "clore_fil",
        json!({"identifiant": "extraction", "issue": "Tanaka est sorti."}),
    );
    assert!(erreur(&r).contains("reussie"));
    assert!(s.memoire.fils["extraction"].ouvert() && argent(&s) == 1000); // rien n'est clos ni versé
    let r = s.appeler(
        "clore_fil",
        json!({"identifiant": "extraction", "issue": "Tanaka est sorti.", "reussie": true}),
    );
    assert!(
        r["recompense_versee"] == 2000 && argent(&s) == 3000 && s.personnage.borrow().missions.is_empty()
    );
    // une mission ratée ne paie pas ; un fil ordinaire se clôt comme avant
    s.appeler(
        "ouvrir_mission",
        json!({"identifiant": "livraison", "fil": "Livrer un colis.", "danger": "simple"}),
    );
    let r = s.appeler(
        "clore_fil",
        json!({"identifiant": "livraison", "issue": "Le colis est perdu.", "reussie": false}),
    );
    assert_eq!(r["recompense_versee"], 0);
    s.appeler(
        "ouvrir_fil",
        json!({"identifiant": "dette_mori", "fil": "Une dette envers Mori."}),
    );
    let r = s.appeler(
        "clore_fil",
        json!({"identifiant": "dette_mori", "issue": "Réglée."}),
    );
    assert!(r.get("mission_reussie").is_none());
    assert_eq!(argent(&s), 3000);
    let r = s.appeler(
        "ouvrir_mission",
        json!({"identifiant": "x", "fil": "y", "danger": "suicidaire"}),
    );
    assert!(r.get("erreur").is_some());
}

#[test]
fn marchander_une_mission() {
    for (jet, recompense, avance) in [(1, 5000, 0), (30, 2000, 500), (90, 2000, 0), (100, 1000, 0)] {
        let mut s = partie(0, Des::truques(&[jet]), "solo");
        s.personnage
            .borrow_mut()
            .competences
            .insert("Persuasion".into(), 50);
        let r = s.appeler(
            "ouvrir_mission",
            json!({"identifiant": "m", "fil": "Une escorte.", "danger": "risquée", "marchander": "persuasion"}),
        );
        assert_eq!(
            (&r["recompense"], &r["avance"]),
            (&json!(recompense), &json!(avance)),
            "{jet}"
        );
        assert_eq!(argent(&s), avance);
        let verse = s.appeler(
            "clore_fil",
            json!({"identifiant": "m", "issue": "Faite.", "reussie": true}),
        );
        assert_eq!(verse["recompense_versee"], recompense - avance);
        assert_eq!(argent(&s), recompense); // l'avance est déduite à la fin
    }
}

// --- Exercer son métier ---------------------------------------------------------------------------------

#[test]
fn une_semaine_de_travail() {
    for (jet, revenu, ennui) in [
        (1, 1400, false),
        (20, 1050, false),
        (45, 700, false),
        (95, 0, false),
        (100, 0, true),
    ] {
        let mut s = partie(1000, Des::truques(&[jet]), "solo");
        let metier = s.univers.parcours["Solo"][0].clone();
        {
            let mut p = s.personnage.borrow_mut();
            p.competences.insert(metier, 60);
            p.pv = 3;
        }
        let r = s.appeler("semaine_de_travail", json!({}));
        assert_eq!(r["revenu"], revenu, "{jet}");
        assert_eq!(r.get("ennui").is_some(), ennui);
        assert!(s.moment.jour == 8 && r["echeances"][0]["cout"] == 350); // la semaine passe : le loyer tombe
        let p = s.personnage.borrow();
        assert!(p.argent == 1000 + revenu - 350 && p.pv == p.pv_max() && p.echeance == 15);
    }
}

#[test]
fn un_precaire_paie_tout_juste_sa_semaine() {
    let mut s = partie(0, Des::truques(&[45]), "ganger");
    let metier = s.univers.parcours["Ganger"][0].clone();
    s.personnage.borrow_mut().competences.insert(metier, 60);
    let r = s.appeler("semaine_de_travail", json!({}));
    assert!(r["revenu"] == 350 && argent(&s) == 0 && !economie::a_la_rue(&s.personnage.borrow()));
}

// --- Les dettes et le lien à charge ---------------------------------------------------------------------

#[test]
fn emprunter_et_rembourser() {
    let mut s = partie(0, Des::avec_graine(1), "solo");
    let r = s.appeler("emprunter", json!({"creancier": "usurier_tanaka", "somme": 2000}));
    assert!(r["echeance_par_semaine"] == 200 && r["total_a_rembourser"] == 2400 && argent(&s) == 2000);
    assert!(
        s.appeler("emprunter", json!({"creancier": "usurier_tanaka", "somme": 300}))
            .get("erreur")
            .is_some()
    );
    assert!(
        erreur(&s.appeler("emprunter", json!({"creancier": "autre", "somme": 5000}))).contains("déjà trop")
    );
    let echeances = passer_les_echeances(&mut s.personnage.borrow_mut(), 8, false); // la dette d'abord, puis le loyer
    let [e] = echeances.as_slice() else {
        panic!("une échéance")
    };
    assert_eq!(e.dettes_payees, [("usurier_tanaka".to_string(), 200, 2200)]);
    assert!(e.payee && argent(&s) == 1450);
    assert_eq!(
        s.appeler("etat", Value::Null)["joueur"]["dettes"],
        json!([{"creancier": "usurier_tanaka", "reste_du": 2200, "par_semaine": 200}])
    );
    s.personnage.borrow_mut().argent = 100; // plus de quoi payer : l'échéance est manquée, et le loyer aussi
    s.moment = Moment::new(14, Periode::Nuit);
    let ligne = s.appeler("avancer_temps", Value::Null)["echeances"][0].clone();
    assert_eq!(ligne["dettes_manquees"][0]["echeances_manquees"], 1);
    assert!(
        ligne["dettes_manquees"][0]["consequence"]
            .as_str()
            .unwrap()
            .contains("menace")
    );
    assert!(ligne["impayee"] == true && argent(&s) == 100);
    assert_eq!(s.personnage.borrow().dettes[0]["reste"], 2200);
    s.personnage.borrow_mut().argent = 50000;
    for jour in (22..22 + 7 * 11).step_by(7) {
        passer_les_echeances(&mut s.personnage.borrow_mut(), jour, false);
    }
    assert!(s.personnage.borrow().dettes.is_empty()); // onze échéances de plus : la dette est éteinte
}

#[test]
fn le_lien_a_charge() {
    let mut s = partie(1000, Des::truques(&[5, 2]), "solo");
    s.personnage.borrow_mut().sm -= 10;
    let r = s.appeler(
        "niveau_de_vie",
        json!({"niveau": "modeste", "lien_a_charge": true}),
    );
    assert_eq!(r["lien_a_charge"], true);
    let r = s.appeler(
        "recuperer_sante_mentale",
        json!({"source": "discussion", "avec_son_lien": true}),
    );
    assert_eq!(r["sm_gagnee"], 5); // 1d6 au lieu de 1d3
    let echeances = passer_les_echeances(&mut s.personnage.borrow_mut(), 8, false);
    let [e] = echeances.as_slice() else {
        panic!("une échéance")
    };
    assert!(e.lien == Some(true) && argent(&s) == 1000 - 200 - 350);
    s.personnage.borrow_mut().argent = 100;
    s.moment = Moment::new(14, Periode::Nuit);
    let ligne = s.appeler("avancer_temps", Value::Null)["echeances"][0].clone();
    assert!(
        ligne["lien_a_charge"].as_str().unwrap().contains("impayé") && !s.personnage.borrow().charge_payee
    );
    s.moment = Moment::new(16, Periode::ApresMidi);
    let r = s.appeler(
        "recuperer_sante_mentale",
        json!({"source": "discussion", "avec_son_lien": true}),
    );
    assert!(erreur(&r).contains("ne le réconforte pas"));
    // avec quelqu'un d'autre : 1d3
    assert_eq!(
        s.appeler("recuperer_sante_mentale", json!({"source": "discussion"}))["sm_gagnee"],
        2
    );
}

// --- Le butin -------------------------------------------------------------------------------------------

#[test]
fn fouiller_et_prendre_par_les_outils() {
    let mut s = partie(0, Des::avec_graine(4), "solo");
    combat_yuki(&mut s, 50);
    assert!(erreur(&s.appeler("fouiller", json!({"cible": "ganger"}))).contains("debout"));
    {
        let g = s.combattant_mut("ganger").unwrap();
        g.fiche.set_etat(Etat::Mort);
        g.fiche.set_pv(0);
        let arme = g.arme.as_ref().unwrap().nom.clone();
        g.munitions.insert(arme, 5);
    }
    // sous le feu : seulement son arme, pour une action mineure
    let r = s.appeler("fouiller", json!({"cible": "ganger"}));
    let objets = r["objets"].as_array().unwrap();
    assert!(
        r["argent_trouve"] == 0
            && objets.len() == 1
            && objets[0].as_str().unwrap().contains("Pistolet léger")
    );
    assert!(objets[0].as_str().unwrap().contains("5 cartouches") && noms(&s).contains("prendre"));
    let pris = s.appeler("prendre", json!({"origine": "ganger", "objet": "Pistolet léger"}));
    assert!(
        s.avec_inventaire(|i| Ok(i.a("Pistolet léger", Some(Famille::Arme))))
            .unwrap()
    );
    assert!(format!("{}{}", pris["prets"], pris["ranges"]).contains("Pistolet léger"));
    assert_eq!(s.joueur().unwrap().munitions.get("Pistolet léger"), Some(&5)); // ramassé tel quel
    s.abandonner_combat();
    let r = s.appeler("fouiller", json!({"cible": "ganger"})); // le combat fini, on fouille pour de bon
    assert!(r["argent_trouve"].as_i64().unwrap() > 0 && argent(&s) == r["argent_trouve"].as_i64().unwrap());
    assert_eq!(r["menace"], "moyenne");
    assert!(erreur(&s.appeler("fouiller", json!({"cible": "ganger"}))).contains("déjà été fouillé"));
    assert!(
        s.appeler("prendre", json!({"origine": "ganger", "objet": "Katana"}))
            .get("erreur")
            .is_some()
    );
    // son arme a déjà été ramassée
    assert!(
        !s.trouvailles["ganger"]
            .iter()
            .any(|o| o["nom"] == "Pistolet léger")
    );
}

#[test]
fn une_cache_par_les_outils_et_un_objet_de_valeur() {
    let mut s = partie(0, Des::avec_graine(2), "solo_force80");
    assert!(erreur(&s.appeler("fouiller", json!({"cible": "cache"}))).contains("taille"));
    let r = s.appeler("fouiller", json!({"cible": "cache", "taille": "moyenne"}));
    assert!(r["argent_trouve"].as_i64().unwrap() > 0 && r["origine"] == "cache_1");
    assert_eq!(argent(&s), r["argent_trouve"].as_i64().unwrap());
    let noms_trouves: Vec<String> = s.trouvailles["cache_1"]
        .iter()
        .map(|o| o["nom"].as_str().unwrap().to_string())
        .collect();
    for nom in noms_trouves {
        assert!(
            s.appeler("prendre", json!({"origine": "cache_1", "objet": nom}))
                .get("erreur")
                .is_none()
        );
    }
    assert!(s.trouvailles["cache_1"].is_empty());
    let univers = &s.univers;
    let valeur = json!({"nom": crate::gains::OBJET_DE_VALEUR, "famille": "objet", "valeur": 100});
    s.avec_inventaire(|i| Ok(crate::gains::prendre(i, univers, valeur.as_object().unwrap()).map(|_| ())?))
        .unwrap();
    let avant = argent(&s);
    assert_eq!(
        s.appeler("vendre", json!({"objet": crate::gains::OBJET_DE_VALEUR}))["prix"],
        100
    );
    assert_eq!(argent(&s), avant + 100);
}

#[test]
fn tout_survit_a_la_sauvegarde() {
    let mut s = partie(1000, Des::avec_graine(1), "solo");
    s.appeler("emprunter", json!({"creancier": "tanaka", "somme": 1000}));
    s.appeler(
        "ouvrir_mission",
        json!({"identifiant": "m", "fil": "Une escorte.", "danger": "simple"}),
    );
    s.appeler(
        "niveau_de_vie",
        json!({"niveau": "modeste", "lien_a_charge": true}),
    );
    let p = s.personnage.borrow();
    let relu = Personnage::depuis_json(&p.vers_json()).unwrap();
    assert_eq!(relu.dettes, p.dettes);
    assert_eq!(
        Value::Object(relu.missions.clone()),
        json!({"m": {"recompense": 500, "avance": 0, "danger": "simple"}})
    );
    assert!(relu.lien_a_charge && relu.argent == 2000);
}
