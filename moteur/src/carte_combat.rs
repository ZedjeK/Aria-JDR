//! Le générateur des cartes de combat (REGLES.md 7.11) : six gabarits de lieu, la densité d'obstacles selon le
//! décor, et le placement des deux camps à l'ouverture.
//!
//! Le MJ choisit seulement le gabarit et le décor, dans des listes fermées ; le code dessine la carte et place tout
//! le monde. Tout est tiré avec les dés de la session : la même graine donne la même carte. Une carte où les deux
//! camps ne peuvent pas se rejoindre, ou où ils ne tiennent pas, est retirée.
//!
//! La carte range ses combattants sous une clé `K` (dans le combat, leur [`crate::combat::Pion`]).

use std::fmt;
use std::hash::Hash;

use indexmap::IndexMap;
use thiserror::Error;

use crate::combat::Decor;
use crate::des::Des;
use crate::grille::{Carte, Case, Terrain, case, colonne_ligne, distance};

pub const RUELLE: &str = "ruelle";
pub const ENTREPOT: &str = "entrepôt";
pub const BAR: &str = "bar";
pub const TOIT: &str = "toit";
pub const PARKING: &str = "parking";
pub const COULOIR: &str = "couloir";
pub const LIEUX: [&str; 6] = [RUELLE, ENTREPOT, BAR, TOIT, PARKING, COULOIR];
pub const LIEU_PAR_DEFAUT: &str = RUELLE;

/// Entre les deux camps, au moins (REGLES.md 7.11).
pub const ECART_DE_DEPART: i32 = 12;
/// Le camp qui surprend commence plus près.
pub const ECART_EMBUSCADE: i32 = 6;
/// Couloir, bar.
pub const ECART_EXIGU: i32 = 8;
/// En fortifié, un obstacle sur trois est blindé.
pub const PART_BLINDEE: usize = 3;
pub const ESSAIS: usize = 30;
pub const JOUEURS: &str = "joueurs";
pub const ENNEMIS: &str = "ennemis";

/// La part des cases libres couvertes d'obstacles, selon le décor.
pub fn densite(decor: Decor) -> f64 {
    match decor {
        Decor::Degage => 0.015,
        Decor::Encombre => 0.07,
        Decor::Fortifie => 0.09,
    }
}

/// Ce que le générateur refuse ; le message est celui de la 0.3 (`ValueError`).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct CarteImpossible(pub String);

fn entre(des: &mut Des, mini: i32, maxi: i32) -> i32 {
    // Le nombre de faces est positif pour tous les gabarits.
    let faces = u32::try_from(maxi - mini + 1).unwrap_or(1);
    mini + des.lancer(faces) as i32 - 1
}

/// Un gabarit de lieu : ses dimensions possibles, et s'il est exigu (les camps y commencent plus près).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gabarit {
    pub nom: &'static str,
    pub largeur: (i32, i32),
    pub hauteur: (i32, i32),
    pub exigu: bool,
}

/// Les six gabarits, dans l'ordre de [`LIEUX`].
pub const GABARITS: [Gabarit; 6] = [
    Gabarit {
        nom: RUELLE,
        largeur: (26, 34),
        hauteur: (9, 11),
        exigu: false,
    },
    Gabarit {
        nom: ENTREPOT,
        largeur: (24, 30),
        hauteur: (16, 20),
        exigu: false,
    },
    Gabarit {
        nom: BAR,
        largeur: (16, 20),
        hauteur: (11, 13),
        exigu: true,
    },
    Gabarit {
        nom: TOIT,
        largeur: (20, 28),
        hauteur: (14, 18),
        exigu: false,
    },
    Gabarit {
        nom: PARKING,
        largeur: (30, 36),
        hauteur: (18, 22),
        exigu: false,
    },
    Gabarit {
        nom: COULOIR,
        largeur: (24, 30),
        hauteur: (5, 6),
        exigu: true,
    },
];

/// Le gabarit d'un lieu ; aucun pour un lieu inconnu.
pub fn gabarit(lieu: &str) -> Option<&'static Gabarit> {
    GABARITS.iter().find(|g| g.nom == lieu)
}

fn lieu_inconnu(lieu: &str) -> CarteImpossible {
    CarteImpossible(format!(
        "Lieu inconnu : {lieu}. Lieux possibles : {}.",
        LIEUX.join(", ")
    ))
}

fn mur<K>(carte: &mut Carte<K>, colonnes: &[i32], rangs: impl IntoIterator<Item = i32>, terrain: Terrain) {
    for rang in rangs {
        for &colonne in colonnes {
            let c = case(colonne, rang);
            if carte.dans(c) {
                carte.terrain.insert(c, terrain);
            }
        }
    }
}

fn ouvrir_cases<K>(carte: &mut Carte<K>, colonnes: &[i32], rangs: &[i32]) {
    for &rang in rangs {
        for &colonne in colonnes {
            carte.terrain.shift_remove(&case(colonne, rang));
        }
    }
}

fn haut_ou_bas(des: &mut Des, haut: i32, bas: i32) -> i32 {
    if des.lancer(2) == 1 { haut } else { bas }
}

/// Deux façades de part et d'autre, quelques renfoncements de porte, des bennes et des poubelles.
fn ruelle<K>(carte: &mut Carte<K>, des: &mut Des) {
    let (largeur, hauteur) = (carte.largeur, carte.hauteur);
    let toutes: Vec<i32> = (0..largeur).collect();
    mur(carte, &toutes, [0, hauteur - 1], Terrain::Plein);
    for _ in 0..entre(des, 2, 4) {
        // des portes en retrait
        let colonne = entre(des, 3, largeur - 4);
        let rang = haut_ou_bas(des, 0, hauteur - 1);
        ouvrir_cases(carte, &[colonne], &[rang]);
    }
    for _ in 0..entre(des, 2, 3) {
        // des bennes contre un mur
        let colonne = entre(des, 4, largeur - 6);
        let rang = haut_ou_bas(des, 1, hauteur - 2);
        mur(carte, &[colonne, colonne + 1], [rang], Terrain::Bas);
    }
}

/// Quatre murs percés de portes, des rangées de rayonnages, des caisses.
fn entrepot<K>(carte: &mut Carte<K>, _des: &mut Des) {
    let (largeur, hauteur) = (carte.largeur, carte.hauteur);
    let toutes: Vec<i32> = (0..largeur).collect();
    mur(carte, &toutes, [0, hauteur - 1], Terrain::Plein);
    mur(carte, &[0, largeur - 1], 0..hauteur, Terrain::Plein);
    let milieu = hauteur.div_euclid(2);
    ouvrir_cases(carte, &[0, largeur - 1], &[milieu - 1, milieu, milieu + 1]);
    for colonne in (6..largeur - 6).step_by(5) {
        // des rayonnages, avec une allée au milieu
        let rangs: Vec<i32> = (3..hauteur - 3).filter(|r| (r - milieu).abs() > 1).collect();
        mur(carte, &[colonne], rangs, Terrain::Plein);
    }
}

/// Une salle fermée, un comptoir, des tables.
fn bar<K>(carte: &mut Carte<K>, des: &mut Des) {
    let (largeur, hauteur) = (carte.largeur, carte.hauteur);
    let toutes: Vec<i32> = (0..largeur).collect();
    mur(carte, &toutes, [0, hauteur - 1], Terrain::Plein);
    mur(carte, &[0, largeur - 1], 0..hauteur, Terrain::Plein);
    let milieu = hauteur.div_euclid(2);
    ouvrir_cases(carte, &[0, largeur - 1], &[milieu]);
    let demi = largeur.div_euclid(2);
    let colonne = entre(des, demi - 2, demi + 2);
    mur(carte, &[colonne], 2..hauteur.div_euclid(2), Terrain::Bas); // le comptoir
    for _ in 0..entre(des, 3, 5) {
        let colonne = entre(des, 3, largeur - 4);
        let rang = entre(des, 2, hauteur - 3);
        mur(carte, &[colonne], [rang], Terrain::Bas);
    }
}

/// Pas de murs : des blocs de climatisation, des cheminées, une cage d'escalier.
fn toit<K>(carte: &mut Carte<K>, des: &mut Des) {
    let (largeur, hauteur) = (carte.largeur, carte.hauteur);
    for _ in 0..entre(des, 3, 5) {
        let colonne = entre(des, 3, largeur - 5);
        let rang = entre(des, 2, hauteur - 4);
        mur(carte, &[colonne, colonne + 1], [rang, rang + 1], Terrain::Bas);
    }
    for _ in 0..entre(des, 2, 4) {
        let colonne = entre(des, 3, largeur - 4);
        let rang = entre(des, 2, hauteur - 3);
        mur(carte, &[colonne], [rang], Terrain::Plein);
    }
    let colonne = entre(des, largeur.div_euclid(3), (2 * largeur).div_euclid(3));
    let rang = entre(des, 2, hauteur - 5);
    mur(
        carte,
        &[colonne, colonne + 1, colonne + 2],
        [rang, rang + 1, rang + 2],
        Terrain::Plein,
    );
}

/// Un grand espace ouvert, des piliers réguliers, des voitures garées.
fn parking<K>(carte: &mut Carte<K>, des: &mut Des) {
    let (largeur, hauteur) = (carte.largeur, carte.hauteur);
    for colonne in (5..largeur - 3).step_by(7) {
        for rang in (3..hauteur - 2).step_by(6) {
            mur(carte, &[colonne], [rang], Terrain::Plein);
        }
    }
    for _ in 0..entre(des, 5, 9) {
        let colonne = entre(des, 4, largeur - 6);
        let rang = entre(des, 1, hauteur - 2);
        mur(carte, &[colonne, colonne + 1], [rang], Terrain::Bas);
    }
}

/// Un couloir étroit entre deux murs, des portes, quelques renfoncements.
fn couloir<K>(carte: &mut Carte<K>, des: &mut Des) {
    let (largeur, hauteur) = (carte.largeur, carte.hauteur);
    let toutes: Vec<i32> = (0..largeur).collect();
    mur(carte, &toutes, [0, hauteur - 1], Terrain::Plein);
    for _ in 0..entre(des, 2, 3) {
        let colonne = entre(des, 4, largeur - 5);
        let rang = haut_ou_bas(des, 0, hauteur - 1);
        ouvrir_cases(carte, &[colonne], &[rang]);
    }
}

/// Les murs et le mobilier propres au lieu, avant les obstacles du décor.
fn structure<K>(lieu: &str, carte: &mut Carte<K>, des: &mut Des) {
    match lieu {
        RUELLE => ruelle(carte, des),
        ENTREPOT => entrepot(carte, des),
        BAR => bar(carte, des),
        TOIT => toit(carte, des),
        PARKING => parking(carte, des),
        COULOIR => couloir(carte, des),
        _ => {}
    }
}

/// La distance entre les deux camps à l'ouverture (REGLES.md 7.11) ; un lieu inconnu compte comme un lieu ouvert.
pub fn ecart_de_depart(lieu: &str, embuscade: bool) -> i32 {
    if embuscade {
        return ECART_EMBUSCADE;
    }
    if gabarit(lieu).is_some_and(|g| g.exigu) {
        ECART_EXIGU
    } else {
        ECART_DE_DEPART
    }
}

/// Les obstacles du décor sur les cases encore libres : caisses, épaves, barricades ; et un peu de terrain difficile.
fn habiller<K>(carte: &mut Carte<K>, decor: Decor, des: &mut Des) {
    let mut libres: Vec<Case> = carte
        .cases()
        .into_iter()
        .filter(|&c| {
            let colonne = colonne_ligne(c).0;
            carte.praticable(c) && 1 <= colonne && colonne < carte.largeur - 1
        })
        .collect();
    // `round` de Python : au pair ; le nombre de cases d'une carte tient largement dans un f64.
    let nombre = (libres.len() as f64 * densite(decor)).round_ties_even() as usize;
    for i in 0..nombre {
        if libres.is_empty() {
            break;
        }
        let tirage = des.lancer(u32::try_from(libres.len()).unwrap_or(u32::MAX)) as usize;
        let c = libres.remove(tirage - 1);
        let blinde = decor == Decor::Fortifie && i % PART_BLINDEE == 0;
        carte
            .terrain
            .insert(c, if blinde { Terrain::Blinde } else { Terrain::Bas });
    }
    for _ in 0..des.lancer(3) - 1 {
        // 0 à 2 flaques de terrain difficile
        if libres.is_empty() {
            break;
        }
        let tirage = des.lancer(u32::try_from(libres.len()).unwrap_or(u32::MAX)) as usize;
        let Some(&centre) = libres.get(tirage - 1) else {
            break;
        };
        let flaque =
            std::iter::once(centre).chain(libres.iter().copied().filter(|&v| distance(v, centre) == 1));
        for c in flaque {
            if !carte.terrain.contains_key(&c) {
                carte.terrain.insert(c, Terrain::Difficile);
            }
        }
    }
}

/// Une carte vide de combattants : le lieu, puis les obstacles du décor.
pub fn dessiner<K>(lieu: &str, decor: Decor, des: &mut Des) -> Result<Carte<K>, CarteImpossible> {
    let gabarit = gabarit(lieu).ok_or_else(|| lieu_inconnu(lieu))?;
    let largeur = entre(des, gabarit.largeur.0, gabarit.largeur.1);
    let hauteur = entre(des, gabarit.hauteur.0, gabarit.hauteur.1);
    let mut carte = Carte::nouvelle(largeur, hauteur, IndexMap::new());
    carte.lieu = lieu.to_string();
    carte.bords = IndexMap::from([(JOUEURS.to_string(), 0), (ENNEMIS.to_string(), largeur - 1)]);
    structure(lieu, &mut carte, des);
    habiller(&mut carte, decor, des);
    Ok(carte)
}

/// Pose les combattants d'un côté, près de son bord, en évitant de les coller ; ceux d'en face (`loin_de`) restent
/// à `ecart` cases au moins. Faux si la place manque.
fn du_cote<K: Clone + Eq + Hash + fmt::Display>(
    carte: &mut Carte<K>,
    cote: &str,
    combattants: &[K],
    des: &mut Des,
    loin_de: &[Case],
    ecart: i32,
) -> bool {
    let bord = carte.bords.get(cote).copied().unwrap_or(0);
    let milieu = carte.hauteur.div_euclid(2);
    let mut libres = carte.libres();
    let proche = |c: Case| loin_de.iter().map(|&x| distance(c, x)).min().unwrap_or(0);
    if loin_de.is_empty() {
        // Les clés sont tirées une fois par case, dans l'ordre de la liste, comme `list.sort(key=...)`.
        let mut cles: Vec<((i32, i32, u32), Case)> = libres
            .iter()
            .map(|&c| {
                let (colonne, rang) = colonne_ligne(c);
                (((colonne - bord).abs(), (rang - milieu).abs(), des.lancer(6)), c)
            })
            .collect();
        cles.sort_by_key(|(cle, _)| *cle);
        libres = cles.into_iter().map(|(_, c)| c).collect();
    } else {
        libres.retain(|&c| proche(c) >= ecart);
        // au plus près de l'écart voulu, pour que le combat s'engage vite
        libres.sort_by_key(|&c| (proche(c), (colonne_ligne(c).1 - milieu).abs()));
    }
    let mut poses: Vec<Case> = Vec::new();
    for combattant in combattants {
        let place = libres
            .iter()
            .copied()
            .find(|&c| poses.iter().all(|&p| distance(c, p) >= 2))
            .or_else(|| libres.iter().copied().find(|c| !poses.contains(c)));
        let Some(place) = place else {
            return false;
        };
        if carte.placer(combattant, place).is_err() {
            return false;
        }
        poses.push(place);
        libres.retain(|&c| c != place);
    }
    true
}

/// La carte d'un combat qui commence : dessinée, les deux camps posés à leur distance de départ, et reliés à pied.
/// `joueurs` : le joueur et ses alliés ; `ennemis` : ceux d'en face.
pub fn ouvrir<K: Clone + Eq + Hash + fmt::Display>(
    lieu: &str,
    decor: Decor,
    des: &mut Des,
    joueurs: &[K],
    ennemis: &[K],
    embuscade: bool,
) -> Result<Carte<K>, CarteImpossible> {
    if gabarit(lieu).is_none() {
        return Err(lieu_inconnu(lieu));
    }
    let ecart = ecart_de_depart(lieu, embuscade);
    for _ in 0..ESSAIS {
        let mut carte = dessiner(lieu, decor, des)?;
        if !du_cote(&mut carte, JOUEURS, joueurs, des, &[], 0) {
            continue;
        }
        let cote_joueurs: Vec<Case> = joueurs
            .iter()
            .filter_map(|j| carte.positions.get(j).copied())
            .collect();
        if !du_cote(&mut carte, ENNEMIS, ennemis, des, &cote_joueurs, ecart) {
            continue;
        }
        let relies = joueurs.first().is_none_or(|j| {
            ennemis
                .iter()
                .all(|e| match (carte.positions.get(j), carte.positions.get(e)) {
                    (Some(&a), Some(&b)) => carte.relie(a, b),
                    _ => false,
                })
        });
        if relies {
            return Ok(carte);
        }
    }
    Err(CarteImpossible(format!(
        "Impossible de dessiner un {lieu} où les deux camps tiennent et se rejoignent."
    )))
}

/// Un renfort entre par le bord de son côté, sur la case libre la plus proche du milieu de ce bord.
pub fn entrer<K: Clone + Eq + Hash + fmt::Display>(
    carte: &mut Carte<K>,
    combattant: &K,
    cote: &str,
) -> Result<(), CarteImpossible> {
    let (bord, milieu) = (
        carte.bords.get(cote).copied().unwrap_or(0),
        carte.hauteur.div_euclid(2),
    );
    let place = carte.libres().into_iter().min_by_key(|&c| {
        let (colonne, rang) = colonne_ligne(c);
        ((colonne - bord).abs(), (rang - milieu).abs())
    });
    let Some(place) = place else {
        return Err(CarteImpossible("Plus une case libre sur la carte.".to_string()));
    };
    carte
        .placer(combattant, place)
        .map_err(|e| CarteImpossible(e.to_string()))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// Le pion des tests de la 0.3 : un nom.
    type Pion = String;

    fn camps(joueurs: usize, ennemis: usize) -> (Vec<Pion>, Vec<Pion>) {
        (
            (0..joueurs).map(|i| format!("J{i}")).collect(),
            (0..ennemis).map(|i| format!("E{i}")).collect(),
        )
    }

    fn ecart_min(carte: &Carte<Pion>, joueurs: &[Pion], ennemis: &[Pion]) -> i32 {
        joueurs
            .iter()
            .flat_map(|j| ennemis.iter().map(move |e| (j, e)))
            .map(|(j, e)| distance(carte.positions[j], carte.positions[e]))
            .min()
            .unwrap()
    }

    const DECORS: [Decor; 3] = [Decor::Degage, Decor::Encombre, Decor::Fortifie];

    #[test]
    fn six_lieux() {
        assert_eq!(LIEUX, ["ruelle", "entrepôt", "bar", "toit", "parking", "couloir"]);
        let noms: BTreeSet<&str> = GABARITS.iter().map(|g| g.nom).collect();
        assert_eq!(noms, LIEUX.into_iter().collect());
        assert!(LIEUX.contains(&LIEU_PAR_DEFAUT));
    }

    #[test]
    fn chaque_lieu_et_chaque_decor_donnent_une_carte_jouable() {
        for lieu in LIEUX {
            let g = gabarit(lieu).unwrap();
            for decor in DECORS {
                for graine in 0..40 {
                    let (joueurs, ennemis) = camps(2, 3);
                    let carte = ouvrir(
                        lieu,
                        decor,
                        &mut Des::avec_graine(graine),
                        &joueurs,
                        &ennemis,
                        false,
                    )
                    .unwrap();
                    assert!(g.largeur.0 <= carte.largeur && carte.largeur <= g.largeur.1);
                    assert!(g.hauteur.0 <= carte.hauteur && carte.hauteur <= g.hauteur.1);
                    assert_eq!(carte.lieu, lieu);
                    assert!(carte.positions.values().all(|&p| carte.praticable(p)));
                    let cases: BTreeSet<Case> = carte.positions.values().copied().collect();
                    assert_eq!(cases.len(), 5); // une case par combattant
                    assert!(ecart_min(&carte, &joueurs, &ennemis) >= ecart_de_depart(lieu, false));
                    let j0 = carte.positions[&joueurs[0]];
                    assert!(ennemis.iter().all(|e| carte.relie(j0, carte.positions[e])));
                }
            }
        }
    }

    #[test]
    fn les_camps_commencent_a_leur_distance_de_depart() {
        for (lieu, ecart) in [
            ("ruelle", 12),
            ("entrepôt", 12),
            ("toit", 12),
            ("parking", 12),
            ("bar", 8),
            ("couloir", 8),
        ] {
            assert_eq!(ecart_de_depart(lieu, false), ecart);
            let (joueurs, ennemis) = camps(1, 2);
            let carte = ouvrir(
                lieu,
                Decor::Encombre,
                &mut Des::avec_graine(3),
                &joueurs,
                &ennemis,
                false,
            )
            .unwrap();
            assert_eq!(ecart_min(&carte, &joueurs, &ennemis), ecart, "{lieu}");
        }
    }

    #[test]
    fn en_embuscade_le_camp_qui_surprend_commence_a_six_cases() {
        for lieu in LIEUX {
            assert_eq!(ecart_de_depart(lieu, true), 6);
            let (joueurs, ennemis) = camps(1, 2);
            let carte = ouvrir(
                lieu,
                Decor::Encombre,
                &mut Des::avec_graine(5),
                &joueurs,
                &ennemis,
                true,
            )
            .unwrap();
            assert_eq!(ecart_min(&carte, &joueurs, &ennemis), 6, "{lieu}");
        }
    }

    #[test]
    fn les_joueurs_commencent_du_cote_de_leur_bord_et_les_ennemis_en_face() {
        let (joueurs, ennemis) = camps(1, 2);
        let carte = ouvrir(
            "parking",
            Decor::Encombre,
            &mut Des::avec_graine(2),
            &joueurs,
            &ennemis,
            false,
        )
        .unwrap();
        let attendu: IndexMap<String, i32> = IndexMap::from([
            ("joueurs".to_string(), 0),
            ("ennemis".to_string(), carte.largeur - 1),
        ]);
        assert_eq!(carte.bords, attendu);
        let colonnes =
            |qui: &[Pion]| -> Vec<i32> { qui.iter().map(|x| colonne_ligne(carte.positions[x]).0).collect() };
        let max_joueurs = colonnes(&joueurs).into_iter().max().unwrap();
        assert!(max_joueurs < colonnes(&ennemis).into_iter().min().unwrap());
        assert!(max_joueurs <= 3);
    }

    #[test]
    fn la_meme_graine_donne_la_meme_carte() {
        let dessin = |graine: i128| {
            let (joueurs, ennemis) = camps(1, 2);
            let carte = ouvrir(
                "entrepôt",
                Decor::Fortifie,
                &mut Des::avec_graine(graine),
                &joueurs,
                &ennemis,
                false,
            )
            .unwrap();
            let mut terrain: Vec<(Case, Terrain)> = carte.terrain.clone().into_iter().collect();
            terrain.sort_by_key(|(c, _)| *c);
            let mut positions: Vec<Case> = carte.positions.values().copied().collect();
            positions.sort();
            (carte.largeur, carte.hauteur, terrain, positions)
        };
        assert_eq!(dessin(11), dessin(11));
        assert_ne!(dessin(11), dessin(12));
    }

    fn compte(decor: Decor, terrain: Terrain, lieu: &str) -> usize {
        (0..20)
            .map(|graine| {
                let carte: Carte<Pion> = dessiner(lieu, decor, &mut Des::avec_graine(graine)).unwrap();
                carte.terrain.values().filter(|&&t| t == terrain).count()
            })
            .sum()
    }

    #[test]
    fn le_decor_regle_la_densite_d_obstacles() {
        assert!(
            compte(Decor::Degage, Terrain::Bas, "parking") < compte(Decor::Encombre, Terrain::Bas, "parking")
        );
        assert_eq!(compte(Decor::Degage, Terrain::Blinde, "parking"), 0);
        assert_eq!(compte(Decor::Encombre, Terrain::Blinde, "parking"), 0);
        assert!(compte(Decor::Fortifie, Terrain::Blinde, "parking") > 0);
    }

    #[test]
    fn les_lieux_fermes_ont_des_murs() {
        for lieu in ["ruelle", "entrepôt", "bar", "couloir"] {
            let carte: Carte<Pion> = dessiner(lieu, Decor::Degage, &mut Des::avec_graine(1)).unwrap();
            let pleins = carte.terrain.values().filter(|&&t| t == Terrain::Plein).count();
            assert!(pleins >= carte.largeur as usize, "{lieu}");
        }
    }

    #[test]
    fn un_lieu_inconnu_est_refuse() {
        let (joueurs, ennemis) = camps(1, 2);
        let erreur = ouvrir(
            "cathédrale",
            Decor::Encombre,
            &mut Des::avec_graine(1),
            &joueurs,
            &ennemis,
            false,
        )
        .unwrap_err();
        assert!(erreur.0.contains("Lieu inconnu"));
        assert_eq!(
            erreur.0,
            "Lieu inconnu : cathédrale. Lieux possibles : ruelle, entrepôt, bar, toit, parking, couloir."
        );
    }

    #[test]
    fn un_renfort_entre_par_le_bord_de_son_cote() {
        let (joueurs, ennemis) = camps(1, 2);
        let mut carte = ouvrir(
            "ruelle",
            Decor::Encombre,
            &mut Des::avec_graine(4),
            &joueurs,
            &ennemis,
            false,
        )
        .unwrap();
        let (renfort, allie) = ("Renfort".to_string(), "Allié".to_string());
        entrer(&mut carte, &renfort, "ennemis").unwrap();
        entrer(&mut carte, &allie, "joueurs").unwrap();
        assert!(colonne_ligne(carte.positions[&renfort]).0 >= carte.largeur - 3);
        assert!(colonne_ligne(carte.positions[&allie]).0 <= 2);
        assert!(carte.praticable(carte.positions[&renfort]));
    }
}
