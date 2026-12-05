//! Le combat à pied mené par le code : le mode, l'IA des ennemis, la boucle des tours et la fin du combat.
//!
//! Référence : REGLES.md 7.8. L'IA est une fonction de décision ([`prochaine_action`]) qui lit l'état du combat et
//! renvoie la prochaine action de celui dont c'est le tour ; la boucle ([`CombatAuto`]) l'exécute, jusqu'à ce que
//! l'action ne soit plus possible ou qu'il ne reste rien à faire, puis passe la main. Le moteur ([`crate::combat`])
//! lance tous les dés : ici, seul le tirage de la cible en lance un.
//!
//! Les combattants sont désignés par leur indice dans le [`Combat`], comme dans le moteur.

use std::collections::BTreeSet;

use indexmap::IndexMap;

use crate::combat::{
    ActionImpossible, BonusMajeure, Combat, Combattant, Couvert, Decor, Defense, Majeure, Moral,
    OptionsAttaque, RapportAttaque, RapportMoral, RapportSauvegarde, TOURS_AVANT_DE_FUIR, TypeAction,
};
use crate::deplacements;
use crate::equipement::Recharge;
use crate::grille::{Abri, Case, distance};
use crate::resolution::Resultat;

/// Au-delà, le combat s'essouffle : personne n'arrive à finir l'autre.
pub const ROUNDS_MAX: i32 = 30;
/// Garde-fou : un tour légal en compte 3 au plus.
pub const ACTIONS_MAX_PAR_TOUR: usize = 8;
pub const ATTAQUANTS_MAX_PAR_CIBLE: usize = 2;
/// REGLES.md 7.8 : 1 par cible, +2 sous la moitié des PV, +1 pour la revanche.
pub const POIDS_CIBLE: i32 = 1;
pub const POIDS_CIBLE_FAIBLE: i32 = 2;
pub const POIDS_REVANCHE: i32 = 1;

// --- Le mode du combat -------------------------------------------------------------------------------------------

/// Qui mène le combat : le code (à pied), ou le MJ avec les outils du moteur (classique).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModeCombat {
    APied,
    Classique,
}

impl ModeCombat {
    pub const TOUS: [ModeCombat; 2] = [ModeCombat::APied, ModeCombat::Classique];

    pub fn valeur(self) -> &'static str {
        match self {
            ModeCombat::APied => "à pied",
            ModeCombat::Classique => "classique",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUS.into_iter().find(|m| m.valeur() == valeur)
    }
}

/// Le mode d'un combat, choisi par le moteur à son ouverture (REGLES.md 7.8). Le combat à pied ne mène que les
/// armes et les sorts à une seule cible : un drone, une arme de zone en main, un lanceur de sorts parmi les PNJ ou
/// un véhicule le laissent au MJ. (Les sorts du joueur, eux, sont l'affaire de son menu.)
pub fn choisir_mode<'c>(
    combattants: impl IntoIterator<Item = &'c Combattant>,
    avec_vehicule: bool,
) -> ModeCombat {
    if avec_vehicule {
        return ModeCombat::Classique;
    }
    for c in combattants {
        let de_zone = c
            .arme
            .as_ref()
            .is_some_and(|a| a.zone.as_deref().is_some_and(|z| !z.is_empty()));
        if c.drone.is_some() || c.operateur.is_some() || de_zone {
            return ModeCombat::Classique;
        }
        if c.fiche.pnj().is_some_and(|f| !f.sorts.is_empty()) {
            return ModeCombat::Classique;
        }
    }
    ModeCombat::APied
}

// --- Les camps ---------------------------------------------------------------------------------------------------

/// Deux côtés : les ennemis contre le joueur et ses alliés ; les neutres ne se battent avec personne.
pub fn cote(combattant: &Combattant) -> Option<&'static str> {
    match combattant.camp.as_str() {
        "neutres" => None,
        "ennemis" => Some("ennemis"),
        _ => Some("joueurs"),
    }
}

/// Ceux de ce côté encore en lice (conscients, ni partis ni rendus), dans l'ordre d'initiative.
pub fn en_lice(combat: &Combat, cote_: &str) -> Vec<usize> {
    combat
        .ordre
        .iter()
        .copied()
        .filter(|&i| {
            combat
                .combattant(i)
                .is_some_and(|c| cote(c) == Some(cote_) && c.conscient() && !c.hors_combat())
        })
        .collect()
}

/// Ceux qu'il peut encore frapper : conscients et pas partis ni rendus (un fuyard, oui).
pub fn adversaires(combat: &Combat, qui: usize) -> Vec<usize> {
    match combat.combattant(qui).and_then(cote) {
        None => Vec::new(),
        Some("ennemis") => en_lice(combat, "joueurs"),
        Some(_) => en_lice(combat, "ennemis"),
    }
}

// --- La mémoire du round -----------------------------------------------------------------------------------------

/// Ce que l'IA retient : qui a attaqué qui ce round (pas plus de deux attaquants par cible), et qui a blessé qui au
/// round précédent (la revanche).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registre {
    pub round: i32,
    /// La cible → ceux qui l'ont attaquée ce round.
    pub attaquants: IndexMap<usize, BTreeSet<usize>>,
    /// (qui a blessé, qui a été blessé), ce round.
    pub blessures: BTreeSet<(usize, usize)>,
    pub blessures_precedentes: BTreeSet<(usize, usize)>,
}

impl Default for Registre {
    fn default() -> Self {
        Self::nouveau()
    }
}

impl Registre {
    /// Un registre vide, au premier round.
    pub fn nouveau() -> Self {
        Self {
            round: 1,
            attaquants: IndexMap::new(),
            blessures: BTreeSet::new(),
            blessures_precedentes: BTreeSet::new(),
        }
    }

    /// À appeler au début de chaque tour : change de round si besoin.
    pub fn ouvrir(&mut self, round: i32) {
        if round != self.round {
            self.blessures_precedentes = std::mem::take(&mut self.blessures);
            self.attaquants.clear();
            self.round = round;
        }
    }

    /// Note une attaque, et la blessure qu'elle a faite (à la cible, ou à l'attaquant sur une riposte).
    pub fn noter(&mut self, attaquant: usize, cible: usize, rapport: &RapportAttaque) {
        self.attaquants.entry(cible).or_default().insert(attaquant);
        if rapport.blessure.as_ref().is_some_and(|b| b.degats > 0) {
            if rapport.touche.as_deref() == Some(rapport.cible.as_str()) {
                self.blessures.insert((attaquant, cible));
            } else {
                // une riposte : c'est l'attaquant qui a pris le coup
                self.blessures.insert((cible, attaquant));
            }
        }
    }

    /// Vrai si `blesseur` a blessé `blesse` au round précédent.
    pub fn a_blesse_au_round_precedent(&self, blesseur: usize, blesse: usize) -> bool {
        self.blessures_precedentes.contains(&(blesseur, blesse))
    }
}

// --- L'IA : la prochaine action ----------------------------------------------------------------------------------

/// Ce que l'IA fait faire à un combattant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Geste {
    Fuir,
    Ramasser,
    Debloquer,
    Recharger,
    Couvert,
    Viser,
    Attaquer,
    /// Sur la carte (REGLES.md 7.11).
    SeDeplacer,
}

impl Geste {
    pub const TOUS: [Geste; 8] = [
        Geste::Fuir,
        Geste::Ramasser,
        Geste::Debloquer,
        Geste::Recharger,
        Geste::Couvert,
        Geste::Viser,
        Geste::Attaquer,
        Geste::SeDeplacer,
    ];

    pub fn valeur(self) -> &'static str {
        match self {
            Geste::Fuir => "fuir",
            Geste::Ramasser => "ramasser son arme",
            Geste::Debloquer => "débloquer son arme",
            Geste::Recharger => "recharger",
            Geste::Couvert => "se mettre à couvert",
            Geste::Viser => "viser",
            Geste::Attaquer => "attaquer",
            Geste::SeDeplacer => "se déplacer",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUS.into_iter().find(|g| g.valeur() == valeur)
    }
}

/// Une action décidée par l'IA.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Action {
    pub geste: Geste,
    /// L'indice de la cible d'une attaque.
    pub cible: Option<usize>,
    /// Sur la carte : la case où il va (se déplacer, fuir).
    pub vers: Option<Case>,
}

impl Action {
    /// Un geste sans cible ni destination.
    pub fn simple(geste: Geste) -> Self {
        Self {
            geste,
            cible: None,
            vers: None,
        }
    }

    /// Une attaque contre cette cible.
    pub fn attaquer(cible: usize) -> Self {
        Self {
            geste: Geste::Attaquer,
            cible: Some(cible),
            vers: None,
        }
    }

    /// Un déplacement (ou une fuite) vers cette case.
    pub fn vers(geste: Geste, vers: Case) -> Self {
        Self {
            geste,
            cible: None,
            vers: Some(vers),
        }
    }
}

/// Ce qu'un PNJ veut faire ce round : la liste fermée dont le LLM choisit, quand il planifie (REGLES.md 7.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Intention {
    Attaquer,
    SAbriter,
    Viser,
    Fuir,
    SeRendre,
}

impl Intention {
    pub const TOUTES: [Intention; 5] = [
        Intention::Attaquer,
        Intention::SAbriter,
        Intention::Viser,
        Intention::Fuir,
        Intention::SeRendre,
    ];

    pub fn valeur(self) -> &'static str {
        match self {
            Intention::Attaquer => "attaquer",
            Intention::SAbriter => "s'abriter",
            Intention::Viser => "viser",
            Intention::Fuir => "fuir",
            Intention::SeRendre => "se rendre",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUTES.into_iter().find(|i| i.valeur() == valeur)
    }

    /// Attaquer et viser se font contre une cible.
    pub fn veut_une_cible(self) -> bool {
        matches!(self, Intention::Attaquer | Intention::Viser)
    }
}

/// Le choix d'un PNJ pour le round : une intention, et sa cible s'il en veut une.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Choix {
    pub intention: Intention,
    pub cible: Option<usize>,
}

impl Choix {
    pub fn nouveau(intention: Intention, cible: Option<usize>) -> Self {
        Self { intention, cible }
    }
}

/// Le choix de chaque PNJ pour le round, par indice ; un PNJ absent suit l'IA par défaut.
pub type Plan = IndexMap<usize, Choix>;

/// Ce que donne une intention du plan : une action, la fin du tour, ou rien d'applicable (l'IA par défaut décide).
enum Suite {
    Agir(Action),
    Fini,
    Inapplicable,
}

fn action_de_recharge(combattant: &Combattant) -> TypeAction {
    let recharge = combattant
        .arme
        .as_ref()
        .and_then(|a| a.chargeur())
        .map(|c| c.recharge);
    if recharge == Some(Recharge::Mineure) {
        TypeAction::Mineure
    } else {
        TypeAction::Simple
    }
}

/// Les cibles possibles et leur poids (REGLES.md 7.8) : 1 par cible consciente, +2 si elle est sous la moitié de
/// ses PV, +1 si elle l'a blessé au round précédent. Pas plus de deux attaquants par cible et par round : une cible
/// déjà prise à deux n'est plus choisie, sauf s'il n'y a plus que des cibles prises à deux (ou une seule).
pub fn poids_des_cibles(combat: &Combat, qui: usize, registre: &Registre) -> Vec<(usize, i32)> {
    let adversaires = adversaires(combat, qui);
    let libres: Vec<usize> = adversaires
        .iter()
        .copied()
        .filter(|c| registre.attaquants.get(c).map_or(0, BTreeSet::len) < ATTAQUANTS_MAX_PAR_CIBLE)
        .collect();
    let candidats = if libres.is_empty() { adversaires } else { libres };
    candidats
        .into_iter()
        .filter_map(|cible| {
            let fiche = &combat.combattant(cible)?.fiche;
            let mut p = POIDS_CIBLE;
            if fiche.pv() * 2 < fiche.pv_max_base() {
                p += POIDS_CIBLE_FAIBLE;
            }
            if registre.a_blesse_au_round_precedent(cible, qui) {
                p += POIDS_REVANCHE;
            }
            Some((cible, p))
        })
        .collect()
}

/// Un tirage pondéré ; un seul candidat se choisit sans lancer de dé.
pub fn tirer_la_cible(combat: &mut Combat, poids: &[(usize, i32)]) -> Option<usize> {
    match poids {
        [] => None,
        [(seul, _)] => Some(*seul),
        _ => {
            let total: i32 = poids.iter().map(|(_, p)| p).sum();
            let mut tirage = combat.des.lancer(u32::try_from(total).unwrap_or(1)) as i32;
            for &(cible, p) in poids {
                tirage -= p;
                if tirage <= 0 {
                    return Some(cible);
                }
            }
            // inatteignable : la somme des poids est le maximum du tirage
            poids.last().map(|(c, _)| *c)
        }
    }
}

fn menace_la_plus_proche(combat: &Combat, qui: usize) -> Option<usize> {
    let ici = combat.position(qui)?;
    adversaires(combat, qui)
        .into_iter()
        .filter_map(|a| combat.position(a).map(|p| (a, distance(ici, p))))
        .min_by_key(|&(_, ecart)| ecart)
        .map(|(a, _)| a)
}

/// Traduit une intention du plan en action, dans le budget du tour. `Fini` : l'intention est accomplie, le tour est
/// fini ; `Inapplicable` : elle ne se joue pas ici (cible morte ou déjà prise à deux, pas d'abri…), l'IA décide.
/// Fuir et se rendre se jouent avant le tour, par le moral.
fn suivre_le_choix(
    combat: &Combat,
    qui: usize,
    registre: &Registre,
    choix: Choix,
    possible: &impl Fn(Geste, TypeAction) -> bool,
    tireur: bool,
) -> Suite {
    let Some(c) = combat.combattant(qui) else {
        return Suite::Inapplicable;
    };
    let intention = choix.intention;
    if matches!(intention, Intention::Fuir | Intention::SeRendre) {
        return Suite::Inapplicable;
    }
    if intention == Intention::SAbriter && combat.carte.is_some() {
        let menace = menace_la_plus_proche(combat, qui);
        let (Some(menace), Some(ici), true) = (menace, combat.position(qui), tireur) else {
            return Suite::Inapplicable;
        };
        if deplacements::abri_contre(combat, ici, menace) != Abri::Aucun {
            return Suite::Fini; // déjà à couvert d'elle : l'intention est accomplie
        }
        if c.a_vise || !possible(Geste::SeDeplacer, TypeAction::Deplacement) {
            return Suite::Inapplicable;
        }
        return match deplacements::a_couvert_contre(combat, qui, menace, None) {
            Some(vers) => Suite::Agir(Action::vers(Geste::SeDeplacer, vers)),
            None => Suite::Inapplicable,
        };
    }
    if intention == Intention::SAbriter {
        if !tireur || combat.decor == Decor::Degage {
            return Suite::Inapplicable;
        }
        if c.couvert == Couvert::Aucun && possible(Geste::Couvert, TypeAction::Deplacement) {
            return Suite::Agir(Action::simple(Geste::Couvert));
        }
        return Suite::Fini;
    }
    // Attaquer ou viser : la cible choisie, si elle est encore légale (en lice, et pas déjà prise à deux attaquants)
    let Some(cible) = choix.cible else {
        return Suite::Inapplicable;
    };
    if !poids_des_cibles(combat, qui, registre)
        .iter()
        .any(|(x, _)| *x == cible)
    {
        return Suite::Inapplicable;
    }
    if combat.raison_de_ne_pas_attaquer(qui, cible).is_some() {
        return Suite::Inapplicable; // sur la carte : hors de portée ou sans ligne de tir
    }
    if intention == Intention::Viser {
        if !tireur {
            return Suite::Inapplicable;
        }
        if !c.vise
            && c.budget.utilise(TypeAction::Deplacement) == 0
            && possible(Geste::Viser, TypeAction::Mineure)
        {
            return Suite::Agir(Action::simple(Geste::Viser));
        }
    }
    if possible(Geste::Attaquer, TypeAction::Simple) {
        Suite::Agir(Action::attaquer(cible))
    } else {
        Suite::Fini
    }
}

/// La prochaine action de celui dont c'est le tour, ou `None` : il a fini (REGLES.md 7.8, dans cet ordre).
///
/// Le moral se teste avant, par [`Combat::tester_moral`]. Un fuyard court, sans rien d'autre. Sinon : l'état de son
/// arme (la reprendre, la débloquer, recharger), le couvert pour un tireur, la visée s'il est à couvert sans avoir
/// bougé, l'attaque. `interdits` : les gestes que le moteur vient de refuser (par exemple plus de chargeur).
/// `choix` : l'intention du plan du round pour ce PNJ ; l'état de son arme passe avant, et si elle ne peut pas se
/// jouer, l'IA décide comme sans plan. Seul le tirage de la cible lance un dé (ceux du combat).
pub fn prochaine_action(
    combat: &mut Combat,
    qui: usize,
    registre: &Registre,
    interdits: &BTreeSet<Geste>,
    choix: Option<Choix>,
) -> Option<Action> {
    if !combat.peut_agir(qui) {
        return None; // parti ou rendu, à terre, surpris au premier round
    }
    let c = combat.combattant(qui)?;
    let budget = c.budget;
    let possible =
        |geste: Geste, type_action: TypeAction| !interdits.contains(&geste) && budget.peut(type_action);

    if c.moral == Moral::EnFuite {
        if !possible(Geste::Fuir, TypeAction::Deplacement) {
            return None;
        }
        if combat.carte.is_none() {
            return Some(Action::simple(Geste::Fuir));
        }
        // il gagne le bord de la carte (REGLES.md 7.11)
        return deplacements::vers_le_bord(combat, qui).map(|vers| Action::vers(Geste::Fuir, vers));
    }

    if c.arme.is_none() && c.arme_lachee.is_some() {
        return possible(Geste::Ramasser, TypeAction::Mineure).then(|| Action::simple(Geste::Ramasser));
    }
    if c.arme.is_some() && c.arme_enrayee == c.arme {
        return possible(Geste::Debloquer, TypeAction::Mineure).then(|| Action::simple(Geste::Debloquer));
    }
    let en_main = c.arme_en_main();
    let tireur = !en_main.corps_a_corps();
    if tireur && en_main.munitions.is_some() && c.munitions_restantes() == Some(0) {
        return possible(Geste::Recharger, action_de_recharge(c)).then(|| Action::simple(Geste::Recharger));
    }

    if let Some(choix) = choix {
        match suivre_le_choix(combat, qui, registre, choix, &possible, tireur) {
            Suite::Agir(action) => return Some(action),
            Suite::Fini => return None,
            Suite::Inapplicable => {}
        }
    }
    if combat.carte.is_some() {
        return sur_la_carte(combat, qui, registre, tireur, &possible);
    }
    if !possible(Geste::Attaquer, TypeAction::Simple) {
        return None;
    }
    let c = combat.combattant(qui)?;
    if tireur {
        let a_couvert = c.couvert != Couvert::Aucun;
        if !a_couvert
            && combat.decor != Decor::Degage
            && !c.a_vise
            && possible(Geste::Couvert, TypeAction::Deplacement)
        {
            return Some(Action::simple(Geste::Couvert));
        }
        if a_couvert
            && budget.utilise(TypeAction::Deplacement) == 0
            && !c.vise
            && possible(Geste::Viser, TypeAction::Mineure)
        {
            return Some(Action::simple(Geste::Viser));
        }
    }
    let poids = poids_des_cibles(combat, qui, registre);
    tirer_la_cible(combat, &poids).map(Action::attaquer)
}

/// L'IA sur la carte (REGLES.md 7.11), une fois l'état de son arme réglé. Une cible qu'il peut toucher d'ici : un
/// tireur se poste d'abord à couvert d'elle s'il le peut sans la perdre de vue, vise s'il n'a pas bougé, puis tire ;
/// un bretteur frappe. Sinon il se rapproche : un bretteur jusqu'au contact (deux déplacements s'il le faut), un
/// tireur jusqu'à une position de tir, à couvert si possible.
fn sur_la_carte(
    combat: &mut Combat,
    qui: usize,
    registre: &Registre,
    tireur: bool,
    possible: &impl Fn(Geste, TypeAction) -> bool,
) -> Option<Action> {
    let poids: Vec<(usize, i32)> = poids_des_cibles(combat, qui, registre)
        .into_iter()
        .filter(|&(c, _)| combat.position(c).is_some())
        .collect();
    if poids.is_empty() {
        return None;
    }
    let c = combat.combattant(qui)?;
    let (a_vise, vise, a_bouge) = (c.a_vise, c.vise, c.budget.utilise(TypeAction::Deplacement) != 0);
    let peut_bouger = !a_vise && possible(Geste::SeDeplacer, TypeAction::Deplacement);
    let a_portee: Vec<(usize, i32)> = poids
        .iter()
        .copied()
        .filter(|&(x, _)| combat.raison_de_ne_pas_attaquer(qui, x).is_none())
        .collect();
    if !a_portee.is_empty() && !possible(Geste::Attaquer, TypeAction::Simple) {
        return None; // il a déjà frappé et quelqu'un reste à sa portée : il garde sa place
    }
    if !a_portee.is_empty() {
        let cible = tirer_la_cible(combat, &a_portee)?;
        if tireur {
            let ici = combat.position(qui)?;
            let a_couvert = deplacements::abri_contre(combat, ici, cible) != Abri::Aucun;
            if !a_couvert
                && peut_bouger
                && !a_bouge
                && let Some(vers) = deplacements::a_couvert_contre(combat, qui, cible, Some(cible))
            {
                return Some(Action::vers(Geste::SeDeplacer, vers));
            }
            if a_couvert && !a_bouge && !vise && possible(Geste::Viser, TypeAction::Mineure) {
                return Some(Action::simple(Geste::Viser));
            }
        }
        return Some(Action::attaquer(cible));
    }
    if !peut_bouger {
        return None;
    }
    let cible = tirer_la_cible(combat, &poids)?;
    let vers = if tireur {
        deplacements::position_de_tir(combat, qui, cible)
    } else {
        deplacements::vers_le_contact(combat, qui, cible)
    };
    vers.or_else(|| deplacements::au_plus_pres(combat, qui, cible))
        .map(|vers| Action::vers(Geste::SeDeplacer, vers))
}

/// Ce que le joueur tranche lui-même pendant les actions des autres : sa défense au corps à corps, et le bonus de
/// ses réussites majeures. Par défaut, rien : le code décide (la meilleure défense, +1 dé).
pub trait Reactions {
    /// La défense de la cible contre cette attaque au corps à corps ; `None` : le code choisit.
    fn defense(&mut self, _combat: &Combat, _attaquant: usize, _cible: usize) -> Option<Defense> {
        None
    }

    /// Le bonus d'une réussite majeure, parmi ceux qu'elle peut donner.
    fn bonus_majeure(
        &mut self,
        _source: &Combattant,
        _victime: &Combattant,
        _options: &[BonusMajeure],
    ) -> BonusMajeure {
        BonusMajeure::DeSupplementaire
    }
}

/// Les réactions par défaut : le code décide de tout.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReactionsParDefaut;

impl Reactions for ReactionsParDefaut {}

/// Fait faire l'action par le moteur, qui peut la refuser ([`ActionImpossible`]). Renvoie le rapport d'une attaque.
pub fn executer(
    combat: &mut Combat,
    qui: usize,
    action: &Action,
    reactions: Option<&mut dyn Reactions>,
) -> Result<Option<RapportAttaque>, ActionImpossible> {
    match action.geste {
        // sans carte, vers est None : un déplacement sans destination
        Geste::Fuir | Geste::SeDeplacer => {
            combat.deplacer(qui, action.vers)?;
        }
        Geste::Ramasser => {
            let arme = combat.combattant(qui).and_then(|c| c.arme_lachee.clone());
            combat.degainer(qui, arme, false)?;
        }
        Geste::Debloquer => combat.debloquer(qui)?,
        Geste::Recharger => combat.recharger(qui)?,
        Geste::Couvert => {
            combat.se_mettre_a_couvert(qui)?;
        }
        Geste::Viser => combat.viser(qui)?,
        Geste::Attaquer => {
            let cible = action
                .cible
                .ok_or_else(|| ActionImpossible("Une attaque demande une cible.".to_string()))?;
            let au_contact = combat
                .combattant(qui)
                .is_some_and(|c| c.arme_en_main().corps_a_corps());
            let Some(reactions) = reactions else {
                let options = OptionsAttaque {
                    defense: Some(combat.defense_par_defaut(cible)),
                    ..OptionsAttaque::default()
                };
                return combat.attaquer(qui, cible, options).map(Some);
            };
            let mut defense = None;
            if au_contact && combat.peut_se_defendre(cible) {
                defense = reactions.defense(combat, qui, cible);
            }
            let defense = defense.unwrap_or_else(|| combat.defense_par_defaut(cible));
            let mut choisir =
                |s: &Combattant, v: &Combattant, o: &[BonusMajeure]| reactions.bonus_majeure(s, v, o);
            let options = OptionsAttaque {
                defense: Some(defense),
                bonus_majeure: Majeure::Choix(&mut choisir),
                ..OptionsAttaque::default()
            };
            return combat.attaquer(qui, cible, options).map(Some);
        }
    }
    Ok(None)
}

// --- La boucle des tours -----------------------------------------------------------------------------------------

/// Où en est le combat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fin {
    EnCours,
    /// Plus aucun ennemi en lice : à terre, rendus ou partis.
    Victoire,
    /// Plus personne en lice du côté du joueur.
    Defaite,
    /// [`ROUNDS_MAX`] rounds sans issue.
    Essouffle,
}

impl Fin {
    pub const TOUTES: [Fin; 4] = [Fin::EnCours, Fin::Victoire, Fin::Defaite, Fin::Essouffle];

    pub fn valeur(self) -> &'static str {
        match self {
            Fin::EnCours => "en cours",
            Fin::Victoire => "victoire",
            Fin::Defaite => "défaite",
            Fin::Essouffle => "essoufflé",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUTES.into_iter().find(|f| f.valeur() == valeur)
    }
}

/// Une action jouée, et le rapport de l'attaque si c'en était une.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evenement {
    pub action: Action,
    pub attaque: Option<RapportAttaque>,
}

/// Un tour joué par le code, que le MJ raconte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RapportTour {
    /// L'indice de celui qui a joué.
    pub qui: usize,
    pub round: i32,
    pub moral: Option<RapportMoral>,
    pub evenements: Vec<Evenement>,
    /// Les tests de la fin du round, s'il se clôt.
    pub mourants: Vec<(String, Resultat)>,
    /// Les effets persistants du tour suivant.
    pub sauvegardes: Vec<RapportSauvegarde>,
}

impl RapportTour {
    /// Il n'a rien fait de ce tour (hors son test de moral).
    pub fn passe(&self) -> bool {
        self.evenements.is_empty()
    }
}

/// Un PNJ : par défaut, l'IA ne mène qu'eux.
pub fn est_pnj(combattant: &Combattant) -> bool {
    combattant.fiche.pnj().is_some()
}

/// Ce qui mène le combat : qui l'IA joue.
pub type Mene<'a> = Box<dyn Fn(&Combattant) -> bool + 'a>;
/// Le plan du round (un choix par PNJ), demandé une fois par round.
pub type Planificateur<'a> = Box<dyn FnMut(&Combat, &Registre) -> Option<Plan> + 'a>;
/// Ce qui suit chaque tour joué par la boucle (le combat, et le rapport du tour).
pub type ApresChaqueTour<'r> = dyn FnMut(&Combat, &RapportTour) + 'r;

/// La boucle d'un combat à pied. `mene` dit quels combattants l'IA joue : les PNJ par défaut, le joueur jouant son
/// tour lui-même ; le simulateur lui confie tout le monde. La boucle possède le combat le temps qu'il dure
/// (`combat`, à reprendre à la fin).
pub struct CombatAuto<'a> {
    pub combat: Combat,
    pub mene: Mene<'a>,
    pub reactions: Option<Box<dyn Reactions + 'a>>,
    /// `planificateur(combat, registre)` : donne le plan du round (un choix par PNJ), appelé une fois par round, au
    /// premier tour d'un PNJ ; `None` ou un PNJ absent du plan : l'IA par défaut joue, comme sans planificateur.
    pub planificateur: Option<Planificateur<'a>>,
    pub plan: Plan,
    round_planifie: i32,
    pub registre: Registre,
}

impl<'a> CombatAuto<'a> {
    /// La boucle de ce combat : l'IA mène les PNJ, sans réactions du joueur ni planificateur.
    pub fn nouveau(combat: Combat) -> Self {
        Self {
            combat,
            mene: Box::new(est_pnj),
            reactions: None,
            planificateur: None,
            plan: Plan::new(),
            round_planifie: 0,
            registre: Registre::nouveau(),
        }
    }

    /// L'IA mène ceux pour qui `mene` est vrai.
    pub fn menant(mut self, mene: impl Fn(&Combattant) -> bool + 'a) -> Self {
        self.mene = Box::new(mene);
        self
    }

    /// Le joueur tranche sa défense et ses bonus de réussite majeure.
    pub fn avec_reactions(mut self, reactions: impl Reactions + 'a) -> Self {
        self.reactions = Some(Box::new(reactions));
        self
    }

    /// Le plan du round vient de ce planificateur (le LLM).
    pub fn avec_planificateur(
        mut self,
        planificateur: impl FnMut(&Combat, &Registre) -> Option<Plan> + 'a,
    ) -> Self {
        self.planificateur = Some(Box::new(planificateur));
        self
    }

    /// La fin du combat, détectée par le code. Un ennemi qui fuit est encore en lice jusqu'à ce qu'il parte.
    pub fn fin(&self) -> Fin {
        if en_lice(&self.combat, "joueurs").is_empty() {
            return Fin::Defaite;
        }
        if en_lice(&self.combat, "ennemis").is_empty() {
            return Fin::Victoire;
        }
        if self.combat.round > ROUNDS_MAX {
            Fin::Essouffle
        } else {
            Fin::EnCours
        }
    }

    /// Joue le tour de celui à qui c'est le tour : son moral, ses actions, puis la main passe au suivant.
    pub fn jouer_le_tour(&mut self) -> Result<RapportTour, ActionImpossible> {
        let qui = self
            .combat
            .au_tour_de()
            .ok_or_else(|| ActionImpossible("Plus personne ne peut agir.".to_string()))?;
        self.registre.ouvrir(self.combat.round);
        if let Some(planificateur) = &mut self.planificateur
            && self.round_planifie != self.combat.round
        {
            self.round_planifie = self.combat.round;
            self.plan = planificateur(&self.combat, &self.registre).unwrap_or_default();
        }
        let choix = self.plan.get(&qui).copied();
        let round = self.combat.round;
        let moral = self.combat.tester_moral(qui);
        let mut rapport = RapportTour {
            qui,
            round,
            moral,
            evenements: Vec::new(),
            mourants: Vec::new(),
            sauvegardes: Vec::new(),
        };
        if let Some(choix) = choix
            && matches!(choix.intention, Intention::Fuir | Intention::SeRendre)
            && let Some(parti) = self.partir_de_son_plein_gre(qui, choix.intention)
        {
            rapport.moral = Some(parti);
        }
        let mut interdits = BTreeSet::new();
        while rapport.evenements.len() < ACTIONS_MAX_PAR_TOUR {
            let Some(action) = prochaine_action(&mut self.combat, qui, &self.registre, &interdits, choix)
            else {
                break;
            };
            let reactions: Option<&mut dyn Reactions> = match &mut self.reactions {
                Some(r) => Some(r.as_mut()),
                None => None,
            };
            match executer(&mut self.combat, qui, &action, reactions) {
                Err(_) => {
                    interdits.insert(action.geste); // le moteur refuse : l'IA cherche autre chose
                }
                Ok(attaque) => {
                    if let (Some(rapport_attaque), Some(cible)) = (&attaque, action.cible) {
                        self.registre.noter(qui, cible, rapport_attaque);
                    }
                    rapport.evenements.push(Evenement { action, attaque });
                }
            }
        }
        let (mourants, sauvegardes) = self.finir_le_tour();
        rapport.mourants = mourants;
        rapport.sauvegardes = sauvegardes;
        Ok(rapport)
    }

    /// Le plan du round fait fuir ou rendre un PNJ plus tôt, sans test, mais seulement si un déclencheur de moral
    /// est vrai (REGLES.md 7.8). Il ne peut jamais retenir quelqu'un que le test de moral a fait craquer.
    fn partir_de_son_plein_gre(&mut self, qui: usize, intention: Intention) -> Option<RapportMoral> {
        let c = self.combat.combattant(qui)?;
        if c.moral != Moral::Normal || c.fiche.pnj().is_none() {
            return None;
        }
        let raisons = self.combat.declencheurs_de_moral(qui);
        if raisons.is_empty() {
            return None;
        }
        let c = self.combat.combattant_mut(qui)?;
        c.moral = if intention == Intention::Fuir {
            Moral::EnFuite
        } else {
            Moral::Rendu
        };
        if c.moral == Moral::EnFuite {
            c.tours_avant_de_partir = TOURS_AVANT_DE_FUIR;
        }
        Some(RapportMoral {
            qui: c.nom().to_string(),
            declencheurs: raisons,
            test: None,
            moral: c.moral,
        })
    }

    /// Passe la main : renvoie les tests des mourants si le round se clôt, et les effets persistants qui mordent au
    /// début du tour suivant.
    pub fn finir_le_tour(&mut self) -> (Vec<(String, Resultat)>, Vec<RapportSauvegarde>) {
        let mourants = self.combat.fin_de_tour();
        let sauvegardes = std::mem::take(&mut self.combat.sauvegardes);
        (mourants, sauvegardes)
    }

    /// Joue les tours que l'IA mène, jusqu'au tour de quelqu'un qu'elle ne mène pas (le joueur) ou la fin du
    /// combat. `apres_chaque_tour` : appelée avec le combat et le rapport de chaque tour dès qu'il est joué.
    pub fn avancer(&mut self, mut apres_chaque_tour: Option<&mut ApresChaqueTour<'_>>) -> Vec<RapportTour> {
        let mut rapports = Vec::new();
        while self.fin() == Fin::EnCours {
            let Some(qui) = self.combat.au_tour_de() else {
                break;
            };
            if !self.combat.combattant(qui).is_some_and(|c| (self.mene)(c)) {
                break;
            }
            let Ok(rapport) = self.jouer_le_tour() else {
                break;
            };
            if let Some(rappel) = apres_chaque_tour.as_mut() {
                rappel(&self.combat, &rapport);
            }
            rapports.push(rapport);
        }
        rapports
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::combat::{A_PIED, FichePnj, OptionsCombat, Pion, ReserveCombattant, SEUIL_MENACE_FORTE};
    use crate::des::Des;
    use crate::equipement::{ARMES_A_DISTANCE, Arme, CORPS_A_CORPS, Munitions, Portee, Propriete};
    use crate::gains;
    use crate::grille::{Carte, Terrain, case, colonne_ligne};
    use crate::inventaire::ReservePnj;
    use crate::personnage::{Etat, creer_personnage};
    use crate::progression::tests::netrunner;
    use crate::resolution::{Degre, Difficulte, chance_de_reussite};
    use crate::vehicules::Engin;
    use crate::vehicules::tests::moto;
    use crate::{carte_combat, vue_combat};

    // --- Les combattants des tests Python (tests.test_combat) ---------------------------------------------------

    pub(crate) fn couteau() -> Arme {
        Arme::nouvelle("Couteau", CORPS_A_CORPS, "1d4", Portee::Contact)
    }

    pub(crate) fn pistolet() -> Arme {
        Arme {
            munitions: Some(Munitions::nouvelles(8, Recharge::Mineure)),
            ..Arme::nouvelle("Pistolet", ARMES_A_DISTANCE, "1d10", Portee::Courte)
        }
    }

    /// Le Netrunner : Dextérité 60, Esquive 50, Corps à corps 25, Armes à distance 50, Force 35, 8 PV.
    pub(crate) fn kaito_avec(arme: Option<Arme>) -> Combattant {
        Combattant::nouveau(creer_personnage(&netrunner()).unwrap(), "joueur", arme, None)
    }

    pub(crate) fn kaito() -> Combattant {
        kaito_avec(Some(pistolet()))
    }

    /// Un ennemi type : 45 % en combat, 10 PV, Dextérité 55.
    pub(crate) fn fiche_ganger(nom: &str) -> FichePnj {
        FichePnj {
            dexterite: 55,
            ..FichePnj::nouvelle(nom, 45, 10)
        }
    }

    pub(crate) fn ganger_avec(fiche: FichePnj, arme: Option<Arme>) -> Combattant {
        Combattant::nouveau(fiche, "ennemis", arme, None)
    }

    pub(crate) fn ganger() -> Combattant {
        ganger_avec(fiche_ganger("Ganger"), Some(couteau()))
    }

    fn nomme(nom: &str) -> Combattant {
        ganger_avec(fiche_ganger(nom), Some(couteau()))
    }

    fn rapide(fiche: FichePnj) -> FichePnj {
        FichePnj {
            dexterite: 70,
            ..fiche
        }
    }

    fn allie(pv: i32) -> Combattant {
        let fiche = FichePnj {
            pv,
            ..FichePnj::nouvelle("Allié", 40, 10)
        };
        Combattant::nouveau(fiche, "allies", Some(couteau()), None)
    }

    pub(crate) fn combat(des: &[u32], combattants: Vec<Combattant>) -> Combat {
        Combat::nouveau(Des::truques(des), combattants, OptionsCombat::default())
    }

    fn combat_avec(des: &[u32], combattants: Vec<Combattant>, options: OptionsCombat) -> Combat {
        Combat::nouveau(Des::truques(des), combattants, options)
    }

    fn tour_par_tour() -> OptionsCombat {
        OptionsCombat {
            tour_par_tour: true,
            ..OptionsCombat::default()
        }
    }

    fn en(decor: Decor) -> OptionsCombat {
        OptionsCombat {
            decor,
            ..OptionsCombat::default()
        }
    }

    /// Un combat sur une carte nue de 40 × 20 : places = (combattant, colonne, ligne).
    pub(crate) fn sur_carte(
        places: Vec<(Combattant, i32, i32)>,
        terrain: &[(Case, Terrain)],
        des: Des,
    ) -> Combat {
        let mut carte = Carte::nouvelle(40, 20, terrain.iter().copied().collect());
        carte.bords = [("joueurs".to_string(), 0), ("ennemis".to_string(), 39)]
            .into_iter()
            .collect();
        let mut combattants = Vec::new();
        for (i, (c, colonne, ligne)) in places.into_iter().enumerate() {
            carte
                .placer(&Pion::nouveau(i, c.nom()), case(colonne, ligne))
                .unwrap();
            combattants.push(c);
        }
        let options = OptionsCombat {
            carte: Some(carte),
            ..OptionsCombat::default()
        };
        Combat::nouveau(des, combattants, options)
    }

    fn erreur<T: std::fmt::Debug>(r: Result<T, ActionImpossible>) -> String {
        r.unwrap_err().0
    }

    fn decider(c: &mut Combat, qui: usize) -> Option<Action> {
        prochaine_action(c, qui, &Registre::nouveau(), &BTreeSet::new(), None)
    }

    fn decider_selon(c: &mut Combat, qui: usize, choix: Choix) -> Option<Action> {
        prochaine_action(c, qui, &Registre::nouveau(), &BTreeSet::new(), Some(choix))
    }

    fn gestes(rapport: &RapportTour) -> Vec<Geste> {
        rapport.evenements.iter().map(|e| e.action.geste).collect()
    }

    fn cibles(poids: &[(usize, i32)]) -> Vec<usize> {
        poids.iter().map(|(c, _)| *c).collect()
    }

    fn en_carte(poids: Vec<(usize, i32)>) -> BTreeMap<usize, i32> {
        poids.into_iter().collect()
    }

    fn defense(d: Defense) -> OptionsAttaque<'static> {
        OptionsAttaque {
            defense: Some(d),
            ..OptionsAttaque::default()
        }
    }

    fn rien() -> OptionsAttaque<'static> {
        OptionsAttaque::default()
    }

    // === test_combat_automatique.py : le décor et le couvert (7.2) ==================================================

    #[test]
    fn le_decor_par_defaut_est_encombre() {
        assert_eq!(combat(&[], vec![kaito(), ganger()]).decor, Decor::Encombre);
    }

    #[test]
    fn se_mettre_a_couvert_coute_un_deplacement() {
        for (decor, couvert) in [
            (Decor::Encombre, Couvert::Partiel),
            (Decor::Fortifie, Couvert::Lourd),
        ] {
            let mut c = combat_avec(&[], vec![kaito(), ganger()], en(decor));
            assert_eq!(c.se_mettre_a_couvert(1).unwrap(), couvert);
            assert_eq!(c.combattants[1].couvert, couvert);
            assert_eq!(c.combattants[1].budget.utilise(TypeAction::Deplacement), 1);
        }
    }

    #[test]
    fn un_decor_degage_refuse_le_couvert_et_ne_coute_rien() {
        let mut c = combat_avec(&[], vec![kaito(), ganger()], en(Decor::Degage));
        assert!(erreur(c.se_mettre_a_couvert(1)).contains("dégagé"));
        let g = &c.combattants[1];
        assert!(g.budget.utilise(TypeAction::Deplacement) == 0 && g.couvert == Couvert::Aucun);
    }

    #[test]
    fn le_couvert_pris_pese_sur_le_tireur() {
        let mut c = combat(&[90], vec![kaito(), ganger()]);
        c.se_mettre_a_couvert(1).unwrap();
        assert_eq!(c.attaquer(0, 1, rien()).unwrap().attaque.valeur, 50 - 20);
    }

    #[test]
    fn le_couvert_du_decor_et_celui_de_l_attaque_ne_se_cumulent_pas() {
        let mut c = combat(&[90], vec![kaito(), ganger()]);
        c.se_mettre_a_couvert(1).unwrap();
        let options = OptionsAttaque {
            couvert: Couvert::Lourd,
            ..OptionsAttaque::default()
        };
        // le plus fort des deux, pas −60
        assert_eq!(c.attaquer(0, 1, options).unwrap().attaque.valeur, 50 - 40);
    }

    #[test]
    fn tirer_ne_fait_pas_perdre_son_couvert() {
        let g = ganger_avec(fiche_ganger("Ganger"), Some(pistolet()));
        let mut c = combat(&[90], vec![kaito(), g]);
        c.se_mettre_a_couvert(1).unwrap();
        c.attaquer(1, 0, rien()).unwrap();
        assert_eq!(c.combattants[1].couvert, Couvert::Partiel);
    }

    #[test]
    fn se_deplacer_autrement_fait_perdre_son_couvert() {
        let mut c = combat(&[], vec![kaito(), ganger()]);
        c.se_mettre_a_couvert(1).unwrap();
        c.deplacer(1, None).unwrap();
        assert_eq!(c.combattants[1].couvert, Couvert::Aucun);
    }

    #[test]
    fn le_corps_a_corps_fait_perdre_le_couvert_aux_deux() {
        let mut c = combat(&[90], vec![kaito_avec(Some(couteau())), ganger()]);
        c.se_mettre_a_couvert(1).unwrap();
        c.combattants[0].couvert = Couvert::Partiel;
        c.attaquer(0, 1, rien()).unwrap();
        assert!(c.combattants[1].couvert == Couvert::Aucun && c.combattants[0].couvert == Couvert::Aucun);
    }

    #[test]
    fn le_couvert_ne_protege_pas_du_corps_a_corps() {
        let mut c = combat(&[90], vec![kaito_avec(Some(couteau())), ganger()]);
        c.se_mettre_a_couvert(1).unwrap();
        // Corps à corps 25, aucun malus de couvert
        assert_eq!(c.attaquer(0, 1, rien()).unwrap().attaque.valeur, 25);
    }

    // === La conséquence d'une maladresse (7.4) =======================================================================

    #[test]
    fn maladresse_1_ou_2_arme_lachee_reprise_par_une_action_mineure() {
        for d6 in [1, 2] {
            let mut c = combat(&[97, d6], vec![kaito(), ganger()]);
            let rapport = c.attaquer(1, 0, rien()).unwrap();
            assert_eq!(rapport.attaque.degre, Degre::Maladresse);
            assert!(c.combattants[1].arme.is_none() && c.combattants[1].arme_lachee == Some(couteau()));
            assert!(rapport.effets.iter().any(|e| e.contains("lâche")));
            let lachee = c.combattants[1].arme_lachee.clone();
            c.degainer(1, lachee, false).unwrap();
            let g = &c.combattants[1];
            assert!(g.arme == Some(couteau()) && g.arme_lachee.is_none());
            assert_eq!(g.budget.utilise(TypeAction::Mineure), 1);
        }
    }

    #[test]
    fn maladresse_3_ou_4_desequilibre_la_prochaine_defense_seulement() {
        for d6 in [3, 4] {
            let mut c = combat(&[97, d6, 20, 50, 2], vec![kaito_avec(Some(couteau())), ganger()]);
            let rapport = c.attaquer(1, 0, rien()).unwrap();
            assert!(
                c.combattants[1].desequilibre && rapport.effets.iter().any(|e| e.contains("Déséquilibre"))
            );
            let riposte = c.attaquer(0, 1, defense(Defense::Esquive)).unwrap(); // Esquive du ganger : 45, moins 20
            assert_eq!(riposte.defense.unwrap().valeur, 45 - 20);
            assert!(!c.combattants[1].desequilibre);
        }
    }

    #[test]
    fn maladresse_5_ou_6_enraye_une_arme_a_distance() {
        for d6 in [5, 6] {
            let mut c = combat(&[100, d6], vec![kaito(), ganger()]); // Armes à distance 50 : maladresse sur 100 seulement
            let rapport = c.attaquer(0, 1, rien()).unwrap();
            assert!(c.combattants[0].arme_enrayee == Some(pistolet()));
            assert!(rapport.effets.iter().any(|e| e.contains("enraye")));
            c.fin_de_round();
            assert!(erreur(c.attaquer(0, 1, rien())).contains("enrayée"));
            c.debloquer(0).unwrap();
            let k = &c.combattants[0];
            assert!(k.arme_enrayee.is_none() && k.budget.utilise(TypeAction::Mineure) == 1);
        }
    }

    #[test]
    fn maladresse_5_ou_6_au_corps_a_corps_arme_lachee() {
        for d6 in [5, 6] {
            let mut c = combat(&[97, d6], vec![kaito(), ganger()]);
            let rapport = c.attaquer(1, 0, rien()).unwrap();
            let g = &c.combattants[1];
            assert!(g.arme.is_none() && g.arme_lachee == Some(couteau()) && g.arme_enrayee.is_none());
            assert!(rapport.effets.iter().any(|e| e.contains("lâche")));
        }
    }

    #[test]
    fn une_arme_fragile_se_brise_et_le_d6_est_tire_en_plus() {
        let batte = Arme {
            proprietes: [Propriete::Fragile].into(),
            ..Arme::nouvelle("Batte fêlée", CORPS_A_CORPS, "1d6", Portee::Contact)
        };
        let mut c = combat(
            &[97, 4],
            vec![kaito(), ganger_avec(fiche_ganger("Ganger"), Some(batte))],
        );
        let rapport = c.attaquer(1, 0, rien()).unwrap();
        let g = &c.combattants[1];
        assert!(g.arme.is_none() && g.arme_lachee.is_none()); // brisée, pas lâchée
        assert!(g.desequilibre && rapport.effets.iter().any(|e| e.contains("se brise")));
    }

    #[test]
    fn sans_arme_en_main_une_arme_lachee_ne_change_rien() {
        let mut c = combat(&[97, 1], vec![kaito(), ganger_avec(fiche_ganger("Ganger"), None)]);
        let rapport = c.attaquer(1, 0, rien()).unwrap();
        let g = &c.combattants[1];
        assert!(g.arme.is_none() && g.arme_lachee.is_none() && rapport.effets.is_empty());
    }

    #[test]
    fn un_debloquage_sans_arme_enrayee_est_refuse() {
        let mut c = combat(&[], vec![kaito(), ganger()]);
        assert!(erreur(c.debloquer(0)).contains("pas enrayée"));
    }

    // === La défense et la difficulté par défaut (7.3) ================================================================

    #[test]
    fn la_defense_par_defaut_est_la_meilleure_des_deux() {
        let brute = FichePnj {
            competences: [("Esquive".to_string(), 30)].into_iter().collect(),
            ..FichePnj::nouvelle("Brute", 60, 10)
        };
        let c = combat(&[], vec![kaito(), ganger_avec(brute, Some(couteau()))]); // Kaito : Esquive 50, CàC 25
        assert_eq!(c.defense_par_defaut(0), Defense::Esquive);
        assert_eq!(c.defense_par_defaut(1), Defense::Riposte);
    }

    #[test]
    fn a_egalite_la_defense_par_defaut_est_l_esquive() {
        assert_eq!(
            combat(&[], vec![ganger()]).defense_par_defaut(0),
            Defense::Esquive
        ); // 45 et 45
    }

    #[test]
    fn la_difficulte_est_normale_contre_une_cible_qui_se_defend() {
        let c = combat(&[], vec![kaito(), ganger()]);
        assert_eq!(c.difficulte_contre(c.ordre[0]), Difficulte::Normale);
    }

    #[test]
    fn la_difficulte_est_facile_contre_une_cible_hors_jeu() {
        for etat in [Etat::Inconscient, Etat::Mourant, Etat::Stable] {
            let mut g = ganger();
            g.fiche.set_etat(etat);
            assert_eq!(
                combat(&[], vec![kaito(), g]).difficulte_contre(1),
                Difficulte::Facile
            );
        }
    }

    #[test]
    fn la_difficulte_est_facile_contre_une_cible_surprise_et_normale_ensuite() {
        let options = OptionsCombat {
            surpris: vec![1],
            ..OptionsCombat::default()
        };
        let mut c = combat_avec(&[], vec![kaito(), ganger()], options);
        assert_eq!(c.difficulte_contre(1), Difficulte::Facile);
        c.fin_de_round();
        assert_eq!(c.difficulte_contre(1), Difficulte::Normale);
    }

    #[test]
    fn attaquer_applique_la_difficulte_du_code_et_une_valeur_donnee_la_remplace() {
        let inconscient = || {
            let mut g = ganger();
            g.fiche.set_etat(Etat::Inconscient);
            g
        };
        let mut c = combat(&[90], vec![kaito(), inconscient()]);
        assert_eq!(c.attaquer(0, 1, rien()).unwrap().attaque.valeur, 50 + 20);
        let mut c = combat(&[90], vec![kaito(), inconscient()]);
        let options = OptionsAttaque {
            difficulte: Some(Difficulte::Difficile),
            ..OptionsAttaque::default()
        };
        assert_eq!(c.attaquer(0, 1, options).unwrap().attaque.valeur, 50 - 20);
    }

    // === Le bonus d'une réussite majeure (7.4) =======================================================================

    #[test]
    fn une_reussite_majeure_au_tir_n_offre_pas_de_choix_contre_un_ennemi_desarme() {
        let g = ganger_avec(fiche_ganger("Ganger"), None);
        assert_eq!(
            Combat::options_majeure(&kaito(), &g),
            vec![BonusMajeure::DeSupplementaire]
        );
    }

    #[test]
    fn une_reussite_majeure_peut_desarmer_un_ennemi_arme() {
        assert_eq!(
            Combat::options_majeure(&kaito(), &ganger()),
            vec![BonusMajeure::DeSupplementaire, BonusMajeure::Desarmer]
        );
    }

    #[test]
    fn au_corps_a_corps_on_peut_aussi_repousser() {
        assert_eq!(
            Combat::options_majeure(&kaito_avec(Some(couteau())), &ganger()),
            vec![
                BonusMajeure::DeSupplementaire,
                BonusMajeure::Desarmer,
                BonusMajeure::Repousser
            ]
        );
    }

    // === La chance de toucher, pour le menu du joueur ================================================================

    #[test]
    fn la_chance_de_reussite_compte_les_jets_qui_passent() {
        assert_eq!(chance_de_reussite(50, true), 50); // de 1 à 50 ; le 100 seul est une maladresse
        assert_eq!(chance_de_reussite(30, true), 30);
        assert_eq!(chance_de_reussite(0, true), 1); // un 01 réussit toujours
    }

    #[test]
    fn la_chance_de_toucher_suit_le_couvert_la_visee_et_la_difficulte() {
        let mut c = combat(&[], vec![kaito(), ganger()]);
        assert_eq!(c.chance_de_toucher(0, 1, Couvert::Aucun, A_PIED), 50);
        c.se_mettre_a_couvert(1).unwrap();
        assert_eq!(c.chance_de_toucher(0, 1, Couvert::Aucun, A_PIED), 30);
        c.combattants[0].vise = true;
        assert_eq!(c.chance_de_toucher(0, 1, Couvert::Aucun, A_PIED), 50);
        c.combattants[1].fiche.set_etat(Etat::Inconscient);
        // 50, couvert −20, visée +20, cible hors jeu +20
        assert_eq!(c.chance_de_toucher(0, 1, Couvert::Aucun, A_PIED), 70);
    }

    #[test]
    fn estimer_la_chance_ne_change_rien_au_combat() {
        let mut k = kaito();
        k.vise = true;
        let c = combat(&[], vec![k, ganger()]);
        c.chance_de_toucher(0, 1, Couvert::Aucun, A_PIED);
        assert!(c.combattants[0].vise && c.combattants[0].budget.utilise(TypeAction::Simple) == 0);
    }

    // === Le moral des ennemis (7.8) ==================================================================================

    fn ganger_pv(pv: i32, blessure_grave: bool) -> Combattant {
        let fiche = FichePnj {
            pv,
            blessure_grave,
            ..fiche_ganger("Ganger")
        };
        ganger_avec(fiche, Some(couteau()))
    }

    #[test]
    fn un_ennemi_en_pleine_forme_n_a_rien_a_tester() {
        let mut c = combat(&[], vec![kaito(), ganger()]);
        let g = c.ordre[1];
        assert!(c.declencheurs_de_moral(g).is_empty() && c.tester_moral(g).is_none());
    }

    #[test]
    fn la_moitie_des_pv_met_le_moral_a_l_epreuve_et_un_echec_fait_fuir() {
        let mut c = combat(&[90], vec![kaito(), ganger_pv(5, false)]);
        let rapport = c.tester_moral(1).unwrap();
        assert_eq!(rapport.declencheurs, ["la moitié de ses PV"]);
        assert_eq!(rapport.test.unwrap().valeur, 45);
        assert!(rapport.moral == Moral::EnFuite && c.combattants[1].moral == Moral::EnFuite);
    }

    #[test]
    fn un_test_reussi_garde_l_ennemi_au_combat() {
        let mut c = combat(&[20], vec![kaito(), ganger_pv(5, false)]);
        let rapport = c.tester_moral(1).unwrap();
        assert!(rapport.moral == Moral::Normal && c.combattants[1].moral == Moral::Normal);
    }

    #[test]
    fn chaque_declencheur_en_plus_donne_moins_20() {
        let g = ganger_avec(
            FichePnj {
                pv: 5,
                ..fiche_ganger("A")
            },
            Some(couteau()),
        );
        let mut mort = nomme("B");
        mort.fiche.set_etat(Etat::Inconscient);
        let mut c = combat(&[30], vec![kaito(), g, mort]);
        let rapport = c.tester_moral(1).unwrap();
        assert_eq!(
            rapport.declencheurs,
            ["la moitié de ses PV", "la moitié de son camp hors de combat"]
        );
        // 30 > 25
        assert!(rapport.test.unwrap().valeur == 45 - 20 && c.combattants[1].moral == Moral::EnFuite);
    }

    #[test]
    fn une_menace_forte_ou_elite_a_plus_20() {
        let chef = FichePnj {
            pv: 5,
            ..FichePnj::nouvelle("Chef", 75, 10)
        };
        let mut c = combat(&[90], vec![kaito(), ganger_avec(chef, Some(couteau()))]);
        let rapport = c.tester_moral(1).unwrap();
        // 90 passe sous 95 ; sans le bonus, non
        assert!(rapport.test.unwrap().valeur == 75 + 20 && rapport.moral == Moral::Normal);
    }

    #[test]
    fn une_blessure_grave_fait_se_rendre_au_lieu_de_fuir() {
        let mut c = combat(&[90], vec![kaito(), ganger_pv(4, true)]);
        let rapport = c.tester_moral(1).unwrap();
        assert!(rapport.declencheurs.iter().any(|d| d == "une blessure grave"));
        assert!(rapport.moral == Moral::Rendu && c.combattants[1].hors_combat());
    }

    #[test]
    fn un_ennemi_rendu_ne_se_defend_plus_et_ne_joue_plus() {
        let mut c = combat(&[90], vec![kaito(), ganger_pv(4, true)]);
        c.tester_moral(1);
        assert!(!c.peut_agir(1) && !c.peut_se_defendre(1));
        assert_eq!(c.difficulte_contre(1), Difficulte::Facile);
        assert!(c.actifs("ennemis").is_empty());
    }

    #[test]
    fn le_moral_d_un_personnage_joueur_n_est_pas_teste_ici() {
        let mut k = kaito();
        k.fiche.set_pv(1);
        assert!(combat(&[], vec![k, ganger()]).tester_moral(0).is_none());
    }

    #[test]
    fn un_ennemi_deja_en_fuite_n_est_pas_reteste() {
        let mut c = combat(&[90], vec![kaito(), ganger_pv(5, false)]);
        c.tester_moral(1);
        assert!(c.tester_moral(1).is_none());
    }

    #[test]
    fn l_ennemi_en_fuite_part_a_la_fin_de_son_prochain_tour_et_reste_une_cible_d_ici_la() {
        let mut c = combat_avec(&[90, 90], vec![kaito(), ganger_pv(5, false)], tour_par_tour());
        assert_eq!(c.au_tour_de(), Some(0));
        c.fin_de_tour();
        assert_eq!(c.au_tour_de(), Some(1));
        c.tester_moral(1); // il craque à son tour
        c.fin_de_tour(); // fin du tour où il a craqué : il est encore là
        assert!(c.combattants[1].moral == Moral::EnFuite && c.actifs("ennemis") == [1]);
        c.fin_de_tour(); // Kaito
        assert!(c.au_tour_de() == Some(1) && c.combattants[1].moral == Moral::EnFuite);
        c.fin_de_tour(); // fin de son prochain tour : il part
        assert!(c.combattants[1].moral == Moral::Parti && !c.peut_agir(1) && c.actifs("ennemis").is_empty());
    }

    #[test]
    fn on_ne_peut_plus_attaquer_celui_qui_a_quitte_le_combat() {
        let mut g = ganger();
        g.moral = Moral::Parti;
        assert!(erreur(combat(&[], vec![kaito(), g]).attaquer(0, 1, rien())).contains("quitté"));
    }

    #[test]
    fn le_seuil_de_menace_forte_suit_la_table_des_menaces() {
        let moyenne = gains::MENACES.iter().find(|m| m.0 == "moyenne").unwrap();
        assert_eq!(SEUIL_MENACE_FORTE, moyenne.1);
        assert_eq!(gains::menace(SEUIL_MENACE_FORTE).0, "moyenne");
        assert_eq!(gains::menace(SEUIL_MENACE_FORTE + 1).0, "forte");
    }

    // === test_combat_ia.py : le mode du combat =======================================================================

    #[test]
    fn un_combat_a_pied_ordinaire_est_mene_par_le_code() {
        let tireur = ganger_avec(fiche_ganger("Ganger"), Some(pistolet()));
        assert_eq!(
            choisir_mode(&[kaito(), ganger(), tireur], false),
            ModeCombat::APied
        );
    }

    #[test]
    fn une_arme_de_zone_laisse_le_combat_au_mj() {
        let grenade = Arme {
            zone: Some("petite".to_string()),
            usage_unique: true,
            ..Arme::nouvelle("Grenade", ARMES_A_DISTANCE, "2d6", Portee::Courte)
        };
        let g = ganger_avec(fiche_ganger("Ganger"), Some(grenade));
        assert_eq!(choisir_mode(&[kaito(), g], false), ModeCombat::Classique);
    }

    #[test]
    fn un_pnj_lanceur_de_sorts_laisse_le_combat_au_mj() {
        let mage = FichePnj {
            sorts: vec!["Boule de feu".to_string()],
            ..FichePnj::nouvelle("Mage", 30, 8)
        };
        let mage = Combattant::nouveau(mage, "ennemis", None, None);
        assert_eq!(choisir_mode(&[kaito(), mage], false), ModeCombat::Classique);
    }

    #[test]
    fn un_vehicule_laisse_le_combat_au_mj() {
        assert_eq!(choisir_mode(&[kaito(), ganger()], true), ModeCombat::Classique);
    }

    #[test]
    fn un_drone_laisse_le_combat_au_mj() {
        let mut drone = nomme("Drone");
        drone.drone = Some(Engin::nouveau(moto())); // seul compte qu'il y en ait un
        assert_eq!(choisir_mode(&[kaito(), drone], false), ModeCombat::Classique);
    }

    // === L'ordre des décisions (7.8) =================================================================================

    fn tireur() -> Combattant {
        ganger_avec(fiche_ganger("Ganger"), Some(pistolet()))
    }

    #[test]
    fn un_bretteur_attaque_sans_se_deplacer() {
        let mut c = combat(&[], vec![kaito(), ganger()]);
        assert_eq!(decider(&mut c, 1), Some(Action::attaquer(0)));
    }

    #[test]
    fn un_tireur_se_met_a_couvert_avant_de_tirer_dans_un_decor_encombre() {
        let mut c = combat(&[], vec![kaito(), tireur()]);
        assert_eq!(decider(&mut c, 1), Some(Action::simple(Geste::Couvert)));
        c.se_mettre_a_couvert(1).unwrap();
        // il vient de bouger : pas de visée ce round
        assert_eq!(decider(&mut c, 1), Some(Action::attaquer(0)));
    }

    #[test]
    fn un_tireur_tire_directement_dans_un_decor_degage() {
        let mut c = combat_avec(&[], vec![kaito(), tireur()], en(Decor::Degage));
        assert_eq!(decider(&mut c, 1), Some(Action::attaquer(0)));
    }

    #[test]
    fn un_tireur_deja_a_couvert_vise_puis_tire() {
        let mut g = tireur();
        g.couvert = Couvert::Partiel;
        let mut c = combat(&[], vec![kaito(), g]);
        assert_eq!(decider(&mut c, 1), Some(Action::simple(Geste::Viser)));
        c.viser(1).unwrap();
        assert_eq!(decider(&mut c, 1), Some(Action::attaquer(0)));
    }

    #[test]
    fn un_tireur_a_couvert_ne_se_deplace_pas_de_nouveau() {
        let mut g = tireur();
        g.couvert = Couvert::Lourd;
        let mut c = combat_avec(&[], vec![kaito(), g], en(Decor::Fortifie));
        assert_ne!(decider(&mut c, 1).unwrap().geste, Geste::Couvert);
    }

    #[test]
    fn un_chargeur_vide_se_recharge_avant_tout() {
        let mut g = tireur();
        g.munitions.insert("Pistolet".to_string(), 0);
        let mut c = combat(&[], vec![kaito(), g]);
        assert_eq!(decider(&mut c, 1), Some(Action::simple(Geste::Recharger)));
    }

    #[test]
    fn une_arme_lachee_se_ramasse_d_abord() {
        let mut c = combat(&[], vec![kaito(), ganger()]);
        c.combattants[1].arme = None;
        c.combattants[1].arme_lachee = Some(couteau());
        assert_eq!(decider(&mut c, 1), Some(Action::simple(Geste::Ramasser)));
        let lachee = c.combattants[1].arme_lachee.clone();
        c.degainer(1, lachee, false).unwrap();
        assert_eq!(decider(&mut c, 1), Some(Action::attaquer(0)));
    }

    #[test]
    fn une_arme_enrayee_se_debloque_d_abord() {
        let mut g = tireur();
        g.arme_enrayee = Some(pistolet());
        let mut c = combat(&[], vec![kaito(), g]);
        assert_eq!(decider(&mut c, 1), Some(Action::simple(Geste::Debloquer)));
    }

    #[test]
    fn un_fuyard_court_sans_attaquer_et_n_a_que_deux_deplacements() {
        let mut c = combat(&[], vec![kaito(), ganger()]);
        c.combattants[1].moral = Moral::EnFuite;
        assert_eq!(decider(&mut c, 1), Some(Action::simple(Geste::Fuir)));
        c.deplacer(1, None).unwrap();
        assert_eq!(decider(&mut c, 1), Some(Action::simple(Geste::Fuir)));
        c.deplacer(1, None).unwrap();
        assert_eq!(decider(&mut c, 1), None);
    }

    #[test]
    fn un_ennemi_rendu_ou_parti_ne_fait_rien() {
        for moral in [Moral::Rendu, Moral::Parti] {
            let mut g = ganger();
            g.moral = moral;
            assert_eq!(decider(&mut combat(&[], vec![kaito(), g]), 1), None);
        }
    }

    #[test]
    fn une_fois_l_action_simple_depensee_le_tour_est_fini() {
        let mut c = combat(&[], vec![kaito(), ganger()]);
        c.action_simple(1).unwrap();
        assert_eq!(decider(&mut c, 1), None);
    }

    #[test]
    fn un_geste_interdit_par_le_moteur_n_est_pas_retente() {
        let mut g = tireur();
        g.munitions.insert("Pistolet".to_string(), 0);
        let mut c = combat(&[], vec![kaito(), g]);
        let interdits = BTreeSet::from([Geste::Recharger]);
        assert_eq!(
            prochaine_action(&mut c, 1, &Registre::nouveau(), &interdits, None),
            None
        );
    }

    #[test]
    fn sans_adversaire_en_lice_on_ne_fait_rien() {
        let mut k = kaito();
        k.fiche.set_etat(Etat::Inconscient);
        assert_eq!(decider(&mut combat(&[], vec![k, ganger()]), 1), None);
    }

    // === Le choix de la cible (7.8) ==================================================================================

    #[test]
    fn une_cible_pese_1_et_3_sous_la_moitie_de_ses_pv() {
        let c = combat(&[], vec![kaito(), allie(4), ganger()]);
        let attendu = BTreeMap::from([(0, 1), (1, 3)]);
        assert_eq!(en_carte(poids_des_cibles(&c, 2, &Registre::nouveau())), attendu);
    }

    #[test]
    fn la_moitie_exacte_des_pv_n_est_pas_sous_la_moitie() {
        let c = combat(&[], vec![kaito(), allie(5), ganger()]);
        assert_eq!(en_carte(poids_des_cibles(&c, 2, &Registre::nouveau()))[&1], 1);
    }

    #[test]
    fn qui_m_a_blesse_au_round_precedent_pese_un_de_plus() {
        let c = combat(&[], vec![kaito(), nomme("Alpha"), nomme("Bravo")]);
        let mut registre = Registre::nouveau();
        registre.blessures.insert((0, 1));
        registre.ouvrir(2); // le round suivant : ce qui s'est passé devient la revanche
        assert_eq!(en_carte(poids_des_cibles(&c, 1, &registre))[&0], 2);
        assert_eq!(en_carte(poids_des_cibles(&c, 2, &registre))[&0], 1); // Bravo n'a pas été blessé
        registre.ouvrir(3); // et une revanche n'a qu'un round
        assert_eq!(en_carte(poids_des_cibles(&c, 1, &registre))[&0], 1);
    }

    #[test]
    fn un_inconscient_n_est_pas_une_cible_tant_qu_un_actif_reste() {
        let mut a_terre = allie(10);
        a_terre.fiche.set_etat(Etat::Inconscient);
        let c = combat(&[], vec![kaito(), a_terre, ganger()]);
        assert_eq!(cibles(&poids_des_cibles(&c, 2, &Registre::nouveau())), [0]);
    }

    #[test]
    fn un_fuyard_reste_une_cible_mais_pas_un_ennemi_parti_ou_rendu() {
        let mut c = combat(&[], vec![kaito(), ganger()]);
        c.combattants[1].moral = Moral::EnFuite;
        assert_eq!(cibles(&poids_des_cibles(&c, 0, &Registre::nouveau())), [1]);
        c.combattants[1].moral = Moral::Parti;
        assert!(poids_des_cibles(&c, 0, &Registre::nouveau()).is_empty());
    }

    #[test]
    fn pas_plus_de_deux_attaquants_par_cible_sauf_cible_unique() {
        let c = combat(
            &[],
            vec![
                kaito(),
                allie(10),
                nomme("Alpha"),
                nomme("Bravo"),
                nomme("Charlie"),
            ],
        );
        let mut registre = Registre::nouveau();
        registre.attaquants.insert(0, BTreeSet::from([2, 3]));
        assert_eq!(cibles(&poids_des_cibles(&c, 4, &registre)), [1]); // Kaito est pris à deux
        registre.attaquants.insert(1, BTreeSet::from([2, 3]));
        let toutes: BTreeSet<usize> = cibles(&poids_des_cibles(&c, 4, &registre)).into_iter().collect();
        assert_eq!(toutes, BTreeSet::from([0, 1])); // tous pris : on revient au choix libre
        let seul = combat(&[], vec![kaito(), ganger()]);
        registre.attaquants = IndexMap::from([(0, BTreeSet::from([2, 3]))]);
        assert_eq!(cibles(&poids_des_cibles(&seul, 1, &registre)), [0]); // cible unique : le plafond saute
    }

    #[test]
    fn le_tirage_pondere_suit_les_poids() {
        let mut c = combat(&[1, 2, 3, 4], vec![kaito(), ganger()]);
        let poids = [(0, 1), (1, 3)];
        let tirages: Vec<Option<usize>> = (0..4).map(|_| tirer_la_cible(&mut c, &poids)).collect();
        assert_eq!(tirages, [Some(0), Some(1), Some(1), Some(1)]);
    }

    #[test]
    fn une_cible_unique_se_choisit_sans_lancer_de_de() {
        let mut c = combat(&[], vec![kaito(), ganger()]);
        assert_eq!(tirer_la_cible(&mut c, &[(0, 3)]), Some(0));
    }

    // === La boucle des tours =========================================================================================

    fn ganger_rapide() -> Combattant {
        ganger_avec(rapide(fiche_ganger("Ganger")), Some(couteau())) // le ganger joue avant Kaito
    }

    fn tireur_rapide() -> Combattant {
        ganger_avec(rapide(fiche_ganger("Ganger")), Some(pistolet()))
    }

    fn eprouve(blessure_grave: bool) -> Combattant {
        let fiche = FichePnj {
            pv: 4, // 4 PV sur 10 : sous la moitié
            blessure_grave,
            ..rapide(fiche_ganger("Ganger"))
        };
        ganger_avec(fiche, Some(couteau()))
    }

    fn auto(des: &[u32], combattants: Vec<Combattant>) -> CombatAuto<'static> {
        CombatAuto::nouveau(combat_avec(des, combattants, tour_par_tour()))
    }

    #[test]
    fn un_tour_de_bretteur_une_attaque_puis_la_main_passe() {
        // attaque ratée (45 %), puis la défense de Kaito
        let mut a = auto(&[90, 50], vec![kaito(), ganger_rapide()]);
        let rapport = a.jouer_le_tour().unwrap();
        assert_eq!(gestes(&rapport), [Geste::Attaquer]);
        assert_eq!(rapport.evenements[0].attaque.as_ref().unwrap().cible, "Kaito");
        assert_eq!(a.combat.au_tour_de(), Some(0));
    }

    #[test]
    fn un_tireur_a_couvert_enchaine_couvert_et_tir() {
        let mut a = auto(&[90], vec![kaito(), tireur_rapide()]); // un tir de loin : pas de défense
        let rapport = a.jouer_le_tour().unwrap();
        assert_eq!(gestes(&rapport), [Geste::Couvert, Geste::Attaquer]);
        assert_eq!(a.combat.combattants[1].couvert, Couvert::Partiel);
    }

    #[test]
    fn un_tireur_a_sec_recharge_et_tire_dans_le_meme_tour() {
        let mut g = tireur_rapide();
        g.munitions.insert("Pistolet".to_string(), 0);
        g.couvert = Couvert::Partiel;
        let mut a = auto(&[90], vec![kaito(), g]);
        // recharge mineure : elle prend la place de la visée
        assert_eq!(
            gestes(&a.jouer_le_tour().unwrap()),
            [Geste::Recharger, Geste::Attaquer]
        );
        assert_eq!(a.combat.combattants[1].munitions_restantes(), Some(7));
    }

    #[test]
    fn un_ennemi_eprouve_teste_son_moral_et_s_enfuit_sans_attaquer() {
        let mut a = auto(&[99], vec![kaito(), eprouve(false)]); // le test de moral est raté
        let rapport = a.jouer_le_tour().unwrap();
        assert_eq!(rapport.moral.as_ref().unwrap().moral, Moral::EnFuite);
        assert_eq!(gestes(&rapport), [Geste::Fuir, Geste::Fuir]);
        assert_eq!(a.combat.combattants[1].moral, Moral::EnFuite);
    }

    #[test]
    fn un_fuyard_quitte_le_combat_a_la_fin_de_son_prochain_tour() {
        let mut a = auto(&[99], vec![kaito(), eprouve(false)]);
        a.jouer_le_tour().unwrap();
        a.combat.fin_de_tour(); // le tour de Kaito
        // on peut encore le frapper
        assert!(a.combat.combattants[1].moral == Moral::EnFuite && a.fin() == Fin::EnCours);
        a.jouer_le_tour().unwrap();
        assert!(a.combat.combattants[1].moral == Moral::Parti && a.fin() == Fin::Victoire);
    }

    #[test]
    fn un_blesse_grave_qui_craque_se_rend_et_ne_fait_rien() {
        let mut a = auto(&[99], vec![kaito(), eprouve(true)]);
        let rapport = a.jouer_le_tour().unwrap();
        assert_eq!(a.combat.combattants[1].moral, Moral::Rendu);
        assert!(rapport.passe() && rapport.moral.unwrap().moral == Moral::Rendu);
    }

    #[test]
    fn un_ennemi_qui_tient_son_moral_se_bat() {
        // moral réussi, attaque ratée, défense
        let mut a = auto(&[10, 90, 50], vec![kaito(), eprouve(false)]);
        let rapport = a.jouer_le_tour().unwrap();
        assert_eq!(rapport.moral.as_ref().unwrap().moral, Moral::Normal);
        assert_eq!(gestes(&rapport), [Geste::Attaquer]);
    }

    #[test]
    fn une_arme_que_le_moteur_refuse_ne_bloque_pas_le_tour() {
        let mut g = tireur_rapide();
        let mut reserve = ReservePnj::nouvelle(Some(&pistolet()), 0);
        reserve.cartouches = 0;
        g.reserve = Some(ReserveCombattant::Pnj(reserve));
        g.munitions.insert("Pistolet".to_string(), 0);
        let mut a = auto(&[], vec![kaito(), g]);
        assert!(a.jouer_le_tour().unwrap().passe()); // plus rien à recharger : il passe, sans erreur
    }

    #[test]
    fn la_boucle_s_arrete_au_tour_du_joueur() {
        let mut a = auto(&[90, 50], vec![kaito(), ganger_rapide()]);
        let rapports = a.avancer(None);
        let qui: Vec<usize> = rapports.iter().map(|r| r.qui).collect();
        assert!(qui == [1] && a.combat.au_tour_de() == Some(0));
    }

    #[test]
    fn la_boucle_rend_compte_de_chaque_tour_des_qu_il_est_joue() {
        let mut a = auto(&[90, 50], vec![kaito(), ganger_rapide()]);
        let mut vus = Vec::new();
        let mut rappel = |c: &Combat, r: &RapportTour| vus.push((r.qui, c.au_tour_de()));
        a.avancer(Some(&mut rappel));
        assert_eq!(vus, [(1, Some(0))]); // le tour du ganger, la main déjà passée à Kaito
    }

    #[test]
    fn le_plan_du_round_fait_fuir_un_pnj_eprouve_sans_test_mais_pas_un_pnj_indemne() {
        let plan = |c: &Combat, _: &Registre| -> Option<Plan> {
            let ennemis = c
                .ordre
                .iter()
                .copied()
                .filter(|&i| c.combattants[i].camp == "ennemis");
            Some(
                ennemis
                    .map(|i| (i, Choix::nouveau(Intention::Fuir, None)))
                    .collect(),
            )
        };
        // 4 PV sur 10 : un déclencheur ; le test de moral réussit (10), puis il fuit de son plein gré
        let mut a = auto(&[10], vec![kaito(), eprouve(false)]).avec_planificateur(plan);
        let rapport = a.jouer_le_tour().unwrap();
        let moral = rapport.moral.as_ref().unwrap();
        assert!(moral.test.is_none() && moral.moral == Moral::EnFuite);
        assert_eq!(gestes(&rapport), [Geste::Fuir, Geste::Fuir]);
        // indemne : pas de déclencheur, le plan ne peut pas le faire fuir ; il se bat
        let mut a = auto(&[90, 50], vec![kaito(), ganger_rapide()]).avec_planificateur(plan);
        let rapport = a.jouer_le_tour().unwrap();
        assert!(rapport.moral.is_none() && gestes(&rapport) == [Geste::Attaquer]);
    }

    #[test]
    fn la_boucle_n_a_rien_a_jouer_quand_le_joueur_ouvre_le_round() {
        assert!(auto(&[], vec![kaito(), ganger()]).avancer(None).is_empty());
    }

    #[test]
    fn la_boucle_peut_mener_tout_le_monde_jusqu_a_la_fin() {
        // au corps à corps, chaque attaque lance l'attaque puis la défense
        let des: Vec<u32> = [90, 50].repeat(70);
        let mut a = auto(&des, vec![kaito_avec(Some(couteau())), ganger()]).menant(|_| true);
        a.avancer(None); // tout le monde rate : le combat s'essouffle
        assert!(a.fin() == Fin::Essouffle && a.combat.round > ROUNDS_MAX);
    }

    #[test]
    fn le_registre_se_souvient_de_qui_a_attaque_qui_et_l_oublie_au_round_suivant() {
        let mut a = auto(&[90, 50], vec![kaito(), ganger_rapide()]);
        a.jouer_le_tour().unwrap();
        assert_eq!(a.registre.attaquants[&0], BTreeSet::from([1]));
        a.registre.ouvrir(2);
        assert!(a.registre.attaquants.is_empty());
    }

    #[test]
    fn le_registre_note_un_coup_qui_blesse() {
        // le ganger touche (40), Kaito rate sa défense (90), 1d4
        let mut a = auto(&[40, 90, 3], vec![kaito(), ganger_rapide()]);
        a.jouer_le_tour().unwrap();
        assert!(a.registre.blessures.contains(&(1, 0)));
    }

    #[test]
    fn le_registre_note_une_riposte_qui_blesse_l_attaquant() {
        let fiche = FichePnj {
            competences: [(CORPS_A_CORPS.to_string(), 70)].into_iter().collect(),
            ..fiche_ganger("Rapide")
        };
        // Kaito touche (10), la riposte est un critique (5), et un test de Constitution
        let mut c = combat(
            &[10, 5, 10],
            vec![kaito_avec(Some(couteau())), ganger_avec(fiche, Some(couteau()))],
        );
        assert_eq!(c.defense_par_defaut(1).valeur(), "riposte");
        let mut registre = Registre::nouveau();
        let rapport = c.attaquer(0, 1, defense(c.defense_par_defaut(1))).unwrap();
        registre.noter(0, 1, &rapport);
        assert_eq!(registre.blessures, BTreeSet::from([(1, 0)])); // c'est le défenseur qui a blessé
    }

    // === La fin du combat ============================================================================================

    fn fin_de(combattants: Vec<Combattant>) -> Fin {
        CombatAuto::nouveau(combat(&[], combattants)).fin()
    }

    #[test]
    fn le_combat_continue_tant_que_les_deux_camps_tiennent() {
        assert_eq!(fin_de(vec![kaito(), ganger()]), Fin::EnCours);
    }

    #[test]
    fn victoire_quand_plus_aucun_ennemi_n_est_debout() {
        for etat in [Etat::Inconscient, Etat::Mourant, Etat::Mort] {
            let mut g = ganger();
            g.fiche.set_etat(etat);
            assert_eq!(fin_de(vec![kaito(), g]), Fin::Victoire);
        }
    }

    #[test]
    fn victoire_quand_les_ennemis_sont_partis_ou_rendus() {
        for moral in [Moral::Parti, Moral::Rendu] {
            let mut g = ganger();
            g.moral = moral;
            assert_eq!(fin_de(vec![kaito(), g]), Fin::Victoire);
        }
    }

    #[test]
    fn defaite_quand_plus_personne_ne_tient_du_cote_du_joueur() {
        let mut k = kaito();
        k.fiche.set_etat(Etat::Inconscient);
        assert_eq!(fin_de(vec![k, ganger()]), Fin::Defaite);
    }

    #[test]
    fn un_allie_debout_garde_le_combat_ouvert() {
        let mut k = kaito();
        k.fiche.set_etat(Etat::Inconscient);
        assert_eq!(fin_de(vec![k, allie(10), ganger()]), Fin::EnCours);
    }

    #[test]
    fn un_neutre_ne_compte_pour_personne() {
        let passant = || Combattant::nouveau(FichePnj::nouvelle("Passant", 20, 8), "neutres", None, None);
        let mut g = ganger();
        g.fiche.set_etat(Etat::Inconscient);
        assert_eq!(fin_de(vec![kaito(), g.clone(), passant()]), Fin::Victoire);
        let c = combat(&[], vec![kaito(), g, passant()]);
        assert!(poids_des_cibles(&c, 2, &Registre::nouveau()).is_empty());
    }

    #[test]
    fn un_ennemi_en_fuite_garde_le_combat_ouvert_jusqu_a_son_depart() {
        let mut g = ganger();
        g.moral = Moral::EnFuite;
        assert_eq!(fin_de(vec![kaito(), g]), Fin::EnCours);
    }

    // === test_combat_sur_carte.py : l'IA sur la carte (7.11) =========================================================

    fn carte_nue(places: Vec<(Combattant, i32, i32)>) -> Combat {
        sur_carte(places, &[], Des::truques(&[]))
    }

    #[test]
    fn un_bretteur_loin_avance_jusqu_au_contact_s_il_le_peut() {
        let mut c = carte_nue(vec![(kaito(), 2, 5), (ganger(), 8, 5)]);
        let a = decider(&mut c, 1).unwrap();
        assert!(a.geste == Geste::SeDeplacer && distance(a.vers.unwrap(), case(2, 5)) == 1);
    }

    #[test]
    fn un_bretteur_trop_loin_se_rapproche_puis_repart_d_un_second_deplacement() {
        let mut c = carte_nue(vec![(kaito(), 2, 5), (ganger(), 20, 5)]);
        let premier = decider(&mut c, 1).unwrap();
        assert!(premier.geste == Geste::SeDeplacer && distance(premier.vers.unwrap(), case(2, 5)) == 12);
        c.deplacer(1, premier.vers).unwrap();
        let second = decider(&mut c, 1).unwrap();
        assert!(second.geste == Geste::SeDeplacer && distance(second.vers.unwrap(), case(2, 5)) == 6);
    }

    #[test]
    fn un_bretteur_au_contact_frappe() {
        let mut c = carte_nue(vec![(kaito(), 2, 5), (ganger(), 3, 5)]);
        assert_eq!(decider(&mut c, 1), Some(Action::attaquer(0)));
    }

    #[test]
    fn un_tireur_a_portee_se_poste_derriere_un_obstacle_qui_garde_sa_cible_en_vue() {
        let places = vec![(kaito(), 2, 5), (tireur(), 9, 5)];
        let mut c = sur_carte(places, &[(case(8, 4), Terrain::Bas)], Des::truques(&[]));
        let carte = c.carte.as_ref().unwrap();
        // à découvert là où il est
        assert_eq!(
            carte.abri(&Pion::nouveau(0, ""), &Pion::nouveau(1, "")).unwrap(),
            Abri::Aucun
        );
        let a = decider(&mut c, 1).unwrap();
        assert_eq!(a.geste, Geste::SeDeplacer);
        let vers = a.vers.unwrap();
        let carte = c.carte.as_ref().unwrap();
        assert!(carte.abri_entre(case(2, 5), vers).valeur() >= 1 && distance(vers, case(2, 5)) <= 8);
    }

    #[test]
    fn un_tireur_a_couvert_qui_n_a_pas_bouge_vise_puis_tire() {
        let places = vec![(kaito(), 2, 5), (tireur(), 8, 5)];
        let mut c = sur_carte(places, &[(case(7, 5), Terrain::Bas)], Des::truques(&[]));
        assert_eq!(decider(&mut c, 1).unwrap().geste, Geste::Viser);
        c.viser(1).unwrap();
        assert_eq!(decider(&mut c, 1).unwrap().geste, Geste::Attaquer);
    }

    #[test]
    fn un_tireur_hors_de_portee_va_a_une_position_de_tir() {
        let mut c = carte_nue(vec![(kaito(), 2, 5), (tireur(), 14, 5)]);
        let a = decider(&mut c, 1).unwrap();
        assert!(a.geste == Geste::SeDeplacer && distance(a.vers.unwrap(), case(2, 5)) <= 8);
    }

    #[test]
    fn un_fuyard_gagne_le_bord() {
        let mut c = carte_nue(vec![(kaito(), 2, 5), (ganger(), 30, 5)]);
        c.combattants[1].moral = Moral::EnFuite;
        let a = decider(&mut c, 1).unwrap();
        assert!(a.geste == Geste::Fuir && a.vers.is_some());
        let bord = c.carte.as_ref().unwrap().cases_du_bord();
        let reste = |x: Case| bord.iter().map(|&b| distance(x, b)).min().unwrap();
        assert!(reste(a.vers.unwrap()) < reste(case(30, 5)));
    }

    #[test]
    fn le_plan_s_abriter_mene_derriere_un_obstacle() {
        let places = vec![(kaito(), 2, 5), (tireur(), 9, 5)];
        let mut c = sur_carte(places, &[(case(8, 4), Terrain::Bas)], Des::truques(&[]));
        let a = decider_selon(&mut c, 1, Choix::nouveau(Intention::SAbriter, None)).unwrap();
        let carte = c.carte.as_ref().unwrap();
        assert!(a.geste == Geste::SeDeplacer && carte.abri_entre(case(2, 5), a.vers.unwrap()).valeur() >= 1);
    }

    #[test]
    fn le_plan_attaquer_une_cible_hors_de_portee_laisse_l_ia_decider() {
        let mut c = carte_nue(vec![(kaito(), 2, 5), (tireur(), 14, 5)]);
        let a = decider_selon(&mut c, 1, Choix::nouveau(Intention::Attaquer, Some(0))).unwrap();
        assert_eq!(a.geste, Geste::SeDeplacer); // l'IA s'approche au lieu d'un tir impossible
    }

    #[test]
    fn un_combat_entier_sur_chaque_lieu_se_termine() {
        for lieu in carte_combat::LIEUX {
            for graine in 0..5 {
                let mut des = Des::avec_graine(graine);
                let tireur = ganger_avec(fiche_ganger("Tireur"), Some(pistolet()));
                let combattants = vec![kaito(), ganger(), tireur];
                let pions: Vec<Pion> = combattants
                    .iter()
                    .enumerate()
                    .map(|(i, c)| Pion::nouveau(i, c.nom()))
                    .collect();
                let carte =
                    carte_combat::ouvrir(lieu, Decor::Encombre, &mut des, &pions[..1], &pions[1..], false)
                        .unwrap();
                let options = OptionsCombat {
                    tour_par_tour: true,
                    carte: Some(carte),
                    ..OptionsCombat::default()
                };
                let mut a = CombatAuto::nouveau(Combat::nouveau(des, combattants, options)).menant(|_| true);
                while a.fin() == Fin::EnCours {
                    if a.avancer(None).is_empty() {
                        break;
                    }
                }
                assert_ne!(a.fin(), Fin::EnCours, "{lieu} {graine}");
            }
        }
    }

    // --- Les sorts sur la carte ------------------------------------------------------------------------------------

    #[test]
    fn un_sort_porte_vingt_cases_avec_la_ligne_de_tir() {
        let mut c = carte_nue(vec![(kaito(), 0, 5), (ganger(), 20, 5)]);
        assert_eq!(c.raison_de_ne_pas_lancer(0, 1), None);
        let pion = Pion::nouveau(1, "Ganger");
        let carte = c.carte.as_mut().unwrap();
        carte.positions.insert(pion.clone(), case(21, 5));
        assert!(
            c.raison_de_ne_pas_lancer(0, 1)
                .unwrap()
                .contains("hors de portée d'un sort")
        );
        let carte = c.carte.as_mut().unwrap();
        carte.positions.insert(pion, case(6, 5));
        carte.terrain.insert(case(3, 5), Terrain::Plein);
        assert!(
            c.raison_de_ne_pas_lancer(0, 1)
                .unwrap()
                .contains("coupe la ligne")
        );
        assert_eq!(c.raison_de_ne_pas_lancer(0, 0), None); // sur soi-même
    }

    #[test]
    fn le_couvert_d_un_sort_vient_de_la_carte() {
        let places = vec![(kaito(), 0, 5), (ganger(), 6, 5)];
        let c = sur_carte(places, &[(case(5, 5), Terrain::Bas)], Des::truques(&[]));
        assert_eq!(c.couvert_du_sort(0, 1), Couvert::Partiel);
        let sans_carte = combat(&[], vec![kaito(), ganger()]);
        // sans carte : son couvert à lui
        assert_eq!(
            sans_carte.couvert_du_sort(0, 1),
            sans_carte.combattants[1].couvert
        );
    }

    // --- Non-régression : ce que l'essai de combats complets a trouvé ----------------------------------------------

    #[test]
    fn un_bretteur_qui_a_deja_frappe_garde_sa_place() {
        let mut c = sur_carte(
            vec![(kaito(), 2, 5), (ganger(), 3, 5)],
            &[],
            Des::truques(&[90, 90]),
        );
        c.attaquer(1, 0, rien()).unwrap();
        // il lui reste un déplacement, mais quelqu'un est à sa portée
        assert_eq!(decider(&mut c, 1), None);
    }

    // === Des combats complets à graine : les mêmes choix que le Python =================================================

    /// La trace des combats joués par le script de référence (`reference_combat_auto.py`, hors du dépôt) avec le
    /// moteur Python de la 0.3 : deux voyous contre Kaito, sans carte et sur chaque lieu, avec moral, fuite,
    /// réactions du joueur et plan du round ; et la vue de la page à chaque tour de Kaito.
    const REFERENCE: &str = include_str!("../tests/donnees/combat_auto/combats-automatiques.txt");
    const GRAINES_SANS_CARTE: [i128; 4] = [1, 2, 3, 4];
    const GRAINES_SUR_CARTE: [i128; 3] = [1, 2, 3];
    const DECORS: [Decor; 3] = [Decor::Degage, Decor::Encombre, Decor::Fortifie];

    fn res(r: Option<&Resultat>) -> String {
        r.map_or("-".to_string(), |r| {
            format!("{}/{}:{}", r.jet, r.valeur, r.degre.libelle())
        })
    }

    fn bl(b: Option<&crate::combat::RapportBlessure>) -> String {
        b.map_or("-".to_string(), |b| {
            format!(
                "{}:{}:{}>{}:{}:{}:{}:{}",
                b.victime,
                b.degats,
                b.pv_avant,
                b.pv_apres,
                b.etat.valeur(),
                u8::from(b.blessure_grave),
                res(b.test_constitution.as_ref()),
                u8::from(b.mort_instantanee)
            )
        })
    }

    fn att(r: &RapportAttaque) -> String {
        format!(
            "attaque {}>{} {} def={} {} touche={} brut={} prot={} {} [{}]",
            r.attaquant,
            r.cible,
            res(Some(&r.attaque)),
            res(r.defense.as_ref()),
            r.issue.valeur(),
            r.touche.as_deref().unwrap_or("-"),
            r.degats_bruts,
            r.protection,
            bl(r.blessure.as_ref()),
            r.effets.join(" | ")
        )
    }

    fn point(c: Option<Case>) -> String {
        c.map_or("-".to_string(), |c| {
            let (colonne, ligne) = colonne_ligne(c);
            format!("{colonne},{ligne}")
        })
    }

    fn terrain(carte: &Carte<Pion>) -> String {
        let mut cases: Vec<(i32, i32, &str)> = carte
            .terrain
            .iter()
            .map(|(&c, t)| {
                let (colonne, ligne) = colonne_ligne(c);
                (colonne, ligne, t.valeur())
            })
            .collect();
        cases.sort();
        let textes: Vec<String> = cases.iter().map(|(a, b, t)| format!("{a},{b},{t}")).collect();
        textes.join(";")
    }

    /// Le joueur riposte toujours, et prend le dernier bonus offert.
    struct Tranchees;

    impl Reactions for Tranchees {
        fn defense(&mut self, _combat: &Combat, _attaquant: usize, _cible: usize) -> Option<Defense> {
            Some(Defense::Riposte)
        }

        fn bonus_majeure(
            &mut self,
            _s: &Combattant,
            _v: &Combattant,
            options: &[BonusMajeure],
        ) -> BonusMajeure {
            options.last().copied().unwrap_or_default()
        }
    }

    /// Un plan sans dé, qui tourne sur la liste fermée des intentions selon le round.
    fn planificateur(combat: &Combat, _registre: &Registre) -> Option<Plan> {
        let joueur = combat
            .ordre
            .iter()
            .copied()
            .find(|&i| combat.combattants[i].camp == "joueur")?;
        let ennemis = combat
            .ordre
            .iter()
            .copied()
            .filter(|&i| combat.combattants[i].camp == "ennemis");
        let mut plan = Plan::new();
        for (n, c) in ennemis.enumerate() {
            let rang = (combat.round as usize + 2 * n) % Intention::TOUTES.len();
            let intention = Intention::TOUTES[rang];
            plan.insert(
                c,
                Choix::nouveau(intention, intention.veut_une_cible().then_some(joueur)),
            );
        }
        Some(plan)
    }

    fn derringer() -> Arme {
        Arme {
            munitions: Some(Munitions::nouvelles(2, Recharge::Simple)),
            ..Arme::nouvelle("Derringer", ARMES_A_DISTANCE, "1d6", Portee::Courte)
        }
    }

    fn voyous(avec_reserve: bool) -> (Combattant, Combattant) {
        let voyou = ganger_avec(fiche_ganger("Voyou"), Some(couteau()));
        let fiche = FichePnj {
            dexterite: 62,
            perception: 40,
            ..FichePnj::nouvelle("Tireur", 40, 9)
        };
        let mut tireur = ganger_avec(fiche, Some(derringer()));
        if avec_reserve {
            tireur.reserve = Some(ReserveCombattant::Pnj(ReservePnj::nouvelle(
                Some(&derringer()),
                1,
            )));
        }
        (voyou, tireur)
    }

    fn destinations(combat: &Combat, k: usize) -> Vec<(String, Case)> {
        if combat.position(k).is_none() {
            return Vec::new();
        }
        let mut liste = Vec::new();
        for &e in &combat.ordre {
            if combat.combattants[e].camp != "ennemis" || combat.position(e).is_none() {
                continue;
            }
            let nom = combat.combattants[e].nom();
            for (libelle, vers) in [
                (
                    format!("Au contact de {nom}"),
                    deplacements::vers_le_contact(combat, k, e),
                ),
                (
                    format!("Au plus près de {nom}"),
                    deplacements::au_plus_pres(combat, k, e),
                ),
                (format!("Loin de {nom}"), deplacements::loin_de(combat, k, e)),
                (
                    format!("À couvert de {nom}"),
                    deplacements::a_couvert_contre(combat, k, e, None),
                ),
                (
                    format!("À couvert de {nom} en le gardant en vue"),
                    deplacements::a_couvert_contre(combat, k, e, Some(e)),
                ),
                (
                    format!("En position de tir sur {nom}"),
                    deplacements::position_de_tir(combat, k, e),
                ),
                (format!("Rejoindre {nom}"), deplacements::rejoindre(combat, k, e)),
            ] {
                if let Some(vers) = vers {
                    liste.push((libelle, vers));
                }
            }
        }
        if let Some(bord) = deplacements::vers_le_bord(combat, k) {
            liste.push(("Vers le bord".to_string(), bord));
        }
        liste
    }

    fn jouer(t: &mut Vec<String>, titre: &str, mut auto: CombatAuto<'_>) {
        let k = 0;
        t.push(format!("=== {titre}"));
        if let Some(carte) = &auto.combat.carte {
            t.push(format!(
                "carte {} {}x{} bords={},{}",
                carte.lieu, carte.largeur, carte.hauteur, carte.bords["joueurs"], carte.bords["ennemis"]
            ));
            t.push(format!("terrain {}", terrain(carte)));
            for &i in &auto.combat.ordre {
                t.push(format!(
                    "position {} {}",
                    auto.combat.combattants[i].nom(),
                    point(auto.combat.position(i))
                ));
            }
        }
        let mut tours = 0;
        while auto.fin() == Fin::EnCours && tours < 200 {
            let Some(qui) = auto.combat.au_tour_de() else {
                break;
            };
            if qui == k {
                let combat = &auto.combat;
                let v = vue_combat::vue(
                    Some(combat),
                    Some(k),
                    combat.round % 2 == 0,
                    &destinations(combat, k),
                );
                t.push(format!("vue {}", serde_json::to_string(&v).unwrap()));
            }
            let rapport = auto.jouer_le_tour().unwrap();
            tours += 1;
            let c = &auto.combat;
            t.push(format!(
                "tour {} {}",
                rapport.round,
                c.combattants[rapport.qui].nom()
            ));
            if let Some(choix) = auto.plan.get(&qui) {
                let cible = choix.cible.map_or("-", |x| c.combattants[x].nom());
                t.push(format!("  plan {} {cible}", choix.intention.valeur()));
            }
            if let Some(m) = &rapport.moral {
                t.push(format!(
                    "  moral {} [{}] {} {}",
                    m.qui,
                    m.declencheurs.join(", "),
                    res(m.test.as_ref()),
                    m.moral.valeur()
                ));
            }
            for e in &rapport.evenements {
                let a = e.action;
                let cible = a.cible.map_or("-", |x| c.combattants[x].nom());
                t.push(format!(
                    "  {} cible={cible} vers={}",
                    a.geste.valeur(),
                    point(a.vers)
                ));
                if let Some(r) = &e.attaque {
                    t.push(format!("    {}", att(r)));
                }
            }
            for (nom, r) in &rapport.mourants {
                t.push(format!("  mourant {nom} {}", res(Some(r))));
            }
            for s in &rapport.sauvegardes {
                t.push(format!(
                    "  sauvegarde {} {} {} degats={} fini={}",
                    s.qui,
                    s.sort,
                    res(Some(&s.test)),
                    s.degats,
                    u8::from(s.fini)
                ));
            }
        }
        let c = &auto.combat;
        t.push(format!(
            "fin {} round={} tours={tours}",
            auto.fin().valeur(),
            c.round
        ));
        for &i in &c.ordre {
            let x = &c.combattants[i];
            let mun = x.munitions_restantes().map_or("-".to_string(), |m| m.to_string());
            let pos = if c.carte.is_some() {
                point(c.position(i))
            } else {
                "-".to_string()
            };
            t.push(format!(
                "etat {} pv={} {} moral={} arme={} mun={mun} couvert={} pos={pos}",
                x.nom(),
                x.fiche.pv(),
                x.fiche.etat().valeur(),
                x.moral.valeur(),
                x.arme.as_ref().map_or("-", |a| a.nom.as_str()),
                x.couvert.valeur()
            ));
        }
    }

    fn sans_carte(t: &mut Vec<String>) {
        for decor in DECORS {
            for graine in GRAINES_SANS_CARTE {
                let (v, ti) = voyous(graine == 4);
                let options = OptionsCombat {
                    tour_par_tour: true,
                    decor,
                    ..OptionsCombat::default()
                };
                let combat = Combat::nouveau(Des::avec_graine(graine), vec![kaito(), v, ti], options);
                let mut auto = CombatAuto::nouveau(combat).menant(|_| true);
                if graine == 2 {
                    auto = auto.avec_reactions(Tranchees);
                } else if graine == 3 {
                    auto = auto.avec_reactions(ReactionsParDefaut);
                }
                if graine >= 3 {
                    auto = auto.avec_planificateur(planificateur);
                }
                jouer(t, &format!("sans carte {} {graine}", decor.valeur()), auto);
            }
        }
    }

    fn sur_les_cartes(t: &mut Vec<String>) {
        for (n, lieu) in carte_combat::LIEUX.into_iter().enumerate() {
            for (d, decor) in DECORS.into_iter().enumerate() {
                for graine in GRAINES_SUR_CARTE {
                    let embuscade = graine == 3;
                    let mut des = Des::avec_graine(1000 * n as i128 + 10 * graine + d as i128);
                    let (v, ti) = voyous(graine == 2);
                    let combattants = vec![kaito(), v, ti];
                    let pions: Vec<Pion> = combattants
                        .iter()
                        .enumerate()
                        .map(|(i, c)| Pion::nouveau(i, c.nom()))
                        .collect();
                    let carte =
                        carte_combat::ouvrir(lieu, decor, &mut des, &pions[..1], &pions[1..], embuscade)
                            .unwrap();
                    let options = OptionsCombat {
                        tour_par_tour: true,
                        decor,
                        carte: Some(carte),
                        surpris: if embuscade { vec![0] } else { Vec::new() },
                        ..OptionsCombat::default()
                    };
                    let mut auto =
                        CombatAuto::nouveau(Combat::nouveau(des, combattants, options)).menant(|_| true);
                    if graine == 2 {
                        auto = auto.avec_reactions(Tranchees);
                    }
                    if (n as i128 + graine) % 2 == 1 {
                        auto = auto.avec_planificateur(planificateur);
                    }
                    jouer(t, &format!("carte {lieu} {} {graine}", decor.valeur()), auto);
                }
            }
        }
    }

    fn dessins(t: &mut Vec<String>) {
        for lieu in carte_combat::LIEUX {
            for decor in DECORS {
                for graine in [5, 6] {
                    let carte: Carte<Pion> =
                        carte_combat::dessiner(lieu, decor, &mut Des::avec_graine(graine)).unwrap();
                    t.push(format!(
                        "dessin {lieu} {} {graine} {}x{} {}",
                        decor.valeur(),
                        carte.largeur,
                        carte.hauteur,
                        terrain(&carte)
                    ));
                }
            }
        }
        for lieu in carte_combat::LIEUX {
            let pions: Vec<Pion> = ["Kaito", "Voyou", "Tireur", "Voyou", "Tireur"]
                .iter()
                .enumerate()
                .map(|(i, nom)| Pion::nouveau(i, nom))
                .collect();
            let mut carte = carte_combat::ouvrir(
                lieu,
                Decor::Encombre,
                &mut Des::avec_graine(77),
                &pions[..1],
                &pions[1..3],
                false,
            )
            .unwrap();
            carte_combat::entrer(&mut carte, &pions[3], "ennemis").unwrap();
            carte_combat::entrer(&mut carte, &pions[4], "joueurs").unwrap();
            let places: Vec<String> = pions
                .iter()
                .map(|p| point(carte.positions.get(p).copied()))
                .collect();
            t.push(format!("renforts {lieu} {}", places.join(" ")));
        }
    }

    #[test]
    fn combats_automatiques_comme_le_python() {
        let mut t = Vec::new();
        dessins(&mut t);
        sans_carte(&mut t);
        sur_les_cartes(&mut t);
        let attendu: Vec<&str> = REFERENCE.lines().collect();
        for (n, (obtenu, attendu)) in t.iter().zip(&attendu).enumerate() {
            assert_eq!(obtenu, attendu, "ligne {}", n + 1);
        }
        assert_eq!(t.len(), attendu.len());
    }
}
