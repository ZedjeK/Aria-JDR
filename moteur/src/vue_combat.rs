//! Ce que la page dessine d'un combat sur la carte (REGLES.md 7.11) : les cases, les obstacles, les combattants et
//! ce que le joueur peut faire, en données simples (colonnes et lignes de la carte, textes déjà rédigés).
//!
//! Les PV des ennemis n'y figurent que si le joueur a demandé à les voir (réglage « PV exacts ») : sinon, leur seul
//! état, comme dans l'écran en mots. Rien ici ne décide : le menu reste la seule façon d'agir, la carte le montre.

use serde_json::{Value, json};

use crate::combat::{Combat, Combattant, Moral, TypeAction};
use crate::combat_auto::cote;
use crate::deplacements;
use crate::grille::{Case, Terrain, colonne_ligne};

/// Le titre du sous-menu dont la carte numérote les destinations.
pub const MENU_DES_DESTINATIONS: &str = "Où vas-tu ?";

/// Le nom d'un terrain pour la page.
pub fn terrain_vu(terrain: Terrain) -> &'static str {
    match terrain {
        Terrain::Bas => "bas",
        Terrain::Blinde => "blinde",
        Terrain::Plein => "plein",
        Terrain::Difficile => "difficile",
    }
}

/// L'état d'un combattant, tel qu'on le voit : sans chiffres (celui de l'écran du combat, `combat_joueur` de la 0.3).
pub fn etat_visible(combattant: &Combattant) -> &'static str {
    let fiche = &combattant.fiche;
    match combattant.moral {
        Moral::Rendu => return "rendu",
        Moral::Parti => return "parti",
        _ => {}
    }
    if !combattant.conscient() {
        return "à terre";
    }
    if combattant.moral == Moral::EnFuite {
        return "en fuite";
    }
    if fiche.blessure_grave() {
        return "gravement blessé";
    }
    if fiche.pv() < fiche.pv_max_base() {
        "blessé"
    } else {
        "indemne"
    }
}

fn camp(combattant: &Combattant, indice: usize, joueur: Option<usize>) -> &'static str {
    if joueur == Some(indice) {
        return "joueur";
    }
    if cote(combattant) == Some("joueurs") {
        "allie"
    } else {
        "ennemi"
    }
}

fn pv(combattant: &Combattant, camp: &str, pv_exacts: bool) -> Option<String> {
    if camp == "ennemi" && !pv_exacts {
        return None;
    }
    Some(format!("{}/{}", combattant.fiche.pv(), combattant.fiche.pv_max()))
}

fn peut_bouger(combat: &Combat, joueur: usize) -> bool {
    combat.au_tour_de() == Some(joueur)
        && combat
            .combattant(joueur)
            .is_some_and(|j| !j.a_vise && j.budget.restants(TypeAction::Deplacement) > 0)
}

fn point(c: Case) -> [i32; 2] {
    let (colonne, ligne) = colonne_ligne(c);
    [colonne, ligne]
}

/// Le combat tel que la page le dessine ; `None` s'il n'y a pas de carte. `joueur` : l'indice du personnage du
/// joueur. `destinations` : celles du menu « Où vas-tu ? » qui attend la réponse du joueur, dans l'ordre du menu (la
/// première porte le numéro 1). L'objet JSON est celui de la 0.3, clé pour clé.
pub fn vue(
    combat: Option<&Combat>,
    joueur: Option<usize>,
    pv_exacts: bool,
    destinations: &[(String, Case)],
) -> Option<Value> {
    let combat = combat?;
    let carte = combat.carte.as_ref()?;
    let mut combattants = Vec::new();
    for &i in &combat.ordre {
        let Some(c) = combat.combattant(i) else {
            continue;
        };
        let Some(position) = combat.position(i) else {
            continue;
        };
        if cote(c).is_none() {
            continue;
        }
        let camp = camp(c, i, joueur);
        let (colonne, ligne) = colonne_ligne(position);
        combattants.push(json!({
            "nom": c.nom(),
            "camp": camp,
            "colonne": colonne,
            "ligne": ligne,
            "etat": etat_visible(c),
            "pv": pv(c, camp, pv_exacts),
            "debout": c.conscient() && !c.hors_combat(),
            "actif": combat.au_tour_de() == Some(i),
        }));
    }
    let mut atteignables: Vec<[i32; 2]> = Vec::new();
    if let Some(j) = joueur
        && let Some(ici) = combat.position(j)
        && peut_bouger(combat, j)
    {
        atteignables = deplacements::atteignables(combat, j)
            .into_keys()
            .filter(|&c| c != ici)
            .map(point)
            .collect();
        atteignables.sort();
    }
    let mut terrain: Vec<(i32, i32, &str)> = carte
        .terrain
        .iter()
        .map(|(&c, &t)| {
            let [colonne, ligne] = point(c);
            (colonne, ligne, terrain_vu(t))
        })
        .collect();
    terrain.sort();
    let terrain: Vec<Value> = terrain
        .into_iter()
        .map(|(colonne, ligne, nom)| json!([colonne, ligne, nom]))
        .collect();
    let destinations: Vec<Value> = destinations
        .iter()
        .enumerate()
        .map(|(i, (libelle, vers))| {
            let [colonne, ligne] = point(*vers);
            json!({"numero": i + 1, "libelle": libelle, "colonne": colonne, "ligne": ligne})
        })
        .collect();
    Some(json!({
        "lieu": carte.lieu,
        "decor": combat.decor.valeur(),
        "round": combat.round,
        "largeur": carte.largeur,
        "hauteur": carte.hauteur,
        "terrain": terrain,
        "combattants": combattants,
        "atteignables": atteignables,
        "menu": if destinations.is_empty() { None } else { Some(MENU_DES_DESTINATIONS) },
        "destinations": destinations,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::carte_combat;
    use crate::combat::{Decor, OptionsCombat, Pion};
    use crate::combat_auto::tests::{ganger, kaito};
    use crate::des::Des;
    use crate::grille::case;
    use crate::personnage::Etat;

    /// Kaito contre un ganger sur une ruelle nue, Kaito joue le premier : Kaito en (2, 5), le ganger en (9, 5).
    fn partie_sur_carte() -> Combat {
        let combattants = vec![kaito(), ganger()];
        let pions: Vec<Pion> = combattants
            .iter()
            .enumerate()
            .map(|(i, c)| Pion::nouveau(i, c.nom()))
            .collect();
        let mut des = Des::avec_graine(7);
        let mut carte = carte_combat::ouvrir(
            "ruelle",
            Decor::Encombre,
            &mut des,
            &pions[..1],
            &pions[1..],
            false,
        )
        .unwrap();
        carte.terrain.clear();
        carte.positions.insert(pions[0].clone(), case(2, 5));
        carte.positions.insert(pions[1].clone(), case(9, 5));
        let options = OptionsCombat {
            tour_par_tour: true,
            carte: Some(carte),
            ..OptionsCombat::default()
        };
        Combat::nouveau(Des::truques(&[]), combattants, options)
    }

    fn vue_de(c: &Combat, pv_exacts: bool) -> Value {
        vue(Some(c), Some(0), pv_exacts, &[]).unwrap()
    }

    fn par_nom(v: &Value, nom: &str) -> Value {
        v["combattants"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["nom"] == nom)
            .unwrap()
            .clone()
    }

    #[test]
    fn sans_carte_pas_de_vue() {
        assert_eq!(vue(None, None, false, &[]), None);
        let mut c = partie_sur_carte();
        c.carte = None;
        assert_eq!(vue(Some(&c), Some(0), false, &[]), None);
    }

    #[test]
    fn la_vue_place_chaque_combattant_par_colonne_et_ligne() {
        let c = partie_sur_carte();
        let v = vue_de(&c, false);
        assert_eq!(
            (&v["lieu"], &v["decor"], &v["round"]),
            (&json!("ruelle"), &json!("encombré"), &json!(1))
        );
        let carte = c.carte.as_ref().unwrap();
        assert_eq!(
            (&v["largeur"], &v["hauteur"]),
            (&json!(carte.largeur), &json!(carte.hauteur))
        );
        let (kaito, ganger) = (par_nom(&v, "Kaito"), par_nom(&v, "Ganger"));
        assert_eq!(
            (&kaito["camp"], &kaito["colonne"], &kaito["ligne"]),
            (&json!("joueur"), &json!(2), &json!(5))
        );
        assert_eq!(
            (&ganger["camp"], &ganger["colonne"], &ganger["ligne"]),
            (&json!("ennemi"), &json!(9), &json!(5))
        );
        assert!(kaito["debout"] == true && ganger["etat"] == "indemne");
    }

    #[test]
    fn les_pv_des_ennemis_seulement_si_le_joueur_les_demande() {
        let c = partie_sur_carte();
        let (cache, vus) = (vue_de(&c, false), vue_de(&c, true));
        let fiche = &c.combattants[1].fiche;
        assert!(par_nom(&cache, "Ganger")["pv"].is_null());
        assert_eq!(
            par_nom(&vus, "Ganger")["pv"],
            format!("{}/{}", fiche.pv(), fiche.pv_max())
        );
        let joueur = &c.combattants[0].fiche;
        assert_eq!(
            par_nom(&cache, "Kaito")["pv"],
            format!("{}/{}", joueur.pv(), joueur.pv_max())
        );
    }

    #[test]
    fn le_terrain_donne_le_type_de_chaque_obstacle() {
        let mut c = partie_sur_carte();
        let carte = c.carte.as_mut().unwrap();
        carte.terrain.insert(case(5, 5), Terrain::Bas);
        carte.terrain.insert(case(5, 6), Terrain::Plein);
        carte.terrain.insert(case(6, 2), Terrain::Difficile);
        assert_eq!(
            vue_de(&c, false)["terrain"],
            json!([[5, 5, "bas"], [5, 6, "plein"], [6, 2, "difficile"]])
        );
    }

    #[test]
    fn a_son_tour_le_joueur_voit_ou_il_peut_aller() {
        let c = partie_sur_carte();
        assert_eq!(c.au_tour_de(), Some(0));
        let v = vue_de(&c, false);
        let atteignables = v["atteignables"].as_array().unwrap();
        assert!(atteignables.contains(&json!([3, 5])) && atteignables.contains(&json!([8, 5])));
        assert!(!atteignables.contains(&json!([2, 5])));
        assert!(!atteignables.contains(&json!([9, 5]))); // la case de l'ennemi
    }

    #[test]
    fn apres_avoir_vise_plus_de_cases_atteignables() {
        let mut c = partie_sur_carte();
        c.combattants[0].a_vise = true;
        assert_eq!(vue_de(&c, false)["atteignables"], json!([]));
    }

    #[test]
    fn hors_de_son_tour_pas_de_cases_atteignables() {
        let mut c = partie_sur_carte();
        c.actif = c.ordre.iter().position(|&i| i == 1);
        assert_eq!(vue_de(&c, false)["atteignables"], json!([]));
    }

    #[test]
    fn le_menu_ou_vas_tu_numerote_ses_destinations_sur_la_carte() {
        let c = partie_sur_carte();
        let sans = vue_de(&c, false);
        assert!(sans["menu"].is_null() && sans["destinations"] == json!([]));
        let destinations = [
            ("Aller au contact de Ganger".to_string(), case(8, 5)),
            ("S'éloigner de Ganger".to_string(), case(0, 5)),
        ];
        let v = vue(Some(&c), Some(0), false, &destinations).unwrap();
        assert_eq!(v["menu"], MENU_DES_DESTINATIONS);
        assert_eq!(
            v["destinations"],
            json!([
                {"numero": 1, "libelle": "Aller au contact de Ganger", "colonne": 8, "ligne": 5},
                {"numero": 2, "libelle": "S'éloigner de Ganger", "colonne": 0, "ligne": 5},
            ])
        );
    }

    #[test]
    fn l_objet_garde_l_ordre_des_cles_de_la_0_3() {
        let v = vue_de(&partie_sur_carte(), false);
        let cles: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(
            cles,
            [
                "lieu",
                "decor",
                "round",
                "largeur",
                "hauteur",
                "terrain",
                "combattants",
                "atteignables",
                "menu",
                "destinations"
            ]
        );
        let combattant: Vec<&str> = v["combattants"][0]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            combattant,
            ["nom", "camp", "colonne", "ligne", "etat", "pv", "debout", "actif"]
        );
    }

    #[test]
    fn l_etat_visible_se_dit_sans_chiffres() {
        let mut g = ganger();
        assert_eq!(etat_visible(&g), "indemne");
        g.fiche.set_pv(6);
        assert_eq!(etat_visible(&g), "blessé");
        g.fiche.set_blessure_grave(true);
        assert_eq!(etat_visible(&g), "gravement blessé");
        g.moral = Moral::EnFuite;
        assert_eq!(etat_visible(&g), "en fuite");
        g.fiche.set_etat(Etat::Inconscient);
        assert_eq!(etat_visible(&g), "à terre");
        g.moral = Moral::Rendu;
        assert_eq!(etat_visible(&g), "rendu");
        g.moral = Moral::Parti;
        assert_eq!(etat_visible(&g), "parti");
    }
}
