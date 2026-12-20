//! La reprise d'un combat à pied interrompu (REGLES.md 7.8, #111) : ce que la sauvegarde garde du combat, et
//! comment le rouvrir.
//!
//! Le combat se garde tel qu'il est au début d'un tour du joueur (ou à son ouverture) : aucune action n'y est à
//! moitié jouée. Le joueur n'y est qu'un repère : sa fiche est celle de la session, rattachée à la reprise. Les dés
//! ne se gardent pas : la reprise prend ceux de la session. Un combat avec un drone ou un opérateur (du combat
//! classique) ne se garde pas.

use std::rc::Rc;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::combat::{
    BudgetRound, Combat, Combattant, Couvert, Decor, EffetEnCours, Fiche, FichePnj, Moral, OptionsCombat,
    Partage, Pion, ReserveCombattant,
};
use crate::des::Des;
use crate::equipement::{Arme, Armure};
use crate::grille::{Carte, Case, Terrain};
use crate::inventaire::ReservePnj;
use crate::outils::JOUEUR;
use crate::personnage::Personnage;
use crate::reglages::Curseur;

/// La version de ce format, dans la sauvegarde.
pub const FORMAT: u32 = 1;
/// La plus grande largeur ou hauteur de carte relue : les gabarits font de 16 à 36 cases de large (REGLES.md 7.11).
/// Au-delà, le fichier a été abîmé ou modifié, et une carte immense ferait boucler l'affichage.
const CARTE_MAX: i32 = 100;

/// Un combat gardé dans la sauvegarde : illisible ou incohérent.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("Combat interrompu illisible : {0}")]
pub struct CombatIllisible(pub String);

fn illisible(texte: impl Into<String>) -> CombatIllisible {
    CombatIllisible(texte.into())
}

/// La carte du combat, en listes : le JSON n'a pas de clé qui soit une case ou un pion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CarteGardee {
    pub largeur: i32,
    pub hauteur: i32,
    pub terrain: Vec<(Case, Terrain)>,
    /// (indice du combattant, nom du pion, sa case).
    pub positions: Vec<(usize, String, Case)>,
    pub lieu: String,
    pub bords: IndexMap<String, i32>,
}

/// Les munitions de réserve d'un combattant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ReserveGardee {
    /// Celles d'un PNJ.
    Pnj(ReservePnj),
    /// L'inventaire du joueur : relu dans sa fiche, rien à garder.
    Inventaire,
}

/// Un combattant gardé. Le joueur n'a pas de fiche ici : c'est celle de la session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CombattantGarde {
    /// « joueur », ou l'identifiant du PNJ dans la session.
    pub identifiant: String,
    pub pnj: Option<FichePnj>,
    pub camp: String,
    pub arme: Option<Arme>,
    pub armure: Option<Armure>,
    pub munitions: IndexMap<String, i64>,
    pub reserve: Option<ReserveGardee>,
    pub budget: BudgetRound,
    pub defenses_ce_round: i32,
    pub vise: bool,
    pub a_vise: bool,
    pub surpris: bool,
    pub couvert: Couvert,
    pub arme_lachee: Option<Arme>,
    pub arme_enrayee: Option<Arme>,
    pub desequilibre: bool,
    pub moral: Moral,
    pub tours_avant_de_partir: i32,
    pub caractere: String,
    pub sursis: bool,
    pub effets: Vec<EffetEnCours>,
    pub armure_implantee: Option<Armure>,
    pub armes_implantees: Vec<String>,
    pub blindage_iem: bool,
}

/// Un combat à pied gardé, au début d'un tour du joueur.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CombatGarde {
    pub format: u32,
    pub curseur: Curseur,
    pub decor: Decor,
    pub carte: Option<CarteGardee>,
    pub round: i32,
    pub tour_par_tour: bool,
    pub ordre: Vec<usize>,
    pub actif: Option<usize>,
    pub fumee: i32,
    pub malus_tir: i32,
    pub malus_tir_long: i32,
    pub combattants: Vec<CombattantGarde>,
}

/// Ce que la session garde pour reprendre un combat interrompu : le combat et la fiche du joueur, pris au même
/// moment.
#[derive(Debug, Clone, PartialEq)]
pub struct Photo {
    pub combat: CombatGarde,
    pub personnage: Personnage,
}

fn garder_combattant(c: &Combattant, identifiant: String) -> Option<CombattantGarde> {
    if c.drone.is_some() || c.operateur.is_some() {
        return None;
    }
    let pnj = match &c.fiche {
        Fiche::Pnj(f) if identifiant != JOUEUR => Some((**f).clone()),
        Fiche::Personnage(_) if identifiant == JOUEUR => None,
        // un PNJ qui porterait la fiche du joueur, ou l'inverse : rien de sûr à garder
        _ => return None,
    };
    let reserve = match &c.reserve {
        None => None,
        Some(ReserveCombattant::Pnj(r)) => Some(ReserveGardee::Pnj(r.clone())),
        Some(ReserveCombattant::Inventaire(_)) => Some(ReserveGardee::Inventaire),
    };
    Some(CombattantGarde {
        identifiant,
        pnj,
        camp: c.camp.clone(),
        arme: c.arme.clone(),
        armure: c.armure.clone(),
        munitions: c.munitions.clone(),
        reserve,
        budget: c.budget,
        defenses_ce_round: c.defenses_ce_round,
        vise: c.vise,
        a_vise: c.a_vise,
        surpris: c.surpris,
        couvert: c.couvert,
        arme_lachee: c.arme_lachee.clone(),
        arme_enrayee: c.arme_enrayee.clone(),
        desequilibre: c.desequilibre,
        moral: c.moral,
        tours_avant_de_partir: c.tours_avant_de_partir,
        caractere: c.caractere.clone(),
        sursis: c.sursis,
        effets: c.effets.clone(),
        armure_implantee: c.armure_implantee.clone(),
        armes_implantees: c.armes_implantees.iter().cloned().collect(),
        blindage_iem: c.blindage_iem,
    })
}

/// Garde le combat ; `identifiants` : celui de chaque combattant, par indice. `None` si un combattant n'a pas
/// d'identifiant, ou si le combat a un drone ou un opérateur.
pub fn garder(combat: &Combat, identifiants: &[Option<String>]) -> Option<CombatGarde> {
    let combattants = combat
        .combattants
        .iter()
        .enumerate()
        .map(|(i, c)| garder_combattant(c, identifiants.get(i)?.clone()?))
        .collect::<Option<Vec<_>>>()?;
    let carte = combat.carte.as_ref().map(|k| CarteGardee {
        largeur: k.largeur,
        hauteur: k.hauteur,
        terrain: k.terrain.iter().map(|(case, t)| (*case, *t)).collect(),
        positions: k
            .positions
            .iter()
            .map(|(pion, case)| (pion.indice, pion.nom.clone(), *case))
            .collect(),
        lieu: k.lieu.clone(),
        bords: k.bords.clone(),
    });
    Some(CombatGarde {
        format: FORMAT,
        curseur: combat.curseur,
        decor: combat.decor,
        carte,
        round: combat.round,
        tour_par_tour: combat.tour_par_tour,
        ordre: combat.ordre.clone(),
        actif: combat.actif,
        fumee: combat.fumee,
        malus_tir: combat.malus_tir,
        malus_tir_long: combat.malus_tir_long,
        combattants,
    })
}

fn rouvrir_combattant(
    g: &CombattantGarde,
    personnage: &Partage<Personnage>,
    inventaire: &Rc<Vec<Arme>>,
) -> Combattant {
    let fiche: Fiche = match &g.pnj {
        Some(f) => f.clone().into(),
        None => Rc::clone(personnage).into(),
    };
    let mut c = Combattant::nouveau(fiche, &g.camp, g.arme.clone(), g.armure.clone());
    c.munitions = g.munitions.clone();
    c.reserve = g.reserve.as_ref().map(|r| match r {
        ReserveGardee::Pnj(r) => ReserveCombattant::Pnj(r.clone()),
        ReserveGardee::Inventaire => ReserveCombattant::Inventaire(Rc::clone(inventaire)),
    });
    c.budget = g.budget;
    c.defenses_ce_round = g.defenses_ce_round;
    c.vise = g.vise;
    c.a_vise = g.a_vise;
    c.surpris = g.surpris;
    c.couvert = g.couvert;
    c.arme_lachee = g.arme_lachee.clone();
    c.arme_enrayee = g.arme_enrayee.clone();
    c.desequilibre = g.desequilibre;
    c.moral = g.moral;
    c.tours_avant_de_partir = g.tours_avant_de_partir;
    c.caractere = g.caractere.clone();
    c.sursis = g.sursis;
    c.effets = g.effets.clone();
    c.armure_implantee = g.armure_implantee.clone();
    c.armes_implantees = g.armes_implantees.iter().cloned().collect();
    c.blindage_iem = g.blindage_iem;
    c
}

/// Vérifie qu'un combat gardé se tient : le format, un seul joueur, des identifiants uniques, un ordre qui est une
/// permutation des combattants, un tour en cours dans l'ordre, des positions de combattants existants.
///
/// # Errors
///
/// [`CombatIllisible`] avec ce qui ne va pas.
pub fn verifier(g: &CombatGarde) -> Result<(), CombatIllisible> {
    if g.format != FORMAT {
        return Err(illisible(format!("format {} inconnu", g.format)));
    }
    let n = g.combattants.len();
    let joueurs = g.combattants.iter().filter(|c| c.identifiant == JOUEUR).count();
    if joueurs != 1 {
        return Err(illisible(format!("{joueurs} joueurs au lieu d'un")));
    }
    for (i, c) in g.combattants.iter().enumerate() {
        if (c.identifiant == JOUEUR) == c.pnj.is_some() {
            return Err(illisible(format!("la fiche de « {} » ne va pas", c.identifiant)));
        }
        if g.combattants
            .iter()
            .skip(i + 1)
            .any(|d| d.identifiant == c.identifiant)
        {
            return Err(illisible(format!("« {} » est là deux fois", c.identifiant)));
        }
    }
    let mut vus = vec![false; n];
    for &i in &g.ordre {
        match vus.get_mut(i) {
            Some(vu) if !*vu => *vu = true,
            _ => {
                return Err(illisible(
                    "l'ordre d'initiative ne correspond pas aux combattants",
                ));
            }
        }
    }
    if g.ordre.len() != n {
        return Err(illisible(
            "l'ordre d'initiative ne correspond pas aux combattants",
        ));
    }
    if g.actif.is_some_and(|a| a >= n) {
        return Err(illisible("le tour en cours est hors de l'ordre"));
    }
    if let Some(k) = &g.carte {
        if !(1..=CARTE_MAX).contains(&k.largeur) || !(1..=CARTE_MAX).contains(&k.hauteur) {
            return Err(illisible(format!("carte de {} × {} cases", k.largeur, k.hauteur)));
        }
        if k.positions.iter().any(|(i, _, _)| *i >= n) {
            return Err(illisible("une position désigne un combattant absent"));
        }
    }
    Ok(())
}

/// Rouvre un combat gardé, avec la fiche du joueur de la session, l'armurerie de sa réserve et les dés de la
/// session. Rend le combat et l'identifiant de chaque combattant, par indice.
///
/// # Errors
///
/// [`CombatIllisible`] si le combat gardé ne se tient pas.
pub fn rouvrir(
    g: &CombatGarde,
    personnage: &Partage<Personnage>,
    inventaire: &Rc<Vec<Arme>>,
    des: Des,
) -> Result<(Combat, Vec<String>), CombatIllisible> {
    verifier(g)?;
    let combattants: Vec<Combattant> = g
        .combattants
        .iter()
        .map(|c| rouvrir_combattant(c, personnage, inventaire))
        .collect();
    let carte = g.carte.as_ref().map(|k| {
        let mut carte = Carte::nouvelle(k.largeur, k.hauteur, k.terrain.iter().copied().collect());
        carte.positions = k
            .positions
            .iter()
            .map(|(indice, nom, case)| (Pion::nouveau(*indice, nom), *case))
            .collect();
        carte.lieu = k.lieu.clone();
        carte.bords = k.bords.clone();
        carte
    });
    let options = OptionsCombat {
        curseur: g.curseur,
        surpris: Vec::new(),
        tour_par_tour: g.tour_par_tour,
        decor: g.decor,
        carte,
    };
    let mut combat = Combat::nouveau(des, combattants, options);
    // Le combat reprend où il en était, pas à son premier round
    combat.round = g.round;
    combat.ordre = g.ordre.clone();
    combat.actif = g.actif;
    combat.fumee = g.fumee;
    combat.malus_tir = g.malus_tir;
    combat.malus_tir_long = g.malus_tir_long;
    let identifiants = g.combattants.iter().map(|c| c.identifiant.clone()).collect();
    Ok((combat, identifiants))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat_joueur::tests::partie_sur_carte;
    use crate::grille::case;

    const KAITO: usize = 0;
    const GANGER: usize = 1;

    fn ids() -> Vec<Option<String>> {
        vec![Some(JOUEUR.to_string()), Some("ganger".to_string())]
    }

    /// Kaito contre un ganger sur la carte, au milieu du round 3 : le ganger blessé, en fuite, à couvert, sous un
    /// effet, son budget entamé ; Kaito a visé.
    fn combat_entame() -> Combat {
        let (_, mut c) = partie_sur_carte(&[]);
        c.round = 3;
        c.fumee = 2;
        c.malus_tir = -10;
        let g = &mut c.combattants[GANGER];
        if let Fiche::Pnj(f) = &mut g.fiche {
            f.pv = 4;
        }
        g.moral = Moral::EnFuite;
        g.couvert = Couvert::Partiel;
        g.tours_avant_de_partir = 1;
        g.effets
            .push(EffetEnCours::nouveau("Entrave", "entrave", -10, Some(2)));
        g.budget = BudgetRound::nouveau();
        g.munitions.insert("Couteau".into(), 0);
        c.combattants[KAITO].vise = true;
        c.carte
            .as_mut()
            .unwrap()
            .positions
            .insert(Pion::nouveau(GANGER, "Ganger"), case(5, 5));
        c
    }

    fn personnage(c: &Combat) -> Partage<Personnage> {
        Rc::clone(c.combattants[KAITO].fiche.personnage().unwrap())
    }

    #[test]
    fn un_combat_garde_se_rouvre_a_l_identique() {
        let c = combat_entame();
        let garde = garder(&c, &ids()).unwrap();
        // par le JSON de la sauvegarde
        let texte = serde_json::to_string(&garde).unwrap();
        let relu: CombatGarde = serde_json::from_str(&texte).unwrap();
        assert_eq!(relu, garde);
        let perso = personnage(&c);
        let (rouvert, identifiants) =
            rouvrir(&relu, &perso, &Rc::new(Vec::new()), Des::truques(&[])).unwrap();
        assert_eq!(identifiants, ["joueur", "ganger"]);
        // tout ce qui se garde est revenu : le combat rouvert se garde pareil
        assert_eq!(garder(&rouvert, &ids()).unwrap(), garde);
        assert_eq!((rouvert.round, rouvert.actif), (3, c.actif));
        assert_eq!(rouvert.ordre, c.ordre);
        assert_eq!(rouvert.combattants[GANGER].nom(), "Ganger");
        assert_eq!(rouvert.combattants[GANGER].fiche.pnj().unwrap().pv, 4);
        assert_eq!(rouvert.position(GANGER), Some(case(5, 5)));
        // le joueur reprend la fiche de la session, pas une copie
        let fiche = rouvert.combattants[KAITO].fiche.personnage().unwrap();
        assert!(Rc::ptr_eq(fiche, &perso));
    }

    #[test]
    fn la_reserve_du_joueur_reprend_l_armurerie_de_la_session() {
        let mut c = combat_entame();
        c.combattants[KAITO].reserve = Some(ReserveCombattant::Inventaire(Rc::new(Vec::new())));
        let garde = garder(&c, &ids()).unwrap();
        assert_eq!(garde.combattants[KAITO].reserve, Some(ReserveGardee::Inventaire));
        let armurerie = Rc::new(Vec::new());
        let (rouvert, _) = rouvrir(&garde, &personnage(&c), &armurerie, Des::truques(&[])).unwrap();
        let Some(ReserveCombattant::Inventaire(a)) = &rouvert.combattants[KAITO].reserve else {
            panic!("la réserve du joueur devait être son inventaire");
        };
        assert!(Rc::ptr_eq(a, &armurerie));
    }

    #[test]
    fn sans_identifiant_ou_avec_un_operateur_rien_ne_se_garde() {
        let c = combat_entame();
        assert!(garder(&c, &[Some(JOUEUR.to_string()), None]).is_none());
        assert!(garder(&c, &[Some(JOUEUR.to_string())]).is_none());
        let mut c = combat_entame();
        c.combattants[GANGER].operateur = Some(KAITO);
        assert!(garder(&c, &ids()).is_none());
        // un PNJ ne porte jamais la fiche du joueur
        let c = combat_entame();
        let inverses = [Some("ganger".to_string()), Some(JOUEUR.to_string())];
        assert!(garder(&c, &inverses).is_none());
    }

    #[test]
    fn un_combat_garde_incoherent_est_refuse() {
        let garde = garder(&combat_entame(), &ids()).unwrap();
        let refuse = |changer: &dyn Fn(&mut CombatGarde)| {
            let mut g = garde.clone();
            changer(&mut g);
            verifier(&g).unwrap_err().0
        };
        assert!(refuse(&|g| g.format = 9).contains("format"));
        assert!(refuse(&|g| g.combattants[GANGER].identifiant = JOUEUR.into()).contains("joueurs"));
        assert!(refuse(&|g| g.combattants[GANGER].pnj = None).contains("fiche"));
        assert!(refuse(&|g| g.combattants.push(g.combattants[GANGER].clone())).contains("deux fois"));
        assert!(refuse(&|g| g.ordre = vec![0, 0]).contains("ordre"));
        assert!(refuse(&|g| g.ordre = vec![0]).contains("ordre"));
        assert!(refuse(&|g| g.ordre = vec![0, 5]).contains("ordre"));
        assert!(refuse(&|g| g.actif = Some(2)).contains("tour"));
        assert!(
            refuse(&|g| g.carte.as_mut().unwrap().positions.push((7, "X".into(), (0, 0))))
                .contains("position")
        );
        assert!(refuse(&|g| g.carte.as_mut().unwrap().largeur = 1_000_000_000).contains("carte"));
        assert!(refuse(&|g| g.carte.as_mut().unwrap().hauteur = 0).contains("carte"));
        // un joueur sans fiche de PNJ, un seul : le combat gardé tel quel passe
        assert!(verifier(&garde).is_ok());
    }
}
