//! La carte de la campagne, pour l'afficher : la disposition des quartiers et ce que la page en montre.
//!
//! Le monde (`monde`) est un graphe : des districts, des quartiers qui ont des voisins, des factions qui les tiennent.
//! Il n'a pas de coordonnées. Ce module les calcule, toujours pareil pour la même carte : rien n'est rangé dans la
//! sauvegarde, et une campagne d'avant la carte graphique la reçoit aussi.
//!
//! La page ne montre que ce que le joueur sait déjà par la commande « carte » : qui tient quoi, les chefs, les
//! rivalités, sa réputation, les lieux des quartiers qu'il a visités.

use std::collections::BTreeSet;
use std::f64::consts::PI;

use indexmap::IndexMap;
use serde_json::{Map, Value, json};

use crate::lieux;
use crate::monde::{self, Monde};

/// La carte tient dans un carré de 100 sur 100.
pub const LARGEUR: f64 = 100.0;
pub const MARGE: f64 = 9.0;
pub const ITERATIONS: usize = 120;
/// La place d'un district sur l'anneau des districts, au départ.
pub const RAYON_DU_DISTRICT: f64 = 0.3;

type Point = (f64, f64);

/// Les districts sur un anneau, leurs quartiers en petit cercle autour de leur centre.
fn depart(etat: &Monde) -> IndexMap<String, Point> {
    let n = etat.districts.len() as f64;
    let mut points = IndexMap::new();
    for (i, membres) in etat.districts.values().enumerate() {
        let angle = 2.0 * PI * i as f64 / n - PI / 2.0;
        let centre = if etat.districts.len() == 1 {
            (0.0, 0.0)
        } else {
            (angle.cos(), angle.sin())
        };
        let m = membres.len() as f64;
        for (j, quartier) in membres.iter().enumerate() {
            if membres.len() == 1 {
                points.insert(quartier.clone(), centre);
                continue;
            }
            let a = 2.0 * PI * j as f64 / m - PI / 2.0;
            points.insert(
                quartier.clone(),
                (
                    centre.0 + RAYON_DU_DISTRICT * a.cos(),
                    centre.1 + RAYON_DU_DISTRICT * a.sin(),
                ),
            );
        }
    }
    points
}

/// La norme de (x, y), comme `math.hypot` de Python (vérifié : mêmes dispositions, au dixième près).
fn hypot(x: f64, y: f64) -> f64 {
    x.hypot(y)
}

/// La place de chaque quartier, dans un carré de 100 sur 100 : les voisins proches, les districts groupés.
///
/// Un départ sur anneau, puis une relaxation à forces : les quartiers se repoussent, les voisins s'attirent. Rien
/// n'est tiré au hasard : la même carte donne toujours la même disposition.
pub fn disposition(etat: &Monde) -> IndexMap<String, Point> {
    let mut points = depart(etat);
    let noms: Vec<String> = points.keys().cloned().collect();
    if noms.len() == 1 {
        return noms
            .into_iter()
            .map(|n| (n, (LARGEUR / 2.0, LARGEUR / 2.0)))
            .collect();
    }
    let aretes: BTreeSet<(String, String)> = noms
        .iter()
        .flat_map(|q| {
            etat.quartiers
                .get(q)
                .map(|f| f.voisins.clone())
                .unwrap_or_default()
                .into_iter()
                .map(move |v| if *q <= v { (q.clone(), v) } else { (v, q.clone()) })
        })
        .collect();
    let district_de: IndexMap<&String, String> = noms
        .iter()
        .map(|q| {
            (
                q,
                etat.quartiers
                    .get(q)
                    .map(|f| f.district.clone())
                    .unwrap_or_default(),
            )
        })
        .collect();
    let ideal = 0.5;
    let mut chaleur: f64 = 0.4;
    let place = |points: &IndexMap<String, Point>, q: &String| points.get(q).copied().unwrap_or((0.0, 0.0));
    for _ in 0..ITERATIONS {
        let mut force: IndexMap<&String, [f64; 2]> = noms.iter().map(|q| (q, [0.0, 0.0])).collect();
        for (i, a) in noms.iter().enumerate() {
            for b in noms.iter().skip(i + 1) {
                let (pa, pb) = (place(&points, a), place(&points, b));
                let (dx, dy) = (pa.0 - pb.0, pa.1 - pb.1);
                let d = hypot(dx, dy).max(0.01);
                let mut pousse = ideal * ideal / d;
                // Deux quartiers du même district se repoussent moins : le district reste un groupe.
                if district_de.get(a) == district_de.get(b) {
                    pousse *= 0.6;
                }
                for (q, signe) in [(a, 1.0), (b, -1.0)] {
                    if let Some(f) = force.get_mut(q) {
                        f[0] += signe * dx / d * pousse;
                        f[1] += signe * dy / d * pousse;
                    }
                }
            }
        }
        for (a, b) in &aretes {
            let (pa, pb) = (place(&points, a), place(&points, b));
            let (dx, dy) = (pa.0 - pb.0, pa.1 - pb.1);
            let d = hypot(dx, dy).max(0.01);
            let tire = d * d / ideal;
            for (q, signe) in [(a, -1.0), (b, 1.0)] {
                if let Some(f) = force.get_mut(q) {
                    f[0] += signe * dx / d * tire;
                    f[1] += signe * dy / d * tire;
                }
            }
        }
        for q in &noms {
            let [fx, fy] = force.get(q).copied().unwrap_or([0.0, 0.0]);
            let norme = hypot(fx, fy).max(0.01);
            let pas = norme.min(chaleur);
            if let Some(p) = points.get_mut(q) {
                *p = (p.0 + fx / norme * pas, p.1 + fy / norme * pas);
            }
        }
        chaleur = (chaleur * 0.96).max(0.005);
    }
    dans_le_carre(&points)
}

/// `round(x, 1)` de Python : l'arrondi correct de la valeur exacte, à la décimale près.
fn arrondi_au_dixieme(x: f64) -> f64 {
    format!("{x:.1}").parse().unwrap_or(x)
}

/// Le dessin tient dans le carré, centré, sans être déformé.
fn dans_le_carre(points: &IndexMap<String, Point>) -> IndexMap<String, Point> {
    let xs: Vec<f64> = points.values().map(|p| p.0).collect();
    let ys: Vec<f64> = points.values().map(|p| p.1).collect();
    let min = |v: &[f64]| v.iter().copied().fold(f64::INFINITY, f64::min);
    let max = |v: &[f64]| v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let (largeur, hauteur) = (max(&xs) - min(&xs), max(&ys) - min(&ys));
    let echelle = (LARGEUR - 2.0 * MARGE) / largeur.max(hauteur).max(0.01);
    let decalage_x = (LARGEUR - largeur * echelle) / 2.0 - min(&xs) * echelle;
    let decalage_y = (LARGEUR - hauteur * echelle) / 2.0 - min(&ys) * echelle;
    points
        .iter()
        .map(|(q, (x, y))| {
            (
                q.clone(),
                (
                    arrondi_au_dixieme(x * echelle + decalage_x),
                    arrondi_au_dixieme(y * echelle + decalage_y),
                ),
            )
        })
        .collect()
}

/// Ce que la page affiche de la carte ; `None` : cette campagne n'a pas de monde.
pub fn vue(etat: Option<&Monde>) -> Option<Value> {
    let etat = etat?;
    let places = disposition(etat);
    let visites: BTreeSet<String> = if lieux::actifs(Some(etat)) {
        lieux::lire(etat)
            .map(|l| l.connus.into_iter().collect())
            .unwrap_or_default()
    } else {
        BTreeSet::new()
    };
    let mut quartiers = Map::new();
    for (nom, q) in &etat.quartiers {
        let endroits: Vec<Value> = if visites.contains(nom) {
            lieux::du_quartier(etat, Some(nom), false)
                .iter()
                .map(|l| json!({"nom": l.nom, "type": l.type_lieu, "tenancier": l.tenancier.nom}))
                .collect()
        } else {
            Vec::new()
        };
        let (x, y) = places.get(nom).copied().unwrap_or((0.0, 0.0));
        quartiers.insert(
            nom.clone(),
            json!({
                "district": q.district, "maitre": q.maitre, "controle": q.controle,
                "dispute": monde::dispute(etat, nom), "voisins": q.voisins, "x": x, "y": y,
                "visite": visites.contains(nom), "lieux": endroits,
                // « au Pont », « à la Ruche » : la phrase du joueur est française.
                "pour_y_aller": monde::a(nom),
            }),
        );
    }
    let districts: Vec<Value> = etat
        .districts
        .iter()
        .map(|(d, membres)| json!({"nom": d, "quartiers": membres, "dominant": monde::domine(etat, d)}))
        .collect();
    let mut factions = Map::new();
    for (nom, f) in &etat.factions {
        let tenus = etat.quartiers.values().filter(|q| q.maitre == *nom).count();
        factions.insert(
            nom.clone(),
            json!({
                "type": f.type_, "chef": f.chef, "rivale": f.rivale,
                "reputation": monde::reputation(etat, nom).valeur(), "quartiers": tenus,
            }),
        );
    }
    Some(json!({"ici": etat.ici, "districts": districts, "quartiers": quartiers, "factions": factions}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::des::Des;

    fn distance(places: &IndexMap<String, Point>, a: &str, b: &str) -> f64 {
        let (pa, pb) = (places[a], places[b]);
        (pa.0 - pb.0).hypot(pa.1 - pb.1)
    }

    #[test]
    fn la_disposition_est_la_meme_a_chaque_fois_et_tient_dans_le_carre() {
        for (genre, (bas, haut)) in [("Cyberpunk", (18, 20)), ("Fantasy", (8, 10))] {
            for graine in 1..4 {
                let etat = monde::creer(&mut Des::avec_graine(graine), genre, None).unwrap();
                let places = disposition(&etat);
                assert_eq!(places, disposition(&etat));
                assert!((bas..=haut).contains(&places.len()));
                assert!(etat.quartiers.keys().all(|q| places.contains_key(q)));
                for (x, y) in places.values() {
                    assert!((0.0..=LARGEUR).contains(x) && (0.0..=LARGEUR).contains(y));
                }
            }
        }
    }

    #[test]
    fn les_quartiers_ne_se_chevauchent_pas_et_les_voisins_sont_proches() {
        for genre in ["Cyberpunk", "Fantasy"] {
            let etat = monde::creer(&mut Des::avec_graine(1), genre, None).unwrap();
            let places = disposition(&etat);
            let noms: Vec<&String> = places.keys().collect();
            let mut minimum = f64::INFINITY;
            let (mut voisins, mut autres) = (Vec::new(), Vec::new());
            for (i, a) in noms.iter().enumerate() {
                for b in noms.iter().skip(i + 1) {
                    let d = distance(&places, a, b);
                    minimum = minimum.min(d);
                    if !etat.quartiers[*a].voisins.contains(b) {
                        autres.push(d);
                    }
                }
                for v in &etat.quartiers[*a].voisins {
                    voisins.push(distance(&places, a, v));
                }
            }
            assert!(minimum > 8.0);
            let moyenne = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
            assert!(moyenne(&voisins) * 2.0 < moyenne(&autres));
        }
    }

    #[test]
    fn la_disposition_est_celle_de_python() {
        // Python 3.11 : carte.disposition(monde.creer(Des(g), genre)) pour g = 1 et 2.
        let attendu: Value =
            serde_json::from_str(include_str!("../tests/donnees/carte/disposition.json")).unwrap();
        for (cle, places) in attendu.as_object().unwrap() {
            let (genre, graine) = cle.split_once('-').unwrap();
            let etat = monde::creer(&mut Des::avec_graine(graine.parse().unwrap()), genre, None).unwrap();
            let obtenu = disposition(&etat);
            for (q, p) in places.as_object().unwrap() {
                let (x, y) = obtenu[q.as_str()];
                assert_eq!(
                    (x, y),
                    (p[0].as_f64().unwrap(), p[1].as_f64().unwrap()),
                    "{cle} {q}"
                );
            }
        }
    }

    #[test]
    fn la_vue_dit_qui_tient_quoi_et_ne_change_pas_le_monde() {
        let etat = monde::creer(&mut Des::avec_graine(1), "Cyberpunk", None).unwrap();
        let avant = etat.vers_json();
        let v = vue(Some(&etat)).unwrap();
        assert_eq!(etat.vers_json(), avant);
        assert_eq!(v["ici"], etat.ici);
        let q = &v["quartiers"][etat.ici.as_str()];
        assert!(q.get("x").is_some() && !q["visite"].as_bool().unwrap());
        assert_eq!(q["pour_y_aller"], monde::a(&etat.ici));
        assert!(vue(None).is_none());
    }

    #[test]
    fn la_vue_est_celle_de_python() {
        // Python 3.11 : carte.vue(monde.creer(Des(3), "Fantasy")).
        let attendu: Value =
            serde_json::from_str(include_str!("../tests/donnees/carte/vue-fantasy-3.json")).unwrap();
        let etat = monde::creer(&mut Des::avec_graine(3), "Fantasy", None).unwrap();
        assert_eq!(vue(Some(&etat)).unwrap(), attendu);
    }
}
