//! Où aller sur la carte de combat (REGLES.md 7.11) : les destinations que l'IA des ennemis choisit, et celles que
//! le menu propose au joueur, chacune en un déplacement.
//!
//! Chaque fonction renvoie une case qu'on peut atteindre d'un seul déplacement, ou `None` s'il n'y en a pas d'utile.
//! Rien ne bouge ici : [`Combat::deplacer`] fait le déplacement. Les combattants sont désignés par leur indice dans
//! le combat ; sans carte, ou pour quelqu'un qui n'y est pas, il n'y a nulle part où aller.

use indexmap::IndexMap;

use crate::combat::Combat;
use crate::equipement::Portee;
use crate::grille::{self, Abri, Case, distance};

/// Un sort à une cible porte comme une arme de portée moyenne (REGLES.md 7.11).
pub const PORTEE_DES_SORTS: Portee = Portee::Moyenne;

/// Les cases où il peut finir un déplacement, avec leur coût ; aucune sans carte ou s'il n'y est pas.
pub fn atteignables(combat: &Combat, qui: usize) -> IndexMap<Case, i32> {
    if combat.position(qui).is_none() {
        return IndexMap::new();
    }
    combat.atteignables(qui).unwrap_or_default()
}

/// Depuis cette case, son arme en main atteindrait la cible : au contact pour la mêlée, à portée et avec une ligne
/// de tir pour une arme à distance.
pub fn peut_toucher_depuis(combat: &Combat, qui: usize, depuis: Case, cible: usize) -> bool {
    let (Some(carte), Some(vers), Some(c)) = (&combat.carte, combat.position(cible), combat.combattant(qui))
    else {
        return false;
    };
    let arme = c.arme_en_main();
    let ecart = distance(depuis, vers);
    if arme.corps_a_corps() {
        return ecart == 1;
    }
    ecart <= grille::portee_en_cases(arme.portee) && carte.abri_entre(depuis, vers) != Abri::Coupe
}

/// Ce qui le protège, sur cette case, des tirs de la menace.
pub fn abri_contre(combat: &Combat, depuis: Case, menace: usize) -> Abri {
    match (&combat.carte, combat.position(menace)) {
        (Some(carte), Some(de)) => carte.abri_entre(de, depuis),
        _ => Abri::Aucun,
    }
}

/// La meilleure case : la plus petite clé, puis la moins chère, puis la plus petite case (comme `min` de la 0.3).
fn la_meilleure(cases: &IndexMap<Case, i32>, cle: impl Fn(Case) -> i32) -> Option<Case> {
    cases
        .iter()
        .min_by_key(|&(&c, &cout)| (cle(c), cout, c))
        .map(|(&c, _)| c)
}

/// Les cases atteignables qui passent le filtre.
fn filtrer(combat: &Combat, qui: usize, garder: impl Fn(Case) -> bool) -> IndexMap<Case, i32> {
    atteignables(combat, qui)
        .into_iter()
        .filter(|&(c, _)| garder(c))
        .collect()
}

/// Une case voisine de la cible, la moins chère à atteindre.
pub fn vers_le_contact(combat: &Combat, qui: usize, cible: usize) -> Option<Case> {
    let vers = combat.position(cible)?;
    la_meilleure(&filtrer(combat, qui, |c| distance(c, vers) == 1), |_| 0)
}

/// La case la plus proche de la cible, si elle est plus proche qu'ici.
pub fn au_plus_pres(combat: &Combat, qui: usize, cible: usize) -> Option<Case> {
    let (vers, ici) = (combat.position(cible)?, combat.position(qui)?);
    let plus_pres = filtrer(combat, qui, |c| distance(c, vers) < distance(ici, vers));
    la_meilleure(&plus_pres, |c| distance(c, vers))
}

/// La case la plus éloignée de la menace, si elle est plus loin qu'ici.
pub fn loin_de(combat: &Combat, qui: usize, menace: usize) -> Option<Case> {
    let (vers, ici) = (combat.position(menace)?, combat.position(qui)?);
    let plus_loin = filtrer(combat, qui, |c| distance(c, vers) > distance(ici, vers));
    la_meilleure(&plus_loin, |c| -distance(c, vers))
}

/// Une case à couvert des tirs de la menace (le couvert le plus fort, puis la moins chère). `garder` : une cible
/// qu'il doit encore pouvoir toucher de là (un tireur qui se poste).
pub fn a_couvert_contre(combat: &Combat, qui: usize, menace: usize, garder: Option<usize>) -> Option<Case> {
    let bonnes = filtrer(combat, qui, |c| {
        let abri = abri_contre(combat, c, menace);
        if abri == Abri::Aucun || (abri == Abri::Coupe && garder.is_some()) {
            return false;
        }
        garder.is_none_or(|g| peut_toucher_depuis(combat, qui, c, g))
    });
    la_meilleure(&bonnes, |c| -i32::from(abri_contre(combat, c, menace).valeur()))
}

/// Une case d'où il pourra tirer sur la cible : à couvert d'elle si possible, la moins chère sinon.
pub fn position_de_tir(combat: &Combat, qui: usize, cible: usize) -> Option<Case> {
    let bonnes = filtrer(combat, qui, |c| peut_toucher_depuis(combat, qui, c, cible));
    la_meilleure(&bonnes, |c| -i32::from(abri_contre(combat, c, cible).valeur()))
}

/// La case la plus proche du bord de la carte (par là, on quitte le combat), si elle l'en rapproche.
pub fn vers_le_bord(combat: &Combat, qui: usize) -> Option<Case> {
    let bord = combat.carte.as_ref()?.cases_du_bord();
    if bord.is_empty() {
        return None;
    }
    let reste = |c: Case| bord.iter().map(|&b| distance(c, b)).min().unwrap_or(0);
    let ici = combat.position(qui)?;
    let plus_pres = filtrer(combat, qui, |c| reste(c) < reste(ici));
    la_meilleure(&plus_pres, reste)
}

/// Une case à côté de l'allié, ou au plus près de lui.
pub fn rejoindre(combat: &Combat, qui: usize, allie: usize) -> Option<Case> {
    vers_le_contact(combat, qui, allie).or_else(|| au_plus_pres(combat, qui, allie))
}
