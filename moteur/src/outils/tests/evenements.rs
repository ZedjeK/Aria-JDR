//! `test_evenements.py` : ce que le maître d'un quartier et les événements du monde changent au commerce, par les
//! outils du MJ (les tests du module seul sont dans `monde.rs`).

use serde_json::json;

use super::inventaire::riche;
use super::*;
use crate::economie;
use crate::monde::{self as monde_, Echelle, Monde, Reputation};
use crate::noms::essais::petit;

const PLUIE_ACIDE: usize = 5;
const PILLARDS: usize = 10;
const ARMURERIE_BRAQUEE: usize = 31;

/// Fait tomber cet événement de quartier (le matin), là où est le joueur (`tombe` de test_evenements.py).
fn tombe(etat: &mut Monde, numero: usize) {
    let vus = etat.vus.get(&Echelle::Quartier).cloned().unwrap_or_default();
    let restants: Vec<usize> = (0..monde_::table(&etat.genre, Echelle::Quartier).len())
        .filter(|i| !vus.contains(i))
        .collect();
    let rang = restants.iter().position(|i| *i == numero - 1).unwrap() + 1;
    let mut des = Des::truques(&[1, rang as u32]);
    monde_::tirer_evenement(etat, &mut des, Echelle::Quartier, 1).unwrap();
}

fn monde(s: &mut Session) -> &mut Monde {
    s.monde.as_mut().unwrap()
}

fn ajouter_katana(s: &Session) {
    s.avec_inventaire(|i| {
        Ok(i.ajouter("Katana", Famille::Arme, None, Dict::new())
            .map(|_| ())?)
    })
    .unwrap();
}

#[test]
fn acheter_chez_une_corporation_et_pendant_un_evenement() {
    let mut s = riche(5000, Des::avec_graine(1));
    s.monde = Some(petit()); // D : une corporation
    assert_eq!(s.appeler("acheter", json!({"objet": "Katana"}))["prix"], 500); // 200, un palier au-dessus
    tombe(monde(&mut s), ARMURERIE_BRAQUEE);
    assert_eq!(s.appeler("acheter", json!({"objet": "Tonfa"}))["prix"], 500); // 100, deux paliers au-dessus
    monde(&mut s).ici = "A".into(); // chez un gang, sans événement : le prix ordinaire
    assert_eq!(s.appeler("acheter", json!({"objet": "Couteau"}))["prix"], 50);
    monde(&mut s).ici = "D".into();
    tombe(monde(&mut s), PLUIE_ACIDE);
    assert!(erreur(&s.appeler("acheter", json!({"objet": "Couteau"}))).contains("Pluie acide"));
    assert!(erreur(&s.appeler("voir_boutique", json!({"vendeur": "sato"}))).contains("Pluie acide"));
    assert_eq!(s.personnage.borrow().argent, 5000 - 500 - 500 - 50);
}

#[test]
fn les_vendeurs_d_une_faction_hostile_ne_servent_pas() {
    let mut s = riche(1000, Des::avec_graine(1));
    s.monde = Some(petit());
    monde(&mut s)
        .reputation
        .insert("Helix".into(), Reputation::Hostile);
    ajouter_katana(&s);
    for (outil, arguments) in [
        ("acheter", json!({"objet": "Couteau"})),
        ("vendre", json!({"objet": "Katana"})),
        ("payer", json!({"service": "un trajet en taxi"})),
    ] {
        assert!(
            erreur(&s.appeler(outil, arguments)).contains("les vendeurs ne le servent pas"),
            "{outil}"
        );
    }
    // un pot-de-vin passe
    assert_eq!(
        s.appeler("payer", json!({"service": "un pot-de-vin", "palier": 50}))["argent"],
        950
    );
}

#[test]
fn pas_de_receleur_chez_les_autorites_et_des_services_moins_chers_chez_un_syndicat() {
    let mut s = riche(1000, Des::avec_graine(1));
    s.monde = Some(petit());
    monde(&mut s).factions["Helix"].type_ = monde_::AUTORITES.into();
    ajouter_katana(&s);
    assert!(erreur(&s.appeler("vendre", json!({"objet": "Katana"}))).contains("pas de receleur"));
    let r = s.appeler("voir_boutique", json!({"vendeur": "ombre", "marche_noir": true}));
    assert!(erreur(&r).contains("pas de marché noir"));
    assert_eq!(
        s.appeler("vendre", json!({"objet": "Katana", "par_un_contact": true}))["vendu"],
        true
    );
    monde(&mut s).factions["Helix"].type_ = monde_::SYNDICAT.into();
    assert_eq!(
        s.appeler("payer", json!({"service": "un trajet en taxi"}))["prix"],
        10
    );
    assert_eq!(
        s.appeler("payer", json!({"service": "soigner une blessure grave"}))["prix"],
        200
    );
}

#[test]
fn une_cache_videe_par_un_evenement() {
    let mut s = riche(0, Des::avec_graine(1));
    s.monde = Some(petit());
    let r = s.appeler("fouiller", json!({"cible": "cache", "taille": "petite"}));
    assert!(r["argent_trouve"].as_i64().unwrap() > 0);
    tombe(monde(&mut s), PILLARDS);
    let r = s.appeler("fouiller", json!({"cible": "cache", "taille": "petite"}));
    assert!(
        r["vide"] == true && r["objets"] == json!([]) && r["raison"].as_str().unwrap().contains("pillards")
    );
}

/// La part « économie » de `test_un_membre_est_loge_par_son_clan` (la part « monde » est dans `monde.rs`).
#[test]
fn un_membre_est_loge_par_son_clan() {
    let mut s = riche(1000, Des::avec_graine(1));
    {
        let mut p = s.personnage.borrow_mut();
        assert!(
            economie::cout_de_la_semaine(&p, false) == 350 && economie::cout_de_la_semaine(&p, true) == 0
        );
        p.niveau_de_vie = "confortable".into();
        assert_eq!(economie::cout_de_la_semaine(&p, true), 650);
        p.niveau_de_vie = "modeste".into();
    }
    s.monde = Some(petit());
    assert!(!monde_::loge(monde(&mut s)));
    monde(&mut s)
        .reputation
        .insert("Helix".into(), Reputation::Membre);
    assert!(monde_::loge(monde(&mut s)));
    let loge = monde_::loge(monde(&mut s));
    let mut p = s.personnage.borrow_mut();
    let echeances = economie::passer_les_echeances(&mut p, 8, loge);
    let [echeance] = echeances.as_slice() else {
        panic!("une échéance")
    };
    assert!(echeance.cout == 0 && p.argent == 1000 && p.semaine_payee);
}
