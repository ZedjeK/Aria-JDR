//! Le combat : initiative, budget d'actions, attaques, dégâts, blessures et points de destin.
//!
//! Référence : REGLES.md section 7. Le moteur lance tous les dés, y compris ceux des ennemis ; le MJ choisit
//! seulement les actions et raconte les rapports renvoyés.
//!
//! Le [`Combat`] possède ses combattants (`combattants`, dans l'ordre où ils sont entrés) ; un combattant en
//! désigne un autre par son indice dans cette liste (la cible d'une attaque, l'opérateur d'un drone, sa place sur la
//! carte). La fiche d'un personnage joueur est partagée avec la session ([`Partage`]), comme l'objet partagé de la
//! 0.3 : ce que le combat lui fait (PV, état, compétences cochées) se voit aussitôt dans la session.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::OnceLock;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::des::{Des, FormuleInvalide};
use crate::equipement::{
    ARMES_A_DISTANCE, Arme, Armure, CORPS_A_CORPS, Portee, Propriete, Recharge, formule_degats,
};
use crate::grille::{self, Abri, Carte, Case};
use crate::inventaire::{
    BONUS_ACTION_MINEURE, Inventaire, InventaireImpossible, Reserve, ReservePnj, a_chargeur, cadence,
};
use crate::personnage::{Caracteristique, CompetenceInconnue, Etat, MALUS_BLESSURE_GRAVE, Personnage};
use crate::progression;
use crate::reglages::Curseur;
use crate::resolution::{Degre, Difficulte, Issue, Resultat, chance_de_reussite, opposer, tester};
use crate::soins::Soigneur;
use crate::temps::Moment;
use crate::vehicules::{
    BLINDAGE_IEM, EPAVE, EPERONNAGE, Engin, LEURRES, MOURANTE, Pilote, SCORE_DRONE_AUTONOME,
};

/// Un effet persistant mord au plus 3 fois (REGLES.md 10.6).
pub const SAUVEGARDES_MAX: i32 = 3;
pub const DEGATS_PERSISTANTS: &str = "1d3";
pub const MALUS_DEFENSE_SUPPLEMENTAIRE: i32 = -20;
pub const BONUS_VISER: i32 = 20;
// Le couvert, le moral et la maladresse du combat automatique (REGLES.md 7.2, 7.4 et 7.8)
pub const MALUS_DESEQUILIBRE: i32 = -20;
pub const MALUS_MORAL_SUPPLEMENTAIRE: i32 = -20;
pub const BONUS_MORAL_MENACE: i32 = 20;
/// Au-dessus : menace forte ou élite (voir `gains.MENACES`).
pub const SEUIL_MENACE_FORTE: i32 = 60;
/// Le tour où il craque, puis le suivant : il part à la fin de celui-ci.
pub const TOURS_AVANT_DE_FUIR: i32 = 2;
// Les armes de zone et l'IEM (REGLES.md 7.9 et 7.10)
/// Le nombre de cibles au plus, par taille de zone.
pub const TAILLE_ZONE: [(&str, usize); 3] = [("petite", 2), ("moyenne", 4), ("grande", 8)];
pub const BONUS_ESQUIVE_DEVIATION: i32 = 20;
pub const ROUNDS_FUMEE: i32 = 3;
pub const MALUS_AVEUGLE: i32 = -20;
pub const BRULURE: &str = "brûlure";
pub const FUMEE: &str = "fumée";
pub const AVEUGLANT: &str = "aveuglant";
pub const IEM: &str = "IEM";
/// La nature de l'effet d'une IEM : l'électronique d'un combattant est coupée.
pub const NATURE_IEM: &str = "iem";
pub const YEUX_CYBERNETIQUES: &str = "Yeux cybernétiques";
pub const NEUROPORT: &str = "Neuroport";
/// Tirer depuis un véhicule en mouvement (REGLES.md 12.4) : le malus de chaque place.
pub const TIREURS: [(&str, i32); 4] = [
    ("à pied", 0),
    ("conducteur", -20),
    ("passager", -10),
    ("tourelle", 0),
];
pub const PARTIES_VEHICULE: [&str; 2] = ["carrosserie", "pneus"];
/// D'où l'on tire par défaut : à pied.
pub const A_PIED: &str = "à pied";
pub const COMPETENCES_DE_COMBAT: [&str; 3] = [CORPS_A_CORPS, ARMES_A_DISTANCE, "Esquive"];

/// Le nombre de cibles d'une zone (« petite », « moyenne », « grande »).
pub fn taille_zone(zone: &str) -> Option<usize> {
    TAILLE_ZONE.iter().find(|(z, _)| *z == zone).map(|(_, t)| *t)
}

/// Le malus de tir d'une place (« à pied », « conducteur »…) ; aucun pour une place inconnue.
pub fn malus_tireur(tireur: &str) -> Option<i32> {
    TIREURS.iter().find(|(t, _)| *t == tireur).map(|(_, m)| *m)
}

/// Les mains nues : l'arme de celui qui n'en a pas.
pub fn mains_nues() -> &'static Arme {
    static MAINS_NUES: OnceLock<Arme> = OnceLock::new();
    MAINS_NUES.get_or_init(|| Arme::nouvelle("Mains nues", CORPS_A_CORPS, "1d3", Portee::Contact))
}

/// La fiche d'un personnage, partagée entre la session et le combat (l'objet partagé de la 0.3).
pub type Partage<T> = Rc<RefCell<T>>;

/// Met une valeur en partage.
pub fn partager<T>(valeur: T) -> Partage<T> {
    Rc::new(RefCell::new(valeur))
}

/// L'action demandée n'est pas permise par les règles à ce moment-là ; le message est rendu tel quel au MJ.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct ActionImpossible(pub String);

fn impossible(message: impl Into<String>) -> ActionImpossible {
    ActionImpossible(message.into())
}

impl From<InventaireImpossible> for ActionImpossible {
    fn from(erreur: InventaireImpossible) -> Self {
        ActionImpossible(erreur.0)
    }
}

impl From<CompetenceInconnue> for ActionImpossible {
    fn from(erreur: CompetenceInconnue) -> Self {
        ActionImpossible(erreur.to_string())
    }
}

impl From<FormuleInvalide> for ActionImpossible {
    fn from(erreur: FormuleInvalide) -> Self {
        ActionImpossible(erreur.to_string())
    }
}

/// Un nombre du jeu (dégâts, PV) : les jets de dés tiennent toujours dans un `i32`.
fn en_i32(valeur: i64) -> i32 {
    valeur.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

// --- Les listes fermées ------------------------------------------------------------------------------------------

/// Les trois sortes d'action d'un round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypeAction {
    Deplacement,
    Simple,
    Mineure,
}

impl TypeAction {
    pub const TOUS: [TypeAction; 3] = [TypeAction::Deplacement, TypeAction::Simple, TypeAction::Mineure];

    pub fn valeur(self) -> &'static str {
        match self {
            TypeAction::Deplacement => "déplacement",
            TypeAction::Simple => "action simple",
            TypeAction::Mineure => "action mineure",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUS.into_iter().find(|t| t.valeur() == valeur)
    }
}

/// La défense au corps à corps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Defense {
    Esquive,
    Riposte,
}

impl Defense {
    pub fn valeur(self) -> &'static str {
        match self {
            Defense::Esquive => "esquive",
            Defense::Riposte => "riposte",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        [Defense::Esquive, Defense::Riposte]
            .into_iter()
            .find(|d| d.valeur() == valeur)
    }
}

/// Le couvert de la cible, qui pénalise le tireur (REGLES.md 7.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Couvert {
    #[default]
    Aucun,
    Partiel,
    Lourd,
}

impl Couvert {
    /// Le malus au tir : 0, −20, −40.
    pub fn valeur(self) -> i32 {
        match self {
            Couvert::Aucun => 0,
            Couvert::Partiel => -20,
            Couvert::Lourd => -40,
        }
    }

    pub fn depuis_valeur(valeur: i32) -> Option<Self> {
        [Couvert::Aucun, Couvert::Partiel, Couvert::Lourd]
            .into_iter()
            .find(|c| c.valeur() == valeur)
    }
}

/// Le décor du combat, fixé par le MJ à l'ouverture (REGLES.md 7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Decor {
    Degage,
    #[default]
    Encombre,
    Fortifie,
}

impl Decor {
    pub fn valeur(self) -> &'static str {
        match self {
            Decor::Degage => "dégagé",
            Decor::Encombre => "encombré",
            Decor::Fortifie => "fortifié",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        [Decor::Degage, Decor::Encombre, Decor::Fortifie]
            .into_iter()
            .find(|d| d.valeur() == valeur)
    }

    /// Le couvert que ce décor offre à qui s'y met (`COUVERT_DU_DECOR`).
    pub fn couvert(self) -> Couvert {
        match self {
            Decor::Degage => Couvert::Aucun,
            Decor::Encombre => Couvert::Partiel,
            Decor::Fortifie => Couvert::Lourd,
        }
    }
}

/// Où en est le moral d'un ennemi (REGLES.md 7.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Moral {
    #[default]
    Normal,
    /// Il part à la fin de son prochain tour ; on peut encore le frapper.
    EnFuite,
    /// Il a quitté le combat.
    Parti,
    Rendu,
}

impl Moral {
    pub fn valeur(self) -> &'static str {
        match self {
            Moral::Normal => "normal",
            Moral::EnFuite => "en fuite",
            Moral::Parti => "parti",
            Moral::Rendu => "rendu",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        [Moral::Normal, Moral::EnFuite, Moral::Parti, Moral::Rendu]
            .into_iter()
            .find(|m| m.valeur() == valeur)
    }
}

/// Où tombe le projectile d'une arme de zone (REGLES.md 7.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IssueZone {
    Reussite,
    /// La moitié des dégâts, +20 pour esquiver.
    Deviation,
    /// Aux pieds du lanceur.
    Maladresse,
}

impl IssueZone {
    pub fn valeur(self) -> &'static str {
        match self {
            IssueZone::Reussite => "réussite",
            IssueZone::Deviation => "déviation",
            IssueZone::Maladresse => "maladresse",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        [IssueZone::Reussite, IssueZone::Deviation, IssueZone::Maladresse]
            .into_iter()
            .find(|i| i.valeur() == valeur)
    }
}

/// Le bonus choisi sur une réussite majeure (REGLES.md 7.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BonusMajeure {
    #[default]
    DeSupplementaire,
    Desarmer,
    Repousser,
}

impl BonusMajeure {
    pub fn valeur(self) -> &'static str {
        match self {
            BonusMajeure::DeSupplementaire => "+1 dé de dégâts",
            BonusMajeure::Desarmer => "désarmer",
            BonusMajeure::Repousser => "repousser",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        [
            BonusMajeure::DeSupplementaire,
            BonusMajeure::Desarmer,
            BonusMajeure::Repousser,
        ]
        .into_iter()
        .find(|b| b.valeur() == valeur)
    }
}

// --- Le budget du round --------------------------------------------------------------------------------------

/// Ce qu'un combattant peut encore faire ce round (REGLES.md 7.2) : 1 déplacement + 1 action simple + 1 action
/// mineure, ou 2 déplacements + 1 action mineure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BudgetRound {
    deplacements: i32,
    simples: i32,
    mineures: i32,
}

impl BudgetRound {
    /// Un budget neuf, rien d'utilisé.
    pub fn nouveau() -> Self {
        Self::default()
    }

    fn valide(deplacements: i32, simples: i32, mineures: i32) -> bool {
        mineures <= 1 && ((deplacements <= 1 && simples <= 1) || (deplacements <= 2 && simples == 0))
    }

    /// Combien d'actions de ce type sont déjà utilisées ce round.
    pub fn utilise(&self, action: TypeAction) -> i32 {
        match action {
            TypeAction::Deplacement => self.deplacements,
            TypeAction::Simple => self.simples,
            TypeAction::Mineure => self.mineures,
        }
    }

    fn apres(&self, action: TypeAction, nombre: i32) -> (i32, i32, i32) {
        let (mut d, mut s, mut m) = (self.deplacements, self.simples, self.mineures);
        match action {
            TypeAction::Deplacement => d += nombre,
            TypeAction::Simple => s += nombre,
            TypeAction::Mineure => m += nombre,
        }
        (d, s, m)
    }

    /// Vrai si le budget permet encore cette action.
    pub fn peut(&self, action: TypeAction) -> bool {
        let (d, s, m) = self.apres(action, 1);
        Self::valide(d, s, m)
    }

    /// Combien de fois ce type d'action est encore possible ce round, si on ne fait que lui.
    pub fn restants(&self, action: TypeAction) -> i32 {
        let mut nombre = 0;
        loop {
            let (d, s, m) = self.apres(action, nombre + 1);
            if !Self::valide(d, s, m) {
                return nombre;
            }
            nombre += 1;
        }
    }

    /// Dépense une action ; refusée si le budget ne le permet plus.
    pub fn utiliser(&mut self, action: TypeAction) -> Result<(), ActionImpossible> {
        if !self.peut(action) {
            return Err(impossible(format!(
                "Le budget du round ne permet plus : {}.",
                action.valeur()
            )));
        }
        match action {
            TypeAction::Deplacement => self.deplacements += 1,
            TypeAction::Simple => self.simples += 1,
            TypeAction::Mineure => self.mineures += 1,
        }
        Ok(())
    }
}

// --- La fiche d'un PNJ ---------------------------------------------------------------------------------------

/// Le profil simplifié d'un PNJ (REGLES.md 7.8). Un seul pourcentage sert à tout le combat.
///
/// `competences` donne ses autres talents (par exemple `{"Médecine": 70}` pour un médecin) ; toute autre
/// compétence vaut `competence_defaut`. Le JSON est celui de la dataclass de la 0.3 (`dataclasses.asdict`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "FichePnjLue")]
pub struct FichePnj {
    pub nom: String,
    pub combat: i32,
    pub pv_max_base: i32,
    pub dexterite: i32,
    pub constitution: i32,
    pub perception: i32,
    pub competences: IndexMap<String, i32>,
    pub competence_defaut: i32,
    pub pv: i32,
    pub etat: Etat,
    pub blessure_grave: bool,
    pub points_destin: i32,
    /// Lanceur de sorts (REGLES.md 10.10) : sa Magie est dans `competences`.
    pub pm: i32,
    pub sorts: Vec<String>,
    /// Limite des soins magiques reçus (REGLES.md 10.7).
    pub dernier_soin_magique: Option<Moment>,
    pub lanceurs_en_echec: Vec<String>,
    pub moment_echecs_magie: Option<Moment>,
}

/// La fiche telle qu'on la relit : les champs absents prennent leur valeur par défaut, et des PV absents (ou
/// `null`) valent les PV max, comme `__post_init__`.
#[derive(Deserialize)]
struct FichePnjLue {
    nom: String,
    combat: i32,
    pv_max_base: i32,
    #[serde(default = "cinquante")]
    dexterite: i32,
    #[serde(default = "cinquante")]
    constitution: i32,
    #[serde(default = "vingt_cinq")]
    perception: i32,
    #[serde(default)]
    competences: IndexMap<String, i32>,
    #[serde(default = "vingt_cinq")]
    competence_defaut: i32,
    #[serde(default)]
    pv: Option<i32>,
    #[serde(default)]
    etat: Etat,
    #[serde(default)]
    blessure_grave: bool,
    #[serde(default)]
    points_destin: i32,
    #[serde(default)]
    pm: i32,
    #[serde(default)]
    sorts: Vec<String>,
    #[serde(default)]
    dernier_soin_magique: Option<Moment>,
    #[serde(default)]
    lanceurs_en_echec: Vec<String>,
    #[serde(default)]
    moment_echecs_magie: Option<Moment>,
}

fn cinquante() -> i32 {
    50
}

fn vingt_cinq() -> i32 {
    25
}

impl From<FichePnjLue> for FichePnj {
    fn from(f: FichePnjLue) -> Self {
        Self {
            pv: f.pv.unwrap_or(f.pv_max_base),
            nom: f.nom,
            combat: f.combat,
            pv_max_base: f.pv_max_base,
            dexterite: f.dexterite,
            constitution: f.constitution,
            perception: f.perception,
            competences: f.competences,
            competence_defaut: f.competence_defaut,
            etat: f.etat,
            blessure_grave: f.blessure_grave,
            points_destin: f.points_destin,
            pm: f.pm,
            sorts: f.sorts,
            dernier_soin_magique: f.dernier_soin_magique,
            lanceurs_en_echec: f.lanceurs_en_echec,
            moment_echecs_magie: f.moment_echecs_magie,
        }
    }
}

impl FichePnj {
    /// Un PNJ avec son pourcentage de combat et ses PV max ; le reste à sa valeur par défaut (Dextérité et
    /// Constitution 50, Perception 25, autres compétences 25), ses PV au maximum. Le reste se complète avec
    /// `FichePnj { dexterite: 55, ..FichePnj::nouvelle(…) }` (les PV suivent `pv_max_base` donné ici).
    pub fn nouvelle(nom: &str, combat: i32, pv_max_base: i32) -> Self {
        Self {
            nom: nom.to_string(),
            combat,
            pv_max_base,
            dexterite: 50,
            constitution: 50,
            perception: 25,
            competences: IndexMap::new(),
            competence_defaut: 25,
            pv: pv_max_base,
            etat: Etat::Actif,
            blessure_grave: false,
            points_destin: 0,
            pm: 0,
            sorts: Vec::new(),
            dernier_soin_magique: None,
            lanceurs_en_echec: Vec::new(),
            moment_echecs_magie: None,
        }
    }

    /// Relit une fiche écrite en JSON.
    pub fn depuis_json(valeur: &serde_json::Value) -> Result<Self, serde_json::Error> {
        Self::deserialize(valeur)
    }

    /// La fiche en JSON (`dataclasses.asdict`).
    pub fn vers_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }

    /// Les PV max actuels : divisés par deux tant qu'une blessure grave n'est pas guérie.
    pub fn pv_max(&self) -> i32 {
        if self.blessure_grave {
            self.pv_max_base.div_euclid(2)
        } else {
            self.pv_max_base
        }
    }

    /// Sa Dextérité, sa Constitution, et 50 pour toute autre caractéristique.
    pub fn carac(&self, caracteristique: Caracteristique) -> i32 {
        match caracteristique {
            Caracteristique::Dexterite => self.dexterite,
            Caracteristique::Constitution => self.constitution,
            _ => 50,
        }
    }

    /// Un talent de `competences`, sinon son pourcentage de combat (combat, esquive), sa Perception, ou la valeur
    /// par défaut.
    pub fn competence(&self, nom: &str) -> i32 {
        if let Some(valeur) = self.competences.get(nom) {
            return *valeur;
        }
        if COMPETENCES_DE_COMBAT.contains(&nom) {
            return self.combat;
        }
        if nom == "Perception" {
            return self.perception;
        }
        self.competence_defaut
    }

    /// La compétence avec le malus de blessure grave (−20 à toutes les actions).
    pub fn valeur(&self, nom: &str) -> i32 {
        self.competence(nom)
            + if self.blessure_grave {
                MALUS_BLESSURE_GRAVE
            } else {
                0
            }
    }
}

impl Soigneur for FichePnj {
    fn nom(&self) -> &str {
        &self.nom
    }

    fn valeur(&self, competence: &str) -> Result<i32, CompetenceInconnue> {
        Ok(FichePnj::valeur(self, competence))
    }
}

impl Pilote for FichePnj {
    fn perdre_pv(&mut self, degats: i32) {
        self.pv = 0.max(self.pv - degats);
    }
}

// --- La fiche d'un combattant ------------------------------------------------------------------------------

/// La fiche d'un combattant : celle d'un personnage joueur, partagée avec la session, ou celle d'un PNJ.
#[derive(Debug, Clone)]
pub enum Fiche {
    Personnage(Partage<Personnage>),
    Pnj(Box<FichePnj>),
}

impl From<FichePnj> for Fiche {
    fn from(fiche: FichePnj) -> Self {
        Fiche::Pnj(Box::new(fiche))
    }
}

impl From<Partage<Personnage>> for Fiche {
    fn from(perso: Partage<Personnage>) -> Self {
        Fiche::Personnage(perso)
    }
}

impl From<Personnage> for Fiche {
    fn from(perso: Personnage) -> Self {
        Fiche::Personnage(partager(perso))
    }
}

impl Fiche {
    fn lire<R>(&self, perso: impl FnOnce(&Personnage) -> R, pnj: impl FnOnce(&FichePnj) -> R) -> R {
        match self {
            Fiche::Personnage(p) => perso(&p.borrow()),
            Fiche::Pnj(f) => pnj(f),
        }
    }

    fn ecrire<R>(
        &mut self,
        perso: impl FnOnce(&mut Personnage) -> R,
        pnj: impl FnOnce(&mut FichePnj) -> R,
    ) -> R {
        match self {
            Fiche::Personnage(p) => perso(&mut p.borrow_mut()),
            Fiche::Pnj(f) => pnj(f),
        }
    }

    pub fn nom(&self) -> String {
        self.lire(|p| p.nom.clone(), |f| f.nom.clone())
    }

    /// La fiche du PNJ, si c'en est un.
    pub fn pnj(&self) -> Option<&FichePnj> {
        match self {
            Fiche::Pnj(f) => Some(f),
            Fiche::Personnage(_) => None,
        }
    }

    pub fn pnj_mut(&mut self) -> Option<&mut FichePnj> {
        match self {
            Fiche::Pnj(f) => Some(f),
            Fiche::Personnage(_) => None,
        }
    }

    /// La fiche partagée du personnage, si c'en est un.
    pub fn personnage(&self) -> Option<&Partage<Personnage>> {
        match self {
            Fiche::Personnage(p) => Some(p),
            Fiche::Pnj(_) => None,
        }
    }

    pub fn pv(&self) -> i32 {
        self.lire(|p| p.pv, |f| f.pv)
    }

    pub fn set_pv(&mut self, pv: i32) {
        self.ecrire(|p| p.pv = pv, |f| f.pv = pv);
    }

    pub fn etat(&self) -> Etat {
        self.lire(|p| p.etat, |f| f.etat)
    }

    pub fn set_etat(&mut self, etat: Etat) {
        self.ecrire(|p| p.etat = etat, |f| f.etat = etat);
    }

    pub fn blessure_grave(&self) -> bool {
        self.lire(|p| p.blessure_grave, |f| f.blessure_grave)
    }

    pub fn set_blessure_grave(&mut self, oui: bool) {
        self.ecrire(|p| p.blessure_grave = oui, |f| f.blessure_grave = oui);
    }

    pub fn points_destin(&self) -> i32 {
        self.lire(|p| p.points_destin, |f| f.points_destin)
    }

    pub fn set_points_destin(&mut self, points: i32) {
        self.ecrire(|p| p.points_destin = points, |f| f.points_destin = points);
    }

    /// Les PV max, sans tenir compte des blessures.
    pub fn pv_max_base(&self) -> i32 {
        self.lire(Personnage::pv_max_base, |f| f.pv_max_base)
    }

    /// Les PV max actuels (divisés par deux par une blessure grave).
    pub fn pv_max(&self) -> i32 {
        self.lire(Personnage::pv_max, FichePnj::pv_max)
    }

    pub fn carac(&self, caracteristique: Caracteristique) -> i32 {
        self.lire(|p| p.carac(caracteristique), |f| f.carac(caracteristique))
    }

    /// La compétence brute ; un personnage peut ne pas la connaître, un PNJ a toujours une valeur.
    pub fn competence(&self, nom: &str) -> Result<i32, CompetenceInconnue> {
        self.lire(|p| p.competence(nom), |f| Ok(f.competence(nom)))
    }

    /// Vrai si la compétence est écrite sur la fiche (`nom in fiche.competences`).
    pub fn connait(&self, nom: &str) -> bool {
        self.lire(
            |p| p.competences.contains_key(nom),
            |f| f.competences.contains_key(nom),
        )
    }

    /// La compétence avec le malus de blessure grave (et les implants d'un personnage).
    pub fn valeur(&self, nom: &str) -> Result<i32, CompetenceInconnue> {
        self.lire(|p| p.valeur(nom), |f| Ok(f.valeur(nom)))
    }

    /// Le bonus de ses implants à cette compétence (un PNJ n'en a pas).
    pub fn bonus_implants(&self, nom: &str) -> i32 {
        self.lire(|p| p.bonus_implants(nom), |_| 0)
    }

    /// Vrai si le personnage porte cet implant.
    pub fn a_implant(&self, nom: &str) -> bool {
        self.lire(
            |p| {
                p.implants
                    .iter()
                    .any(|i| i.get("nom").and_then(serde_json::Value::as_str) == Some(nom))
            },
            |_| false,
        )
    }

    /// Coche la compétence pour la progression, si c'est un personnage joueur.
    pub fn cocher(&self, competence: &str, resultat: &Resultat) {
        if let Fiche::Personnage(p) = self {
            progression::cocher(&mut p.borrow_mut(), competence, resultat);
        }
    }
}

// --- Les effets et le combattant ----------------------------------------------------------------------------

/// Ce qu'un sort laisse sur un combattant (REGLES.md 10.3 et 10.6).
///
/// `nature` : « protection » (armure en plus), « renfort » ou « entrave » (bonus ou malus à tous ses jets),
/// « attaque » pour une brûlure persistante, « iem » pour l'électronique coupée. `rounds` : `None` jusqu'à la fin du
/// combat ; hors combat, un effet d'un round vaut pour le prochain jet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffetEnCours {
    pub sort: String,
    pub nature: String,
    pub valeur: i32,
    pub rounds: Option<i32>,
    /// S'arrête sur un jet de sauvegarde réussi, au début du tour de sa victime.
    pub persistant: bool,
    pub sauvegardes: i32,
}

impl EffetEnCours {
    /// Un effet non persistant.
    pub fn nouveau(sort: &str, nature: &str, valeur: i32, rounds: Option<i32>) -> Self {
        Self {
            sort: sort.to_string(),
            nature: nature.to_string(),
            valeur,
            rounds,
            persistant: false,
            sauvegardes: 0,
        }
    }
}

/// Un effet persistant qui a mordu au début du tour de sa victime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RapportSauvegarde {
    pub qui: String,
    pub sort: String,
    pub test: Resultat,
    pub degats: i32,
    /// L'effet s'arrête.
    pub fini: bool,
}

/// Les chargeurs et les cartouches d'un combattant (REGLES.md 13.5).
#[derive(Debug, Clone)]
pub enum ReserveCombattant {
    /// La réserve d'un PNJ.
    Pnj(ReservePnj),
    /// L'inventaire du personnage de la fiche, lu dans l'univers dont voici l'armurerie : il est relu dans la fiche à
    /// chaque usage, puisqu'il l'emprunte.
    Inventaire(Rc<Vec<Arme>>),
}

/// Un participant au combat : un personnage ou un ennemi, avec son équipement en main.
#[derive(Debug, Clone)]
pub struct Combattant {
    pub fiche: Fiche,
    /// Le nom de la fiche, lu à l'entrée : il ne change pas pendant le combat.
    nom: String,
    pub camp: String,
    pub arme: Option<Arme>,
    pub armure: Option<Armure>,
    /// Les cartouches dans chaque arme, par nom d'arme.
    pub munitions: IndexMap<String, i64>,
    /// `None` : il recharge sans compter (avant l'économie, et au banc d'essai).
    pub reserve: Option<ReserveCombattant>,
    pub budget: BudgetRound,
    pub defenses_ce_round: i32,
    /// Bonus de visée en attente du prochain tir.
    pub vise: bool,
    /// A visé ce round : ne peut plus se déplacer, même après avoir tiré.
    pub a_vise: bool,
    pub surpris: bool,
    /// Son état « à couvert » (REGLES.md 7.2), perdu s'il se déplace ou passe au contact.
    pub couvert: Couvert,
    /// Maladresse : l'arme est à ses pieds, la reprendre coûte une action mineure.
    pub arme_lachee: Option<Arme>,
    /// Maladresse : cette arme à distance est enrayée jusqu'à `debloquer`.
    pub arme_enrayee: Option<Arme>,
    /// Maladresse : −20 à sa prochaine défense.
    pub desequilibre: bool,
    pub moral: Moral,
    pub tours_avant_de_partir: i32,
    /// Un des traits de PNJ (`pnj`) : ce qui guide son choix quand le LLM planifie le round.
    pub caractere: String,
    /// Tombé mourant ce round : son premier test attend la fin du round suivant.
    pub sursis: bool,
    /// Ce que les sorts (et les grenades) lui ont laissé.
    pub effets: Vec<EffetEnCours>,
    /// Posée par la session, d'après les implants du personnage.
    pub armure_implantee: Option<Armure>,
    /// Les noms des armes implantées : une IEM les rend inutilisables.
    pub armes_implantees: BTreeSet<String>,
    /// Tout son équipement électronique est blindé.
    pub blindage_iem: bool,
    /// Ce combattant est un drone (REGLES.md 12.7).
    pub drone: Option<Engin>,
    /// Un drone télépiloté : l'indice de son opérateur, avec l'action duquel il agit.
    pub operateur: Option<usize>,
}

impl Combattant {
    /// Un combattant avec sa fiche, son camp et son équipement en main ; son arme est chargée.
    pub fn nouveau(fiche: impl Into<Fiche>, camp: &str, arme: Option<Arme>, armure: Option<Armure>) -> Self {
        let fiche = fiche.into();
        let mut combattant = Self {
            nom: fiche.nom(),
            fiche,
            camp: camp.to_string(),
            arme: None,
            armure,
            munitions: IndexMap::new(),
            reserve: None,
            budget: BudgetRound::nouveau(),
            defenses_ce_round: 0,
            vise: false,
            a_vise: false,
            surpris: false,
            couvert: Couvert::Aucun,
            arme_lachee: None,
            arme_enrayee: None,
            desequilibre: false,
            moral: Moral::Normal,
            tours_avant_de_partir: 0,
            caractere: String::new(),
            sursis: false,
            effets: Vec::new(),
            armure_implantee: None,
            armes_implantees: BTreeSet::new(),
            blindage_iem: false,
            drone: None,
            operateur: None,
        };
        if let Some(arme) = arme {
            combattant.charger(&arme);
            combattant.arme = Some(arme);
        }
        combattant
    }

    pub fn nom(&self) -> &str {
        &self.nom
    }

    /// La Force pour le bonus de dégâts ; un ennemi l'a déjà dans son arme.
    pub fn force(&self) -> Option<i32> {
        self.fiche
            .personnage()
            .map(|p| p.borrow().carac(Caracteristique::Force))
    }

    pub fn arme_en_main(&self) -> &Arme {
        self.arme.as_ref().unwrap_or_else(|| mains_nues())
    }

    pub fn arme_de_melee(&self) -> &Arme {
        match &self.arme {
            Some(arme) if arme.corps_a_corps() => arme,
            _ => mains_nues(),
        }
    }

    fn charger(&mut self, arme: &Arme) {
        if let Some(chargeur) = arme.chargeur() {
            self.munitions.insert(arme.nom.clone(), chargeur.capacite);
        }
    }

    /// Les cartouches dans l'arme en main ; `None` pour une arme sans munitions.
    pub fn munitions_restantes(&self) -> Option<i64> {
        let arme = self.arme.as_ref().filter(|a| a.munitions.is_some())?;
        self.munitions.get(&arme.nom).copied()
    }

    /// Coche la compétence pour la progression, si c'est un personnage joueur.
    pub fn cocher(&self, competence: &str, resultat: &Resultat) {
        self.fiche.cocher(competence, resultat);
    }

    /// La compétence avec les malus subis (blessure grave, armure, équipement porté) et les renforts ou entraves
    /// des sorts. Pour un drone télépiloté, c'est [`Combat::valeur`] qui compte (le Pilotage de son opérateur).
    pub fn valeur(&self, competence: &str) -> Result<i32, CompetenceInconnue> {
        let mut valeur = self.fiche.valeur(competence)? + self.modificateur_magique();
        if self.reserve.is_some() {
            valeur += self.malus_de_reserve(competence); // la surcharge, un gilet lourd, un sac de randonnée
        }
        if self.iem() {
            valeur -= self.fiche.bonus_implants(competence); // les implants sont coupés
        }
        for armure in [&self.armure, &self.armure_implantee].into_iter().flatten() {
            valeur += armure.malus_pour(competence);
        }
        Ok(valeur)
    }

    fn malus_de_reserve(&self, competence: &str) -> i32 {
        match &self.reserve {
            None => 0,
            Some(ReserveCombattant::Pnj(reserve)) => reserve.malus(competence),
            Some(ReserveCombattant::Inventaire(armurerie)) => {
                let Fiche::Personnage(p) = &self.fiche else {
                    return 0;
                };
                let Ok(mut perso) = p.try_borrow_mut() else {
                    return 0;
                };
                let armes: &Vec<Arme> = armurerie;
                Inventaire::new(&mut perso, armes).map_or(0, |i| i.malus(competence))
            }
        }
    }

    /// Travaille sur sa réserve : celle du PNJ, ou l'inventaire du personnage, relu dans sa fiche le temps du
    /// travail. `None` s'il recharge sans compter.
    fn avec_reserve<R>(
        &mut self,
        travail: impl FnOnce(&mut dyn Reserve) -> Result<R, InventaireImpossible>,
    ) -> Result<Option<R>, ActionImpossible> {
        match &mut self.reserve {
            None => Ok(None),
            Some(ReserveCombattant::Pnj(reserve)) => Ok(Some(travail(reserve)?)),
            Some(ReserveCombattant::Inventaire(armurerie)) => {
                let armurerie = Rc::clone(armurerie);
                let Fiche::Personnage(p) = &self.fiche else {
                    return Err(impossible(format!("{} n'a pas d'inventaire.", self.nom)));
                };
                let mut perso = p
                    .try_borrow_mut()
                    .map_err(|_| impossible(format!("La fiche de {} est déjà prise.", self.nom)))?;
                let armes: &Vec<Arme> = &armurerie;
                let mut inventaire = Inventaire::new(&mut perso, armes)?;
                Ok(Some(travail(&mut inventaire)?))
            }
        }
    }

    /// La somme des renforts et des entraves des sorts.
    pub fn modificateur_magique(&self) -> i32 {
        self.effets
            .iter()
            .filter(|e| e.nature == "renfort" || e.nature == "entrave")
            .map(|e| e.valeur)
            .sum()
    }

    /// Une IEM lui a coupé l'électronique pour le round (REGLES.md 7.10).
    pub fn iem(&self) -> bool {
        self.effets.iter().any(|e| e.nature == NATURE_IEM)
    }

    /// La meilleure armure, portée ou implantée (elles ne se cumulent pas), plus celle des sorts. Sous une IEM,
    /// l'armure implantée ne protège plus.
    pub fn protection(&self) -> i32 {
        let magique: i32 = self
            .effets
            .iter()
            .filter(|e| e.nature == "protection")
            .map(|e| e.valeur)
            .sum();
        let implantee = if self.iem() {
            None
        } else {
            self.armure_implantee.as_ref()
        };
        let armures = [self.armure.as_ref(), implantee]
            .into_iter()
            .flatten()
            .map(Armure::protection_totale);
        armures.max().unwrap_or(0) + magique
    }

    /// Hors combat, un renfort ou une entrave d'un round vaut pour le prochain jet seulement.
    pub fn consommer_effets_du_jet(&mut self) {
        self.effets
            .retain(|e| e.persistant || e.rounds.is_none() || e.nature == "protection");
    }

    pub fn conscient(&self) -> bool {
        self.fiche.etat() == Etat::Actif
    }

    /// Parti ou rendu : il ne joue plus (REGLES.md 7.8).
    pub fn hors_combat(&self) -> bool {
        matches!(self.moral, Moral::Parti | Moral::Rendu)
    }
}

impl Soigneur for Combattant {
    fn nom(&self) -> &str {
        &self.nom
    }

    fn valeur(&self, competence: &str) -> Result<i32, CompetenceInconnue> {
        Combattant::valeur(self, competence)
    }

    fn cocher(&mut self, competence: &str, resultat: &Resultat) {
        Combattant::cocher(self, competence, resultat);
    }
}

impl Pilote for Combattant {
    fn protection(&self) -> i32 {
        Combattant::protection(self)
    }

    fn perdre_pv(&mut self, degats: i32) {
        let pv = 0.max(self.fiche.pv() - degats);
        self.fiche.set_pv(pv);
    }
}

// --- Les rapports --------------------------------------------------------------------------------------------

/// Le test de moral d'un ennemi, au début de son tour (REGLES.md 7.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RapportMoral {
    pub qui: String,
    pub declencheurs: Vec<String>,
    /// `None` : il a choisi de fuir ou de se rendre sans test (le plan du round, REGLES.md 7.8).
    pub test: Option<Resultat>,
    /// Ce qu'il devient : `Normal` s'il tient, `EnFuite` ou `Rendu` s'il craque.
    pub moral: Moral,
}

/// Ce que des dégâts ont fait à leur victime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RapportBlessure {
    pub victime: String,
    pub degats: i32,
    pub pv_avant: i32,
    pub pv_apres: i32,
    pub blessure_grave: bool,
    pub test_constitution: Option<Resultat>,
    pub etat: Etat,
    pub mort_instantanee: bool,
}

/// Une attaque complète.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RapportAttaque {
    pub attaquant: String,
    pub cible: String,
    pub attaque: Resultat,
    pub defense: Option<Resultat>,
    pub issue: Issue,
    /// Qui a pris le coup (la cible, ou l'attaquant sur une riposte).
    pub touche: Option<String>,
    pub degats_bruts: i32,
    pub protection: i32,
    pub blessure: Option<RapportBlessure>,
    pub effets: Vec<String>,
}

impl RapportAttaque {
    fn nouveau(
        attaquant: &str,
        cible: &str,
        attaque: Resultat,
        defense: Option<Resultat>,
        issue: Issue,
    ) -> Self {
        Self {
            attaquant: attaquant.to_string(),
            cible: cible.to_string(),
            attaque,
            defense,
            issue,
            touche: None,
            degats_bruts: 0,
            protection: 0,
            blessure: None,
            effets: Vec::new(),
        }
    }
}

/// Un tir sur un véhicule (REGLES.md 12.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RapportTirVehicule {
    pub attaquant: String,
    pub vehicule: String,
    pub partie: String,
    pub attaque: Option<Resultat>,
    pub touche: bool,
    pub degats_bruts: i32,
    pub blindage: i32,
    pub structure_perdue: i32,
    pub etat: String,
    pub effets: Vec<String>,
}

/// Un éperonnage (REGLES.md 12.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RapportEperonnage {
    pub attaquant: String,
    pub cible: String,
    pub attaque: Resultat,
    pub defense: Resultat,
    pub touche: bool,
    pub degats: i32,
    /// Contre un véhicule.
    pub structure_cible: Option<i32>,
    /// Contre un piéton.
    pub blessure: Option<RapportBlessure>,
    /// Ce que l'attaquant prend sur sa propre structure.
    pub recul: i32,
    pub effets: Vec<String>,
}

/// Ce qu'une cible prend dans la zone : son esquive, ses dégâts, ses effets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RapportCibleZone {
    pub qui: String,
    pub esquive: Option<Resultat>,
    pub couvert_lourd: bool,
    /// Après déviation, esquive et couvert, avant l'armure.
    pub degats_bruts: i32,
    pub protection: i32,
    pub blessure: Option<RapportBlessure>,
    /// Contre un éclat aveuglant.
    pub test_constitution: Option<Resultat>,
    pub effets: Vec<String>,
}

/// Un véhicule pris dans la zone : (nom, structure perdue, état, effets).
pub type VehiculeTouche = (String, i32, String, Vec<String>);

/// Une attaque de zone (REGLES.md 7.9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RapportZone {
    pub attaquant: String,
    pub arme: String,
    pub competence: String,
    pub attaque: Resultat,
    pub issue: IssueZone,
    /// Le jet de dégâts, le même pour toute la zone.
    pub jet_degats: i32,
    pub cibles: Vec<RapportCibleZone>,
    pub vehicules: Vec<VehiculeTouche>,
    pub effets: Vec<String>,
}

/// Une embuscade (REGLES.md 7.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RapportEmbuscade {
    /// Le jet des agresseurs.
    pub discretion: Resultat,
    /// Le jet des victimes.
    pub perception: Resultat,
    /// Vrai si les victimes sont surprises.
    pub surpris: bool,
}

/// Perception des victimes contre Discrétion des agresseurs (REGLES.md 7.1). Comme pour une esquive, une égalité
/// profite aux victimes.
pub fn tester_embuscade(
    des: &mut Des,
    perception_victimes: i32,
    discretion_agresseurs: i32,
) -> RapportEmbuscade {
    let discretion = tester(des, discretion_agresseurs, Difficulte::Normale, false, 0);
    let perception = tester(des, perception_victimes, Difficulte::Normale, false, 0);
    let surpris = opposer(&discretion, &perception, true) == Issue::Attaquant;
    RapportEmbuscade {
        discretion,
        perception,
        surpris,
    }
}

// --- Les côtés -------------------------------------------------------------------------------------------------

/// Deux côtés : les ennemis contre le joueur et ses alliés ; les neutres ne sont du côté de personne.
fn cote(camp: &str) -> Option<&'static str> {
    match camp {
        "neutres" => None,
        "ennemis" => Some("ennemis"),
        _ => Some("joueurs"),
    }
}

/// Deux combattants du même côté : sur la carte, l'un traverse la case de l'autre (REGLES.md 7.11).
pub fn meme_cote(a: &Combattant, b: &Combattant) -> bool {
    cote(&a.camp).is_some() && cote(&a.camp) == cote(&b.camp)
}

/// Il bloque encore le passage : conscient, et ni parti ni rendu.
pub fn debout(combattant: &Combattant) -> bool {
    combattant.conscient() && !combattant.hors_combat()
}

/// Le couvert que donne un abri de la carte.
fn couvert_de_l_abri(abri: Abri) -> Couvert {
    match abri {
        Abri::Partiel => Couvert::Partiel,
        Abri::Lourd => Couvert::Lourd,
        Abri::Aucun | Abri::Coupe => Couvert::Aucun,
    }
}

fn plus_protecteur(a: Couvert, b: Couvert) -> Couvert {
    if a.valeur() <= b.valeur() { a } else { b }
}

/// Initiative : Dextérité décroissante, Perception pour départager (REGLES.md 7.1).
fn initiative(combattant: &Combattant) -> (i32, i32) {
    (
        combattant.fiche.carac(Caracteristique::Dexterite),
        combattant.fiche.competence("Perception").unwrap_or(0),
    )
}

/// La place d'un combattant sur la carte : son indice dans le combat, et son nom pour les messages. Deux pions
/// sont égaux quand ils ont le même indice.
#[derive(Debug, Clone)]
pub struct Pion {
    pub indice: usize,
    pub nom: String,
}

impl Pion {
    pub fn nouveau(indice: usize, nom: &str) -> Self {
        Self {
            indice,
            nom: nom.to_string(),
        }
    }
}

impl PartialEq for Pion {
    fn eq(&self, autre: &Self) -> bool {
        self.indice == autre.indice
    }
}

impl Eq for Pion {}

impl Hash for Pion {
    fn hash<H: Hasher>(&self, etat: &mut H) {
        self.indice.hash(etat);
    }
}

impl fmt::Display for Pion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.nom)
    }
}

// --- Les options ---------------------------------------------------------------------------------------------

/// Les réglages d'un combat à l'ouverture.
#[derive(Debug, Clone, Default)]
pub struct OptionsCombat {
    pub curseur: Curseur,
    /// Les indices des combattants surpris : ils perdent le premier round.
    pub surpris: Vec<usize>,
    /// Le moteur fait respecter l'ordre d'initiative : seul celui dont c'est le tour agit, puis `fin_de_tour`
    /// passe au suivant. La démo et les tests de mécanique s'en passent.
    pub tour_par_tour: bool,
    pub decor: Decor,
    /// Le combat se joue sur une carte en cases hexagonales (REGLES.md 7.11) ; sans carte, comme avant.
    pub carte: Option<Carte<Pion>>,
}

/// Qui choisit le bonus d'une réussite majeure, une fois qu'elle est tombée : (celui qui frappe, sa victime, les
/// options).
pub type ChoixDeBonus<'a> = dyn FnMut(&Combattant, &Combattant, &[BonusMajeure]) -> BonusMajeure + 'a;

/// Le bonus d'une réussite majeure : décidé d'avance, ou choisi quand elle tombe.
pub enum Majeure<'a> {
    Bonus(BonusMajeure),
    Choix(&'a mut ChoixDeBonus<'a>),
}

impl Default for Majeure<'_> {
    fn default() -> Self {
        Majeure::Bonus(BonusMajeure::DeSupplementaire)
    }
}

impl fmt::Debug for Majeure<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Majeure::Bonus(b) => write!(f, "Bonus({b:?})"),
            Majeure::Choix(_) => f.write_str("Choix(…)"),
        }
    }
}

/// Les réglages d'une attaque, avec les valeurs par défaut de la 0.3.
#[derive(Debug)]
pub struct OptionsAttaque<'a> {
    /// La défense de la cible au corps à corps ; aucune : elle ne se défend pas.
    pub defense: Option<Defense>,
    /// En plus du couvert que la cible a pris elle-même ; le plus fort des deux joue (ils ne se cumulent pas).
    pub couvert: Couvert,
    pub bonus_majeure: Majeure<'a>,
    /// Par défaut, le code la fixe (`difficulte_contre`) ; une valeur donnée la remplace.
    pub difficulte: Option<Difficulte>,
    /// D'où il attaque, si c'est d'un véhicule en mouvement (12.4).
    pub tireur: &'a str,
}

impl Default for OptionsAttaque<'_> {
    fn default() -> Self {
        Self {
            defense: None,
            couvert: Couvert::Aucun,
            bonus_majeure: Majeure::default(),
            difficulte: None,
            tireur: A_PIED,
        }
    }
}

/// Les réglages d'une attaque de zone, avec les valeurs par défaut de la 0.3.
#[derive(Debug)]
pub struct OptionsZone<'a> {
    pub couverts_lourds: Vec<usize>,
    pub sans_esquive: Vec<usize>,
    /// Ceux qui sont tout près du lanceur, touchés à sa place s'il fait une maladresse.
    pub voisins: Vec<usize>,
    pub difficulte: Difficulte,
    pub vehicules: Vec<&'a mut Engin>,
    pub tireur: &'a str,
}

impl Default for OptionsZone<'_> {
    fn default() -> Self {
        Self {
            couverts_lourds: Vec::new(),
            sans_esquive: Vec::new(),
            voisins: Vec::new(),
            difficulte: Difficulte::Normale,
            vehicules: Vec::new(),
            tireur: A_PIED,
        }
    }
}

// --- Le combat -------------------------------------------------------------------------------------------------

/// Un combat en cours. Les méthodes renvoient des rapports que le MJ raconte.
#[derive(Debug, Clone)]
pub struct Combat {
    /// Les dés du combat (ceux de la session, qu'elle lui prête le temps du combat).
    pub des: Des,
    pub curseur: Curseur,
    pub decor: Decor,
    pub carte: Option<Carte<Pion>>,
    pub round: i32,
    pub tour_par_tour: bool,
    /// Les combattants, dans l'ordre où ils sont entrés : leur indice les désigne.
    pub combattants: Vec<Combattant>,
    /// Les indices des combattants, dans l'ordre d'initiative.
    pub ordre: Vec<usize>,
    /// La place, dans l'ordre, de celui dont c'est le tour.
    pub actif: Option<usize>,
    /// Les effets persistants, en attente d'être racontés.
    pub sauvegardes: Vec<RapportSauvegarde>,
    /// Les rounds de fumée qui restent : tirer à travers, c'est un couvert lourd.
    pub fumee: i32,
    /// Le temps qu'il fait, dehors : ce que perd tout tir à distance (REGLES.md 15.3).
    pub malus_tir: i32,
    /// Et ce que perd en plus un tir à longue portée.
    pub malus_tir_long: i32,
}

fn trier_par_initiative(ordre: &mut [usize], combattants: &[Combattant]) {
    let cle = |i: &usize| {
        combattants
            .get(*i)
            .map(initiative)
            .unwrap_or((i32::MIN, i32::MIN))
    };
    // Décroissant et stable, comme sorted(..., reverse=True) : à égalité, l'ordre d'entrée.
    ordre.sort_by_key(|i| std::cmp::Reverse(cle(i)));
}

impl Combat {
    /// Ouvre un combat : les combattants sont rangés dans l'ordre d'initiative, les surpris marqués.
    pub fn nouveau(des: Des, combattants: Vec<Combattant>, options: OptionsCombat) -> Self {
        let mut ordre: Vec<usize> = (0..combattants.len()).collect();
        trier_par_initiative(&mut ordre, &combattants);
        let mut combat = Self {
            des,
            curseur: options.curseur,
            decor: options.decor,
            carte: options.carte,
            round: 1,
            tour_par_tour: options.tour_par_tour,
            combattants,
            ordre,
            actif: None,
            sauvegardes: Vec::new(),
            fumee: 0,
            malus_tir: 0,
            malus_tir_long: 0,
        };
        for i in options.surpris {
            if let Some(c) = combat.combattants.get_mut(i) {
                c.surpris = true;
            }
        }
        combat.actif = combat.prochain(0);
        combat
    }

    fn c(&self, i: usize) -> Result<&Combattant, ActionImpossible> {
        self.combattants
            .get(i)
            .ok_or_else(|| impossible(format!("Pas de combattant n° {i} dans ce combat.")))
    }

    fn c_mut(&mut self, i: usize) -> Result<&mut Combattant, ActionImpossible> {
        self.combattants
            .get_mut(i)
            .ok_or_else(|| impossible(format!("Pas de combattant n° {i} dans ce combat.")))
    }

    /// Le combattant de cet indice.
    pub fn combattant(&self, i: usize) -> Option<&Combattant> {
        self.combattants.get(i)
    }

    pub fn combattant_mut(&mut self, i: usize) -> Option<&mut Combattant> {
        self.combattants.get_mut(i)
    }

    /// Son pion sur la carte (qu'il y soit ou non).
    pub fn pion(&self, i: usize) -> Option<Pion> {
        self.combattants.get(i).map(|c| Pion::nouveau(i, c.nom()))
    }

    fn nom(&self, i: usize) -> String {
        self.combattants
            .get(i)
            .map_or_else(|| format!("n° {i}"), |c| c.nom.clone())
    }

    /// La compétence d'un combattant, avec tous ses malus (voir [`Combattant::valeur`]). Un drone télépiloté agit
    /// avec le Pilotage de son opérateur, ou son Piratage (Technologie) par un neuroport.
    pub fn valeur(&self, qui: usize, competence: &str) -> Result<i32, ActionImpossible> {
        self.valeur_par(qui, competence, 0)
    }

    fn valeur_par(&self, qui: usize, competence: &str, profondeur: usize) -> Result<i32, ActionImpossible> {
        let c = self.c(qui)?;
        if let Some(op) = c.operateur {
            if profondeur > self.combattants.len() {
                return Ok(0); // une boucle d'opérateurs : personne ne pilote
            }
            let mut pilotage = self.valeur_par(op, "Pilotage", profondeur + 1).unwrap_or(0);
            if self
                .combattants
                .get(op)
                .is_some_and(|o| o.fiche.a_implant(NEUROPORT))
            {
                pilotage = pilotage.max(self.valeur_par(op, "Technologie", profondeur + 1).unwrap_or(0));
            }
            return Ok(pilotage + c.modificateur_magique());
        }
        Ok(c.valeur(competence)?)
    }

    fn valeur_ou_zero(&self, qui: usize, competence: &str) -> i32 {
        self.valeur(qui, competence).unwrap_or(0)
    }

    // --- Le tour de parole -------------------------------------------------------------------------------

    /// L'indice de celui qui joue ; `None` si plus personne ne peut agir.
    pub fn au_tour_de(&self) -> Option<usize> {
        self.actif.and_then(|a| self.ordre.get(a).copied())
    }

    /// Un nouveau venu entre dans le combat, à sa place dans l'ordre d'initiative. Placé après celui qui joue, il
    /// agit dès ce round ; placé avant, au round suivant. Rend son indice. Refusé si sa fiche de personnage est déjà
    /// celle d'un combattant.
    pub fn rejoindre(&mut self, combattant: Combattant) -> Result<usize, ActionImpossible> {
        if let Fiche::Personnage(p) = &combattant.fiche {
            let deja = self
                .combattants
                .iter()
                .any(|c| c.fiche.personnage().is_some_and(|q| Rc::ptr_eq(p, q)));
            if deja {
                return Err(impossible(format!("{} est déjà dans le combat.", combattant.nom)));
            }
        }
        let joue = self.au_tour_de();
        let indice = self.combattants.len();
        self.combattants.push(combattant);
        let mut ordre = self.ordre.clone();
        ordre.push(indice);
        trier_par_initiative(&mut ordre, &self.combattants);
        self.ordre = ordre;
        self.actif = match joue {
            Some(j) => self.ordre.iter().position(|&i| i == j),
            None => self.prochain(0),
        };
        Ok(indice)
    }

    fn prochain(&self, debut: usize) -> Option<usize> {
        (debut..self.ordre.len()).find(|&i| self.ordre.get(i).is_some_and(|&c| self.peut_agir(c)))
    }

    /// Passe au suivant dans l'ordre d'initiative, en sautant ceux qui ne peuvent pas agir. Après le dernier, le
    /// round se clôt tout seul : renvoie alors les tests des mourants. Au début de chaque tour, les effets
    /// persistants mordent leur victime (voir `sauvegardes`).
    pub fn fin_de_tour(&mut self) -> Vec<(String, Resultat)> {
        let mut tests = Vec::new();
        if let Some(joue) = self.au_tour_de() {
            self.fin_du_tour(joue);
        }
        loop {
            let suivant = self.actif.and_then(|a| self.prochain(a + 1));
            match suivant {
                None => tests.extend(self.fin_de_round()),
                Some(s) => self.actif = Some(s),
            }
            let Some(joue) = self.au_tour_de() else {
                return tests;
            };
            if self.debut_de_tour(joue) {
                return tests;
            }
        }
    }

    /// Un ennemi en fuite part à la fin de son prochain tour (REGLES.md 7.8) : il quitte aussi la carte.
    pub fn fin_du_tour(&mut self, qui: usize) {
        let Some(c) = self.combattants.get_mut(qui) else {
            return;
        };
        if c.moral == Moral::EnFuite {
            c.tours_avant_de_partir -= 1;
            if c.tours_avant_de_partir <= 0 {
                c.moral = Moral::Parti;
                let pion = Pion::nouveau(qui, &c.nom);
                if let Some(carte) = &mut self.carte {
                    carte.retirer(&pion);
                }
            }
        }
    }

    /// Un jet de sauvegarde par effet persistant : Constitution contre une brûlure, Volonté contre une entrave
    /// (REGLES.md 10.6). Renvoie faux si le combattant ne peut plus agir.
    fn debut_de_tour(&mut self, qui: usize) -> bool {
        let mut k = 0;
        loop {
            let Some(c) = self.combattants.get(qui) else {
                return false;
            };
            let Some(effet) = c.effets.get(k) else {
                break;
            };
            if !effet.persistant {
                k += 1;
                continue;
            }
            let attaque = effet.nature == "attaque";
            let carac = if attaque {
                Caracteristique::Constitution
            } else {
                Caracteristique::Volonte
            };
            let valeur = c.fiche.carac(carac);
            let (nom, sort) = (c.nom.clone(), effet.sort.clone());
            let test = tester(&mut self.des, valeur, Difficulte::Normale, false, 0);
            let mut rapport = RapportSauvegarde {
                qui: nom,
                sort,
                test,
                degats: 0,
                fini: false,
            };
            if !test.reussi() && attaque {
                rapport.degats = en_i32(self.des.jet_texte(DEGATS_PERSISTANTS).unwrap_or(0));
                let _ = self.appliquer_degats(qui, rapport.degats);
            }
            let Some(effet) = self.combattants.get_mut(qui).and_then(|c| c.effets.get_mut(k)) else {
                break;
            };
            effet.sauvegardes += 1;
            rapport.fini = test.reussi() || effet.sauvegardes >= SAUVEGARDES_MAX;
            if rapport.fini {
                if let Some(c) = self.combattants.get_mut(qui) {
                    c.effets.remove(k);
                }
            } else {
                k += 1;
            }
            self.sauvegardes.push(rapport);
        }
        self.peut_agir(qui)
    }

    // --- Ce que chacun peut faire ------------------------------------------------------------------------

    /// Conscient, ni parti ni rendu, et pas surpris au premier round. Un drone télépiloté n'a pas de tour à lui ;
    /// un drone coupé par une IEM ne fait rien.
    pub fn peut_agir(&self, qui: usize) -> bool {
        let Some(c) = self.combattants.get(qui) else {
            return false;
        };
        if c.operateur.is_some() || (c.drone.is_some() && c.iem()) {
            return false;
        }
        c.conscient() && !c.hors_combat() && !(c.surpris && self.round == 1)
    }

    /// Une action simple sans autre effet sur le combat, par exemple lancer un sort.
    pub fn action_simple(&mut self, qui: usize) -> Result<(), ActionImpossible> {
        self.agir(qui, TypeAction::Simple)
    }

    /// Dépense une action de ce type sans autre effet sur le combat (`_agir` de la 0.3) : ce que le MJ joue pour le
    /// joueur (parler, une action libre), et ce que la session des outils fait coûter (sortir un objet du sac,
    /// ramasser une arme, déclencher des fumigènes). Refusée si ce n'est pas son tour ou si son budget du round ne
    /// le permet plus.
    pub fn agir(&mut self, qui: usize, action: TypeAction) -> Result<(), ActionImpossible> {
        self.agir_par(qui, action, 0)
    }

    fn agir_par(
        &mut self,
        qui: usize,
        action: TypeAction,
        profondeur: usize,
    ) -> Result<(), ActionImpossible> {
        let c = self.c(qui)?;
        if let Some(op) = c.operateur {
            if c.iem() || !c.conscient() || profondeur > self.combattants.len() {
                return Err(impossible(format!("{} ne répond plus.", c.nom)));
            }
            // piloter le drone coûte une action simple
            return self.agir_par(op, TypeAction::Simple, profondeur + 1);
        }
        if !self.peut_agir(qui) {
            return Err(impossible(format!("{} ne peut pas agir.", c.nom)));
        }
        if self.tour_par_tour && self.au_tour_de() != Some(qui) {
            let joue = self
                .au_tour_de()
                .map_or_else(|| "personne".to_string(), |j| self.nom(j));
            return Err(impossible(format!(
                "Ce n'est pas le tour de {} : c'est au tour de {joue}.",
                c.nom
            )));
        }
        self.c_mut(qui)?.budget.utiliser(action)
    }

    /// Un déplacement. Sur la carte (REGLES.md 7.11), il dit où il va : 6 cases au plus, 2 par case de terrain
    /// difficile, sans traverser d'obstacle ni d'ennemi debout. Un déplacement entamé est consommé en entier.
    /// Renvoie les cases parcourues sur la carte, `None` sans carte.
    pub fn deplacer(&mut self, qui: usize, vers: Option<Case>) -> Result<Option<i32>, ActionImpossible> {
        let c = self.c(qui)?;
        if c.a_vise {
            return Err(impossible(format!(
                "{} a visé : il ne peut plus se déplacer ce round.",
                c.nom
            )));
        }
        let mut arrivee = None;
        if self.carte.is_some() {
            let Some(vers) = vers else {
                return Err(impossible("Sur la carte, un déplacement dit où il va."));
            };
            let possibles = self.atteignables(qui)?;
            let Some(&cout) = possibles.get(&vers) else {
                return Err(impossible(format!(
                    "{} ne peut pas atteindre cette case en un déplacement ({} cases au plus, sans traverser \
                     d'obstacle ni d'ennemi).",
                    c.nom,
                    grille::CASES_PAR_DEPLACEMENT
                )));
            };
            arrivee = Some((Pion::nouveau(qui, &c.nom), vers, cout));
        }
        self.agir(qui, TypeAction::Deplacement)?;
        self.c_mut(qui)?.couvert = Couvert::Aucun; // il bouge : il quitte son couvert
        let Some((pion, vers, cout)) = arrivee else {
            return Ok(None);
        };
        if let Some(carte) = &mut self.carte {
            carte.positions.insert(pion, vers);
        }
        Ok(Some(cout))
    }

    /// Sur la carte, les cases où il peut finir un déplacement, avec ce qu'elles coûtent (REGLES.md 7.11) : 6 cases
    /// au plus, sans traverser d'obstacle ni d'ennemi debout (`grille::Carte::atteignables`, avec les côtés du
    /// combat). Refusé sans carte, ou s'il n'y est pas.
    pub fn atteignables(&self, qui: usize) -> Result<IndexMap<Case, i32>, ActionImpossible> {
        let c = self.c(qui)?;
        let Some(carte) = &self.carte else {
            return Err(impossible("Ce combat n'a pas de carte."));
        };
        let pion = Pion::nouveau(qui, &c.nom);
        if !carte.positions.contains_key(&pion) {
            return Err(impossible(format!("{} n'est pas sur la carte.", c.nom)));
        }
        let combattants = &self.combattants;
        carte
            .atteignables(
                &pion,
                |a, b| match (combattants.get(a.indice), combattants.get(b.indice)) {
                    (Some(a), Some(b)) => meme_cote(a, b),
                    _ => false,
                },
                |x| combattants.get(x.indice).is_some_and(debout),
                grille::CASES_PAR_DEPLACEMENT,
            )
            .map_err(|e| impossible(e.to_string()))
    }

    /// La case du combattant sur la carte ; aucune sans carte, ou s'il n'y est pas.
    pub fn position(&self, qui: usize) -> Option<Case> {
        self.carte
            .as_ref()?
            .positions
            .get(&Pion::nouveau(qui, ""))
            .copied()
    }

    /// Un déplacement pour gagner le couvert du décor (REGLES.md 7.2) : partiel si le décor est encombré, lourd
    /// s'il est fortifié, refusé s'il est dégagé. Il le garde jusqu'à son prochain autre déplacement ou jusqu'au
    /// corps à corps ; tirer ne le fait pas perdre. Sur la carte, ce n'est plus une action (7.11).
    pub fn se_mettre_a_couvert(&mut self, qui: usize) -> Result<Couvert, ActionImpossible> {
        if self.carte.is_some() {
            return Err(impossible(
                "Sur la carte, on se met à couvert en se plaçant derrière un obstacle.",
            ));
        }
        let couvert = self.decor.couvert();
        if couvert == Couvert::Aucun {
            return Err(impossible(
                "Le décor est dégagé : il n'y a rien pour se mettre à couvert.",
            ));
        }
        self.deplacer(qui, None)?;
        self.c_mut(qui)?.couvert = couvert;
        Ok(couvert)
    }

    /// Débloquer une arme enrayée par une maladresse (action mineure, REGLES.md 7.4).
    pub fn debloquer(&mut self, qui: usize) -> Result<(), ActionImpossible> {
        let c = self.c(qui)?;
        if c.arme_enrayee.is_none() || c.arme_enrayee != c.arme {
            return Err(impossible(format!("L'arme de {} n'est pas enrayée.", c.nom)));
        }
        self.agir(qui, TypeAction::Mineure)?;
        self.c_mut(qui)?.arme_enrayee = None;
        Ok(())
    }

    /// +20 au tir de ce round (action mineure), seulement sans se déplacer ce round.
    pub fn viser(&mut self, qui: usize) -> Result<(), ActionImpossible> {
        let c = self.c(qui)?;
        if c.budget.utilise(TypeAction::Deplacement) != 0 {
            return Err(impossible(format!(
                "{} s'est déplacé : il ne peut plus viser ce round.",
                c.nom
            )));
        }
        self.agir(qui, TypeAction::Mineure)?;
        let c = self.c_mut(qui)?;
        c.vise = true;
        c.a_vise = true;
        Ok(())
    }

    /// Prendre une autre arme en main, ou la ranger avec `None` (action mineure). `rangee` : l'arme était au fond
    /// du sac, et la sortir coûte une action simple (REGLES.md 13.9).
    pub fn degainer(&mut self, qui: usize, arme: Option<Arme>, rangee: bool) -> Result<(), ActionImpossible> {
        let action = if rangee {
            TypeAction::Simple
        } else {
            TypeAction::Mineure
        };
        self.agir(qui, action)?;
        let c = self.c_mut(qui)?;
        if let Some(a) = &arme
            && !c.munitions.contains_key(&a.nom)
        {
            c.charger(a);
        }
        if arme == c.arme_lachee {
            c.arme_lachee = None; // elle est reprise
        }
        c.arme = arme;
        Ok(())
    }

    /// Recharger l'arme en main. Les munitions comptées (REGLES.md 13.5) : on change de chargeur s'il en reste un
    /// garni sous la main ; un chargeur rapide recharge un barillet en une action mineure ; sinon, on garnit à la
    /// main.
    pub fn recharger(&mut self, qui: usize) -> Result<(), ActionImpossible> {
        let c = self.c(qui)?;
        let Some((arme, chargeur)) = c
            .arme
            .as_ref()
            .filter(|a| a.munitions.is_some())
            .and_then(|a| a.chargeur().map(|ch| (a.clone(), ch)))
        else {
            return Err(impossible(format!("{} n'a rien à recharger.", c.nom)));
        };
        let action = if chargeur.recharge == Recharge::Mineure {
            TypeAction::Mineure
        } else {
            TypeAction::Simple
        };
        if c.reserve.is_none() {
            self.agir(qui, action)?;
            self.c_mut(qui)?
                .munitions
                .insert(arme.nom.clone(), chargeur.capacite);
            return Ok(());
        }
        let restant = c.munitions.get(&arme.nom).copied().unwrap_or(0);
        let garni = self
            .c_mut(qui)?
            .avec_reserve(|r| Ok(r.a_un_chargeur_garni(&arme)))?
            .unwrap_or(false);
        if garni {
            let action = if a_chargeur(&arme) {
                action
            } else {
                TypeAction::Mineure
            };
            self.agir(qui, action)?;
            let c = self.c_mut(qui)?;
            if let Some(engage) = c.avec_reserve(|r| r.changer_chargeur(&arme, restant))? {
                c.munitions.insert(arme.nom.clone(), engage);
            }
        } else if a_chargeur(&arme) {
            // dit pourquoi : plus de chargeur garni, ou rangé dans le sac
            self.c_mut(qui)?
                .avec_reserve(|r| r.changer_chargeur(&arme, restant))?;
        } else {
            self.garnir(qui, false)?;
        }
        Ok(())
    }

    /// Garnit à la main (REGLES.md 13.5) : une action simple, pour un nombre de cartouches qui dépend de la
    /// compétence Armes à distance et du moyen (la main, un garnisseur, une lame-chargeur) ; l'action mineure du
    /// round, si elle y est consacrée, en ajoute 2. Une arme sans chargeur se garnit directement ; pour les autres,
    /// le chargeur de rechange le moins vide, ou à défaut celui de l'arme. Renvoie les cartouches garnies.
    pub fn garnir(&mut self, qui: usize, avec_la_mineure: bool) -> Result<i64, ActionImpossible> {
        let c = self.c(qui)?;
        let Some(arme) = c.arme.clone().filter(|a| a.munitions.is_some()) else {
            return Err(impossible(format!("{} n'a rien à garnir.", c.nom)));
        };
        if c.reserve.is_none() {
            return Err(impossible(
                "Les munitions ne sont pas comptées ici : recharge suffit.",
            ));
        }
        let competence = c.fiche.valeur(ARMES_A_DISTANCE).unwrap_or(0);
        let dans_l_arme = c.munitions.get(&arme.nom).copied().unwrap_or(0);
        let bonus = if avec_la_mineure { BONUS_ACTION_MINEURE } else { 0 };
        let directe = !a_chargeur(&arme);
        let garni = self.c_mut(qui)?.avec_reserve(|r| {
            let nombre = cadence(competence, r.moyen_de_garnir(&arme)) + bonus;
            if directe {
                r.garnir(&arme, nombre, Some(dans_l_arme))
            } else {
                // pas de chargeur de rechange à garnir : celui de l'arme
                r.garnir(&arme, nombre, None)
                    .or_else(|_| r.garnir(&arme, nombre, Some(dans_l_arme)))
            }
        })?;
        let Some((garnies, contenu)) = garni else {
            return Err(impossible(
                "Les munitions ne sont pas comptées ici : recharge suffit.",
            ));
        };
        self.agir(qui, TypeAction::Simple)?;
        if avec_la_mineure {
            self.agir(qui, TypeAction::Mineure)?;
        }
        if let Some(contenu) = contenu {
            self.c_mut(qui)?.munitions.insert(arme.nom.clone(), contenu);
        }
        Ok(garnies)
    }

    // --- L'attaque ---------------------------------------------------------------------------------------

    /// Une attaque complète : jets, défense, dégâts et blessures (REGLES.md 7.3 à 7.6).
    pub fn attaquer(
        &mut self,
        attaquant: usize,
        cible: usize,
        options: OptionsAttaque<'_>,
    ) -> Result<RapportAttaque, ActionImpossible> {
        let OptionsAttaque {
            defense,
            couvert,
            mut bonus_majeure,
            difficulte,
            tireur,
        } = options;
        let (a, c) = (self.c(attaquant)?, self.c(cible)?);
        if c.fiche.etat() == Etat::Mort {
            return Err(impossible(format!("{} est déjà mort.", c.nom)));
        }
        if c.moral == Moral::Parti {
            return Err(impossible(format!("{} a quitté le combat.", c.nom)));
        }
        let arme = a.arme_en_main().clone();
        if arme.zone.as_deref().is_some_and(|z| !z.is_empty()) {
            return Err(impossible(format!(
                "{} est une arme de zone : elle se joue avec l'attaque de zone (attaquer_zone).",
                arme.nom
            )));
        }
        self.verifier_arme_utilisable(attaquant, &arme)?;
        verifier_tireur(&arme, tireur)?;
        if let Some(raison) = self.raison_de_ne_pas_attaquer(attaquant, cible) {
            return Err(impossible(raison));
        }
        let couvert = plus_protecteur(couvert, self.couvert_sur_la_carte(attaquant, cible));
        self.agir(attaquant, TypeAction::Simple)?;

        let difficulte = difficulte.unwrap_or_else(|| self.difficulte_contre(cible));
        let modificateur = self.modificateur_d_attaque(attaquant, &arme, cible, couvert, tireur);
        let mut effets = Vec::new();
        if arme.corps_a_corps() {
            // au contact, plus personne n'est à couvert
            self.c_mut(attaquant)?.couvert = Couvert::Aucun;
            self.c_mut(cible)?.couvert = Couvert::Aucun;
        } else {
            let a = self.c_mut(attaquant)?;
            a.vise = false;
            if arme.munitions.is_some() {
                *a.munitions.entry(arme.nom.clone()).or_insert(0) -= 1;
            } else if arme.a(Propriete::Lancer) {
                a.arme = None;
                effets.push(format!("{} est lancée et n'est plus en main.", arme.nom));
            }
        }

        let valeur = self.valeur(attaquant, &arme.competence)?;
        let attaque = tester(&mut self.des, valeur, difficulte, true, modificateur);
        self.c(attaquant)?.cocher(&arme.competence, &attaque);
        if attaque.degre == Degre::Maladresse && arme.a(Propriete::Fragile) {
            self.c_mut(attaquant)?.arme = None;
            effets.push(format!("{} se brise.", arme.nom));
        }
        if attaque.degre == Degre::Maladresse {
            self.maladresse(attaquant, &arme, &mut effets)?;
        }

        // La défense : seulement au corps à corps, une gratuite par round, puis −20 par défense en plus
        let mut resultat_defense = None;
        let c = self.c(cible)?;
        let defense =
            defense.filter(|_| arme.corps_a_corps() && c.conscient() && !(c.surpris && self.round == 1));
        let issue = if let Some(defense) = defense {
            let valeur_defense = self.valeur_de_defense(cible, defense)?;
            let c = self.c_mut(cible)?;
            c.defenses_ce_round += 1;
            c.desequilibre = false;
            let competence_defense = if defense == Defense::Esquive {
                "Esquive"
            } else {
                CORPS_A_CORPS
            };
            let resultat = tester(&mut self.des, valeur_defense, Difficulte::Normale, true, 0);
            self.c(cible)?.cocher(competence_defense, &resultat);
            resultat_defense = Some(resultat);
            opposer(&attaque, &resultat, defense == Defense::Esquive)
        } else if attaque.reussi() {
            Issue::Attaquant
        } else {
            Issue::Personne
        };

        let (nom_a, nom_c) = (self.nom(attaquant), self.nom(cible));
        let mut rapport = RapportAttaque::nouveau(&nom_a, &nom_c, attaque, resultat_defense, issue);
        rapport.effets = effets;
        match (issue, defense, resultat_defense) {
            (Issue::Attaquant, _, _) => {
                self.infliger(
                    attaquant,
                    &arme,
                    attaque.degre,
                    cible,
                    &mut bonus_majeure,
                    &mut rapport,
                )?;
            }
            (Issue::Defenseur, Some(Defense::Riposte), Some(riposte)) => {
                let arme_riposte = self.c(cible)?.arme_de_melee().clone();
                self.infliger(
                    cible,
                    &arme_riposte,
                    riposte.degre,
                    attaquant,
                    &mut bonus_majeure,
                    &mut rapport,
                )?;
            }
            _ => {}
        }
        Ok(rapport)
    }

    /// Tout ce qui s'ajoute ou se retranche au jet d'attaque, sans toucher à l'état du combat.
    fn modificateur_d_attaque(
        &self,
        attaquant: usize,
        arme: &Arme,
        cible: usize,
        couvert: Couvert,
        tireur: &str,
    ) -> i32 {
        let (Some(a), Some(c)) = (self.combattants.get(attaquant), self.combattants.get(cible)) else {
            return 0;
        };
        let mut modificateur = arme.bonus_sans(a.iem()).jet + malus_tireur(tireur).unwrap_or(0);
        if !arme.corps_a_corps() {
            modificateur += couvert.valeur().min(c.couvert.valeur()) + self.malus_tir;
            if arme.portee == Portee::Longue {
                modificateur += self.malus_tir_long;
            }
            if a.vise {
                modificateur += BONUS_VISER;
            }
        }
        modificateur
    }

    /// Le d6 d'une maladresse (REGLES.md 7.4) : arme lâchée, déséquilibre, ou enrayement (au corps à corps, l'arme
    /// lâchée).
    fn maladresse(
        &mut self,
        attaquant: usize,
        arme: &Arme,
        effets: &mut Vec<String>,
    ) -> Result<(), ActionImpossible> {
        let d6 = self.des.lancer(6);
        let a = self.c_mut(attaquant)?;
        let en_main = a.arme.as_ref() == Some(arme);
        if d6 == 3 || d6 == 4 {
            a.desequilibre = true;
            effets.push(format!(
                "Déséquilibre : {} a {MALUS_DESEQUILIBRE} à sa prochaine défense.",
                a.nom
            ));
        } else if d6 >= 5 && !arme.corps_a_corps() {
            if en_main {
                a.arme_enrayee = Some(arme.clone());
                effets.push(format!(
                    "{} s'enraye : une action mineure pour la débloquer.",
                    arme.nom
                ));
            }
        } else if en_main {
            // 1-2, et 5-6 au corps à corps
            a.arme = None;
            a.arme_lachee = Some(arme.clone());
            effets.push(format!(
                "{} lâche {} : la reprendre coûte une action mineure.",
                a.nom, arme.nom
            ));
        }
        Ok(())
    }

    // --- Ce que le code décide à la place du MJ (REGLES.md 7.3, 7.4) ---------------------------------------

    /// Inconscient, surpris au premier round ou rendu : on ne se défend pas.
    pub fn peut_se_defendre(&self, cible: usize) -> bool {
        self.combattants
            .get(cible)
            .is_some_and(|c| c.conscient() && c.moral != Moral::Rendu && !(c.surpris && self.round == 1))
    }

    /// Facile contre une cible qui ne peut pas se défendre, Normale sinon.
    pub fn difficulte_contre(&self, cible: usize) -> Difficulte {
        if self.peut_se_defendre(cible) {
            Difficulte::Normale
        } else {
            Difficulte::Facile
        }
    }

    /// La valeur contre laquelle un jet de défense se lancerait maintenant : la compétence, −20 par défense déjà
    /// faite ce round, −20 de déséquilibre, et le bonus de l'arme pour une riposte (REGLES.md 7.3).
    pub fn valeur_de_defense(&self, cible: usize, defense: Defense) -> Result<i32, ActionImpossible> {
        let c = self.c(cible)?;
        let malus = MALUS_DEFENSE_SUPPLEMENTAIRE * c.defenses_ce_round
            + if c.desequilibre { MALUS_DESEQUILIBRE } else { 0 };
        Ok(match defense {
            Defense::Esquive => self.valeur(cible, "Esquive")? + malus,
            Defense::Riposte => self.valeur(cible, CORPS_A_CORPS)? + c.arme_de_melee().bonus().jet + malus,
        })
    }

    /// La meilleure de ses deux défenses au corps à corps ; à égalité, l'esquive.
    pub fn defense_par_defaut(&self, defenseur: usize) -> Defense {
        let esquive = self.valeur_ou_zero(defenseur, "Esquive");
        let bonus = self
            .combattants
            .get(defenseur)
            .map_or(0, |c| c.arme_de_melee().bonus().jet);
        let riposte = self.valeur_ou_zero(defenseur, CORPS_A_CORPS) + bonus;
        if riposte > esquive {
            Defense::Riposte
        } else {
            Defense::Esquive
        }
    }

    /// Les bonus qu'une réussite majeure peut vraiment donner : un seul, c'est qu'il n'y a pas de choix.
    pub fn options_majeure(attaquant: &Combattant, cible: &Combattant) -> Vec<BonusMajeure> {
        let mut options = vec![BonusMajeure::DeSupplementaire];
        if cible.arme.is_some() && cible.drone.is_none() {
            options.push(BonusMajeure::Desarmer);
        }
        if attaquant.arme_en_main().corps_a_corps() {
            options.push(BonusMajeure::Repousser);
        }
        options
    }

    /// Le pourcentage de chances de réussir son jet d'attaque, pour le menu du joueur. Il ne compte pas la défense
    /// de la cible au corps à corps : c'est le jet contre lequel elle oppose le sien. Une compétence inconnue vaut 0.
    pub fn chance_de_toucher(&self, attaquant: usize, cible: usize, couvert: Couvert, tireur: &str) -> u32 {
        if self.raison_de_ne_pas_attaquer(attaquant, cible).is_some() {
            return 0;
        }
        let Some(a) = self.combattants.get(attaquant) else {
            return 0;
        };
        let couvert = plus_protecteur(couvert, self.couvert_sur_la_carte(attaquant, cible));
        let arme = a.arme_en_main();
        let valeur = self.valeur_ou_zero(attaquant, &arme.competence)
            + self.difficulte_contre(cible).modificateur()
            + self.modificateur_d_attaque(attaquant, arme, cible, couvert, tireur);
        chance_de_reussite(valeur, true)
    }

    // --- La carte (REGLES.md 7.11) ---------------------------------------------------------------------

    fn sur_la_carte(&self, carte: &Carte<Pion>, qui: usize) -> bool {
        carte.positions.contains_key(&Pion::nouveau(qui, ""))
    }

    /// Sur la carte, ce qui empêche d'attaquer cette cible avec l'arme en main : le contact pour la mêlée, la portée
    /// et la ligne de tir pour une arme à distance. `None` : rien ne l'empêche (et toujours `None` sans carte).
    pub fn raison_de_ne_pas_attaquer(&self, attaquant: usize, cible: usize) -> Option<String> {
        let carte = self.carte.as_ref()?;
        for qui in [attaquant, cible] {
            if !self.sur_la_carte(carte, qui) {
                return Some(format!("{} n'est pas sur la carte.", self.nom(qui)));
            }
        }
        let a = self.combattants.get(attaquant)?;
        let arme = a.arme_en_main();
        let (pa, pc) = (Pion::nouveau(attaquant, ""), Pion::nouveau(cible, ""));
        let ecart = carte.ecart(&pa, &pc).ok()?;
        let nom_cible = self.nom(cible);
        if arme.corps_a_corps() {
            if ecart == 1 {
                return None;
            }
            return Some(format!(
                "{nom_cible} est à {ecart} cases : il faut être au contact."
            ));
        }
        let portee = grille::portee_en_cases(arme.portee);
        if ecart > portee {
            return Some(format!(
                "{nom_cible} est à {ecart} cases, hors de portée ({} : {portee} cases).",
                arme.nom
            ));
        }
        if carte.abri(&pa, &pc).ok() == Some(Abri::Coupe) {
            return Some(format!(
                "Un obstacle plein coupe la ligne de tir vers {nom_cible}."
            ));
        }
        None
    }

    /// Sur la carte, ce qui empêche un sort à une cible de l'atteindre : il porte comme une arme de portée moyenne,
    /// avec la même ligne de tir (REGLES.md 7.11). `None` : rien ne l'empêche (et toujours `None` sans carte).
    pub fn raison_de_ne_pas_lancer(&self, lanceur: usize, cible: usize) -> Option<String> {
        let carte = self.carte.as_ref()?;
        if lanceur == cible {
            return None;
        }
        for qui in [lanceur, cible] {
            if !self.sur_la_carte(carte, qui) {
                return Some(format!("{} n'est pas sur la carte.", self.nom(qui)));
            }
        }
        let (pl, pc) = (Pion::nouveau(lanceur, ""), Pion::nouveau(cible, ""));
        let ecart = carte.ecart(&pl, &pc).ok()?;
        let portee = grille::portee_en_cases(Portee::Moyenne);
        let nom_cible = self.nom(cible);
        if ecart > portee {
            return Some(format!(
                "{nom_cible} est à {ecart} cases, hors de portée d'un sort ({portee} cases)."
            ));
        }
        if carte.abri(&pl, &pc).ok() == Some(Abri::Coupe) {
            return Some(format!("Un obstacle plein coupe la ligne vers {nom_cible}."));
        }
        None
    }

    /// Le couvert de la cible contre un sort d'attaque : celui qu'elle a pris, ou celui de la carte.
    pub fn couvert_du_sort(&self, lanceur: usize, cible: usize) -> Couvert {
        let Some(carte) = &self.carte else {
            return self.combattants.get(cible).map_or(Couvert::Aucun, |c| c.couvert);
        };
        if lanceur == cible || !self.sur_la_carte(carte, lanceur) || !self.sur_la_carte(carte, cible) {
            return Couvert::Aucun;
        }
        carte
            .abri(&Pion::nouveau(lanceur, ""), &Pion::nouveau(cible, ""))
            .map_or(Couvert::Aucun, couvert_de_l_abri)
    }

    /// Le couvert que les obstacles de la carte donnent à la cible contre ce tir (aucun sans carte, ou au contact).
    pub fn couvert_sur_la_carte(&self, attaquant: usize, cible: usize) -> Couvert {
        let Some(carte) = &self.carte else {
            return Couvert::Aucun;
        };
        let melee = self
            .combattants
            .get(attaquant)
            .is_none_or(|a| a.arme_en_main().corps_a_corps());
        if melee || !self.sur_la_carte(carte, attaquant) || !self.sur_la_carte(carte, cible) {
            return Couvert::Aucun;
        }
        carte
            .abri(&Pion::nouveau(attaquant, ""), &Pion::nouveau(cible, ""))
            .map_or(Couvert::Aucun, couvert_de_l_abri)
    }

    /// Le bonus « repousser » sur la carte : la victime recule d'une case, à l'opposé de celui qui la frappe, si
    /// cette case est libre et praticable ; sinon elle ne bouge pas.
    pub fn repousser(&mut self, source: usize, victime: usize) -> String {
        let nom = self.nom(victime);
        let Some(carte) = &mut self.carte else {
            return format!("{nom} ne peut pas reculer : la case derrière lui est prise.");
        };
        let (ps, pv) = (Pion::nouveau(source, ""), Pion::nouveau(victime, &nom));
        let mut derriere = None;
        if carte.positions.contains_key(&ps) && carte.positions.contains_key(&pv) {
            derriere = carte.derriere(&ps, &pv).ok().flatten();
        }
        if let Some(case) = derriere
            && carte.praticable(case)
            && carte.occupants(case).is_empty()
        {
            carte.positions.insert(pv, case);
            return format!("{nom} recule d'une case.");
        }
        format!("{nom} ne peut pas reculer : la case derrière lui est prise.")
    }

    // --- Le moral des ennemis (REGLES.md 7.8) ---------------------------------------------------------

    /// Ce qui met le moral d'un ennemi à l'épreuve : la moitié de ses PV, une blessure grave, la moitié de son camp
    /// hors de combat.
    pub fn declencheurs_de_moral(&self, qui: usize) -> Vec<String> {
        let Some(c) = self.combattants.get(qui) else {
            return Vec::new();
        };
        let mut raisons = Vec::new();
        if c.fiche.pv() * 2 <= c.fiche.pv_max_base() {
            raisons.push("la moitié de ses PV".to_string());
        }
        if c.fiche.blessure_grave() {
            raisons.push("une blessure grave".to_string());
        }
        let camp: Vec<&Combattant> = self
            .ordre
            .iter()
            .filter_map(|&i| self.combattants.get(i))
            .filter(|x| x.camp == c.camp)
            .collect();
        let dehors = camp
            .iter()
            .filter(|x| !x.conscient() || x.hors_combat() || x.moral == Moral::EnFuite)
            .count();
        if dehors > 0 && dehors * 2 >= camp.len() {
            raisons.push("la moitié de son camp hors de combat".to_string());
        }
        raisons
    }

    /// Au début de son tour, un ennemi éprouvé fait un test Normal sur son pourcentage de combat : −20 par
    /// déclencheur en plus du premier, +20 pour une menace forte ou élite. Raté, il fuit (il part à la fin de son
    /// prochain tour), ou il se rend s'il a une blessure grave. Renvoie `None` s'il n'y a rien à tester : un
    /// personnage joueur (son moral, ce sont les crises de la section 10), ou un ennemi déjà en fuite.
    pub fn tester_moral(&mut self, qui: usize) -> Option<RapportMoral> {
        let c = self.combattants.get(qui)?;
        let fiche = c.fiche.pnj()?;
        if c.moral != Moral::Normal {
            return None;
        }
        let raisons = self.declencheurs_de_moral(qui);
        if raisons.is_empty() {
            return None;
        }
        let mut modificateur = MALUS_MORAL_SUPPLEMENTAIRE * (raisons.len() as i32 - 1);
        if fiche.combat > SEUIL_MENACE_FORTE {
            modificateur += BONUS_MORAL_MENACE;
        }
        let (valeur, blessure_grave) = (fiche.competence(CORPS_A_CORPS), fiche.blessure_grave);
        let test = tester(&mut self.des, valeur, Difficulte::Normale, false, modificateur);
        let mut moral = Moral::Normal;
        let c = self.combattants.get_mut(qui)?;
        if !test.reussi() {
            moral = if blessure_grave {
                Moral::Rendu
            } else {
                Moral::EnFuite
            };
            c.moral = moral;
            c.tours_avant_de_partir = TOURS_AVANT_DE_FUIR;
        }
        Some(RapportMoral {
            qui: c.nom.clone(),
            declencheurs: raisons,
            test: Some(test),
            moral,
        })
    }

    fn verifier_arme_utilisable(&self, attaquant: usize, arme: &Arme) -> Result<(), ActionImpossible> {
        let a = self.c(attaquant)?;
        if !arme.corps_a_corps()
            && arme.munitions.is_some()
            && a.munitions.get(&arme.nom).copied().unwrap_or(0) == 0
        {
            return Err(impossible(format!(
                "L'arme de {} est vide : il faut recharger.",
                a.nom
            )));
        }
        if a.arme_enrayee.as_ref() == Some(arme) {
            return Err(impossible(format!(
                "{} est enrayée : il faut la débloquer.",
                arme.nom
            )));
        }
        if a.iem() && a.armes_implantees.contains(&arme.nom) {
            return Err(impossible(format!(
                "{} est coupée par l'IEM jusqu'à la fin du round.",
                arme.nom
            )));
        }
        Ok(())
    }

    // --- Les véhicules en combat (REGLES.md 12.4) --------------------------------------------------------

    /// Viser la carrosserie (les dégâts moins le blindage vont à la structure) ou les pneus et le moteur (difficile,
    /// sans dégâts, mais un cran de vitesse en moins, pas sur un véhicule blindé). Les leurres font rater d'office la
    /// première roquette de la scène.
    pub fn tirer_sur_vehicule(
        &mut self,
        attaquant: usize,
        engin: &mut Engin,
        partie: &str,
        tireur: &str,
        difficulte: Difficulte,
    ) -> Result<RapportTirVehicule, ActionImpossible> {
        if !PARTIES_VEHICULE.contains(&partie) {
            return Err(impossible(format!(
                "Partie inconnue « {partie} » : {}.",
                PARTIES_VEHICULE.join(", ")
            )));
        }
        let arme = self.c(attaquant)?.arme_en_main().clone();
        if partie == "pneus" && engin.modele.blinde() {
            return Err(impossible(format!(
                "{} est blindé : ses pneus et son moteur ne craignent rien.",
                engin.nom()
            )));
        }
        if engin.etat() == EPAVE {
            return Err(impossible(format!("{} est déjà une épave.", engin.nom())));
        }
        self.verifier_arme_utilisable(attaquant, &arme)?;
        verifier_tireur(&arme, tireur)?;
        self.agir(attaquant, TypeAction::Simple)?;
        let a = self.c_mut(attaquant)?;
        let mut rapport = RapportTirVehicule {
            attaquant: a.nom.clone(),
            vehicule: engin.nom().to_string(),
            partie: partie.to_string(),
            attaque: None,
            touche: false,
            degats_bruts: 0,
            blindage: 0,
            structure_perdue: 0,
            etat: String::new(),
            effets: Vec::new(),
        };
        let mut modificateur = arme.bonus_sans(a.iem()).jet + malus_tireur(tireur).unwrap_or(0);
        if a.vise && !arme.corps_a_corps() {
            modificateur += BONUS_VISER;
        }
        a.vise = false;
        if !arme.corps_a_corps() && arme.munitions.is_some() {
            *a.munitions.entry(arme.nom.clone()).or_insert(0) -= 1;
        } else if arme.usage_unique || arme.a(Propriete::Lancer) {
            a.arme = None;
            rapport
                .effets
                .push(format!("{} est partie : plus en main.", arme.nom));
        }
        let de_zone = arme.zone.as_deref().is_some_and(|z| !z.is_empty());
        if de_zone
            && arme.munitions.is_some()
            && engin.modele.a(LEURRES)
            && !engin.systemes_utilises.contains(LEURRES)
        {
            engin.systemes_utilises.insert(LEURRES.to_string());
            rapport
                .effets
                .push("Les leurres détournent le projectile : il rate d'office.".to_string());
            rapport.etat = engin.etat().to_string();
            return Ok(rapport);
        }
        let difficulte =
            if partie == "pneus" && difficulte.modificateur() > Difficulte::Difficile.modificateur() {
                Difficulte::Difficile // au moins difficile
            } else {
                difficulte
            };
        let valeur = self.valeur(attaquant, &arme.competence)?;
        let attaque = tester(&mut self.des, valeur, difficulte, true, modificateur);
        rapport.attaque = Some(attaque);
        self.c(attaquant)?.cocher(&arme.competence, &attaque);
        rapport.touche = attaque.reussi();
        if rapport.touche && partie == "pneus" {
            engin.vitesse_perdue += 1;
            rapport.effets.push(format!(
                "{} perd un cran de vitesse ({}).",
                engin.nom(),
                engin.vitesse()
            ));
        } else if rapport.touche && !arme.degats_texte().is_empty() {
            let formule = formule_degats(&arme, self.c(attaquant)?.force())?;
            let critique = attaque.degre == Degre::Critique;
            rapport.degats_bruts = en_i32(if critique {
                formule.maximum()
            } else {
                self.des.jet(&formule)
            });
            let blindage = engin.modele.blindage_total();
            rapport.blindage = if arme.a(Propriete::Perforante) || critique {
                blindage.div_euclid(2)
            } else {
                blindage
            };
            rapport.structure_perdue = engin.encaisser(rapport.degats_bruts - rapport.blindage, false);
            if arme.effets.contains(IEM) {
                rapport.effets.extend(iem_sur_engin(engin));
            }
        }
        rapport.etat = engin.etat().to_string();
        if engin.etat() == EPAVE {
            rapport.effets.push(format!(
                "{} est une épave : les occupants doivent sortir.",
                engin.nom()
            ));
        }
        Ok(rapport)
    }

    /// Au contact : Pilotage contre Pilotage (ou contre l'Esquive d'un piéton). Les dégâts suivent le gabarit de
    /// l'attaquant, +1d6 s'il est rapide ; il en prend la moitié sur sa propre structure.
    pub fn eperonner(
        &mut self,
        attaquant: usize,
        engin: &mut Engin,
        cible: usize,
        engin_cible: Option<&mut Engin>,
    ) -> Result<RapportEperonnage, ActionImpossible> {
        if engin.etat() == EPAVE || engin.etat() == MOURANTE {
            return Err(impossible(format!("{} ne peut plus avancer.", engin.nom())));
        }
        self.agir(attaquant, TypeAction::Simple)?;
        let valeur = self.valeur_ou_zero(attaquant, "Pilotage") + engin.maniabilite();
        let attaque = tester(&mut self.des, valeur, Difficulte::Normale, true, 0);
        self.c(attaquant)?.cocher("Pilotage", &attaque);
        let defense = match &engin_cible {
            Some(e) => {
                let valeur = self.valeur_ou_zero(cible, "Pilotage") + e.maniabilite();
                let defense = tester(&mut self.des, valeur, Difficulte::Normale, true, 0);
                self.c(cible)?.cocher("Pilotage", &defense);
                defense
            }
            None => {
                let valeur = self.valeur_ou_zero(cible, "Esquive");
                let defense = tester(&mut self.des, valeur, Difficulte::Normale, true, 0);
                self.c(cible)?.cocher("Esquive", &defense);
                defense
            }
        };
        let nom_cible = match &engin_cible {
            Some(e) => e.nom().to_string(),
            None => self.nom(cible),
        };
        let mut rapport = RapportEperonnage {
            attaquant: self.nom(attaquant),
            cible: nom_cible,
            attaque,
            defense,
            touche: false,
            degats: 0,
            structure_cible: None,
            blessure: None,
            recul: 0,
            effets: Vec::new(),
        };
        let degre_a = if attaque.reussi() {
            attaque.degre
        } else {
            Degre::Echec
        };
        let degre_d = if defense.reussi() {
            defense.degre
        } else {
            Degre::Echec
        };
        if !attaque.reussi() || degre_a <= degre_d {
            rapport.effets.push("La cible esquive le choc.".to_string());
            return Ok(rapport);
        }
        rapport.touche = true;
        let gabarit = engin.modele.gabarit.as_str();
        let Some((_, formule)) = EPERONNAGE.iter().find(|(g, _)| *g == gabarit) else {
            return Err(impossible(format!("Gabarit inconnu « {gabarit} ».")));
        };
        let mut degats = en_i32(self.des.jet_texte(formule)?);
        if engin.cran() >= 2 {
            degats += self.des.lancer(6) as i32;
        }
        rapport.degats = degats;
        match engin_cible {
            Some(e) => {
                e.encaisser(degats, true);
                rapport.structure_cible = Some(e.structure);
                if e.etat() == EPAVE {
                    rapport.effets.push(format!("{} est une épave.", e.nom()));
                }
            }
            None => {
                let protection = self.c(cible)?.protection();
                rapport.blessure = Some(self.appliquer_degats(cible, 0.max(degats - protection))?);
            }
        }
        rapport.recul = engin.encaisser(degats.div_euclid(2), true);
        Ok(rapport)
    }

    // --- Les armes de zone (REGLES.md 7.9) ----------------------------------------------------------------

    /// Athlétisme pour une grenade lancée, Explosifs (ou Artisanat) pour une charge posée, la compétence de l'arme
    /// pour un lanceur. Un PNJ a un seul pourcentage de combat (7.8).
    pub fn competence_de_zone(combattant: &Combattant, arme: &Arme) -> String {
        let competence = if arme.a(Propriete::Lancer) {
            "Athlétisme"
        } else if arme.posee {
            "Explosifs"
        } else {
            arme.competence.as_str()
        };
        if combattant.fiche.pnj().is_some() {
            return if combattant.fiche.connait(competence) {
                competence.to_string()
            } else {
                ARMES_A_DISTANCE.to_string()
            };
        }
        if competence == "Explosifs" && !combattant.fiche.connait(competence) {
            return "Artisanat".to_string();
        }
        competence.to_string()
    }

    /// Une grenade, une roquette, une charge : toute la zone est touchée, alliés compris. Chaque cible esquive (sa
    /// défense du round), sauf celles de `sans_esquive`.
    pub fn attaquer_zone(
        &mut self,
        attaquant: usize,
        cibles: &[usize],
        options: OptionsZone<'_>,
    ) -> Result<RapportZone, ActionImpossible> {
        let OptionsZone {
            couverts_lourds,
            sans_esquive,
            voisins,
            difficulte,
            mut vehicules,
            tireur,
        } = options;
        let a = self.c(attaquant)?;
        let Some((arme, zone)) = a.arme.as_ref().and_then(|arme| {
            arme.zone
                .clone()
                .filter(|z| !z.is_empty())
                .map(|z| (arme.clone(), z))
        }) else {
            return Err(impossible(format!("{} n'a pas d'arme de zone en main.", a.nom)));
        };
        let taille = taille_zone(&zone).ok_or_else(|| impossible(format!("Zone inconnue « {zone} ».")))?;
        if cibles.len() > taille {
            return Err(impossible(format!(
                "Une zone {zone} touche {taille} cibles au plus."
            )));
        }
        if cibles.iter().collect::<BTreeSet<_>>().len() != cibles.len() {
            return Err(impossible("Une même cible apparaît deux fois."));
        }
        for &cible in cibles {
            self.c(cible)?;
        }
        self.verifier_arme_utilisable(attaquant, &arme)?;
        verifier_tireur(&arme, tireur)?;
        self.agir(attaquant, TypeAction::Simple)?;

        let mut effets = Vec::new();
        let a = self.c_mut(attaquant)?;
        let mut modificateur = arme.bonus_sans(a.iem()).jet + malus_tireur(tireur).unwrap_or(0);
        if a.vise && !arme.posee {
            modificateur += BONUS_VISER;
        }
        a.vise = false;
        if arme.munitions.is_some() {
            *a.munitions.entry(arme.nom.clone()).or_insert(0) -= 1;
        } else if arme.usage_unique {
            a.arme = None;
            effets.push(format!("{} est utilisée : elle ne sert qu'une fois.", arme.nom));
        }

        let competence = Self::competence_de_zone(self.c(attaquant)?, &arme);
        let valeur = self.valeur(attaquant, &competence)?;
        let attaque = tester(&mut self.des, valeur, difficulte, true, modificateur);
        self.c(attaquant)?.cocher(&competence, &attaque);
        let mut touches: Vec<usize> = cibles.to_vec();
        let issue = if attaque.degre == Degre::Maladresse {
            touches = std::iter::once(attaquant)
                .chain(
                    voisins
                        .iter()
                        .copied()
                        .filter(|&v| v != attaquant)
                        .take(taille.saturating_sub(1)),
                )
                .collect();
            effets.push(format!(
                "Maladresse : {} tombe aux pieds de {}.",
                arme.nom,
                self.nom(attaquant)
            ));
            IssueZone::Maladresse
        } else if attaque.reussi() {
            IssueZone::Reussite
        } else {
            effets.push("Le projectile dévie : la moitié des dégâts, et +20 pour esquiver.".to_string());
            IssueZone::Deviation
        };

        let mut rapport = RapportZone {
            attaquant: self.nom(attaquant),
            arme: arme.nom.clone(),
            competence,
            attaque,
            issue,
            jet_degats: 0,
            cibles: Vec::new(),
            vehicules: Vec::new(),
            effets,
        };
        let avec_degats = !arme.degats_texte().is_empty();
        if avec_degats {
            rapport.jet_degats = en_i32(self.des.jet(&formule_degats(&arme, None)?));
        }
        for cible in touches {
            if self.c(cible)?.fiche.etat() == Etat::Mort {
                continue;
            }
            let r = self.subir_zone(
                &arme,
                rapport.jet_degats,
                issue,
                cible,
                couverts_lourds.contains(&cible),
                !sans_esquive.contains(&cible),
            )?;
            rapport.cibles.push(r);
        }
        if issue != IssueZone::Maladresse {
            for engin in vehicules.iter_mut() {
                let mut perdue = 0;
                if avec_degats {
                    let degats = if issue == IssueZone::Deviation {
                        rapport.jet_degats.div_euclid(2)
                    } else {
                        rapport.jet_degats
                    };
                    let blindage = engin.modele.blindage_total();
                    let blindage = if arme.a(Propriete::Perforante) {
                        blindage.div_euclid(2)
                    } else {
                        blindage
                    };
                    perdue = engin.encaisser(degats - blindage, false);
                }
                let textes = if arme.effets.contains(IEM) {
                    iem_sur_engin(engin)
                } else {
                    Vec::new()
                };
                rapport
                    .vehicules
                    .push((engin.nom().to_string(), perdue, engin.etat().to_string(), textes));
            }
        }
        if arme.effets.contains(FUMEE) {
            self.fumee = ROUNDS_FUMEE;
            rapport.effets.push(format!(
                "Fumée pendant {ROUNDS_FUMEE} rounds : tirer à travers, c'est un couvert lourd (−40)."
            ));
        }
        Ok(rapport)
    }

    fn subir_zone(
        &mut self,
        arme: &Arme,
        jet: i32,
        issue: IssueZone,
        cible: usize,
        couvert_lourd: bool,
        esquive: bool,
    ) -> Result<RapportCibleZone, ActionImpossible> {
        let mut r = RapportCibleZone {
            qui: self.nom(cible),
            esquive: None,
            couvert_lourd,
            degats_bruts: 0,
            protection: 0,
            blessure: None,
            test_constitution: None,
            effets: Vec::new(),
        };
        let mut touchee = true;
        if !arme.degats_texte().is_empty() {
            let mut degats = if issue == IssueZone::Deviation {
                jet.div_euclid(2)
            } else {
                jet
            };
            let c = self.c(cible)?;
            if esquive && c.conscient() && !(c.surpris && self.round == 1) {
                let malus = MALUS_DEFENSE_SUPPLEMENTAIRE * c.defenses_ce_round;
                let bonus = if issue == IssueZone::Deviation {
                    BONUS_ESQUIVE_DEVIATION
                } else {
                    0
                };
                self.c_mut(cible)?.defenses_ce_round += 1;
                let valeur = self.valeur(cible, "Esquive")?;
                let test = tester(&mut self.des, valeur, Difficulte::Normale, true, malus + bonus);
                self.c(cible)?.cocher("Esquive", &test);
                r.esquive = Some(test);
                if matches!(test.degre, Degre::Majeure | Degre::Critique) {
                    degats = 0;
                } else if test.reussi() {
                    degats = degats.div_euclid(2);
                }
            }
            if couvert_lourd {
                degats = degats.div_euclid(2);
            }
            let protection = self.c(cible)?.protection();
            r.protection = if arme.a(Propriete::Perforante) {
                protection.div_euclid(2)
            } else {
                protection
            };
            r.degats_bruts = degats;
            touchee = degats > 0;
            if touchee {
                r.blessure = Some(self.appliquer_degats(cible, 0.max(degats - r.protection))?);
            }
        }
        for effet in &arme.effets {
            let c = self.c_mut(cible)?;
            if effet == BRULURE && touchee && c.fiche.etat() != Etat::Mort {
                c.effets.push(EffetEnCours {
                    persistant: true,
                    ..EffetEnCours::nouveau(&arme.nom, "attaque", 0, None)
                });
                r.effets.push(
                    "brûlure : jet de Constitution au début de chacun de ses tours, 1d3 s'il est raté"
                        .to_string(),
                );
            } else if effet == AVEUGLANT && c.conscient() {
                let constitution = c.fiche.carac(Caracteristique::Constitution);
                let test = tester(&mut self.des, constitution, Difficulte::Normale, false, 0);
                r.test_constitution = Some(test);
                if test.reussi() {
                    r.effets.push("résiste à l'éclat".to_string());
                } else {
                    self.c_mut(cible)?.effets.push(EffetEnCours::nouveau(
                        &arme.nom,
                        "entrave",
                        MALUS_AVEUGLE,
                        Some(1),
                    ));
                    r.effets
                        .push(format!("aveuglé : {MALUS_AVEUGLE} à tout pendant 1 round"));
                }
            } else if effet == IEM {
                r.effets.extend(subir_iem(c, &arme.nom));
            }
        }
        Ok(r)
    }

    fn infliger(
        &mut self,
        source: usize,
        arme: &Arme,
        degre: Degre,
        victime: usize,
        bonus_majeure: &mut Majeure<'_>,
        rapport: &mut RapportAttaque,
    ) -> Result<(), ActionImpossible> {
        let formule = formule_degats(arme, self.c(source)?.force())?;
        let mut protection = self.c(victime)?.protection();
        if arme.a(Propriete::Perforante) || degre == Degre::Critique {
            protection = protection.div_euclid(2); // perforante ou critique : l'armure ne compte qu'à moitié
        }
        let brut = if degre == Degre::Critique {
            rapport
                .effets
                .push("Critique : dégâts maximum, armure à moitié.".to_string());
            en_i32(formule.maximum())
        } else {
            let mut jet = en_i32(self.des.jet(&formule));
            if degre == Degre::Majeure {
                let bonus = match bonus_majeure {
                    Majeure::Bonus(b) => *b,
                    Majeure::Choix(choisir) => {
                        // le choix se fait maintenant, quand la majeure est tombée
                        let (s, v) = (self.c(source)?, self.c(victime)?);
                        let options = Self::options_majeure(s, v);
                        match options.as_slice() {
                            [seule] => *seule,
                            _ => choisir(s, v, &options),
                        }
                    }
                };
                match bonus {
                    BonusMajeure::DeSupplementaire => {
                        let faces = formule
                            .termes
                            .iter()
                            .find(|t| t.faces != 0)
                            .map_or(0, |t| t.faces);
                        if faces != 0 {
                            jet += self.des.lancer(faces) as i32;
                        }
                    }
                    BonusMajeure::Desarmer => {
                        let v = self.c_mut(victime)?;
                        if let Some(arme_v) = v.arme.take() {
                            rapport
                                .effets
                                .push(format!("{} est désarmé ({}).", v.nom, arme_v.nom));
                        }
                    }
                    BonusMajeure::Repousser => {
                        if self.carte.is_some() {
                            let texte = self.repousser(source, victime);
                            rapport.effets.push(texte);
                        }
                    }
                }
                rapport
                    .effets
                    .push(format!("Réussite majeure : {}.", bonus.valeur()));
            }
            jet
        };
        rapport.touche = Some(self.nom(victime));
        rapport.degats_bruts = brut;
        rapport.protection = protection;
        rapport.blessure = Some(self.appliquer_degats(victime, 0.max(brut - protection))?);
        Ok(())
    }

    /// Un sort d'attaque se joue comme un tir : pas de défense, les degrés du combat (REGLES.md 10.3). Le jet de
    /// Magie est déjà fait ; ici, seulement les dégâts.
    pub fn toucher_par_sort(
        &mut self,
        lanceur: usize,
        cible: usize,
        sort: &str,
        formule: &str,
        test: Resultat,
    ) -> Result<RapportAttaque, ActionImpossible> {
        let issue = if test.reussi() {
            Issue::Attaquant
        } else {
            Issue::Personne
        };
        let mut rapport =
            RapportAttaque::nouveau(&self.c(lanceur)?.nom, &self.c(cible)?.nom, test, None, issue);
        if test.reussi() {
            let arme = Arme::nouvelle(sort, ARMES_A_DISTANCE, formule, Portee::Moyenne);
            self.infliger(
                lanceur,
                &arme,
                test.degre,
                cible,
                &mut Majeure::default(),
                &mut rapport,
            )?;
        }
        Ok(rapport)
    }

    /// Retire des PV et applique blessure grave, mort instantanée et agonie (REGLES.md 7.6).
    pub fn appliquer_degats(
        &mut self,
        victime: usize,
        degats: i32,
    ) -> Result<RapportBlessure, ActionImpossible> {
        let curseur = self.curseur;
        let combattant = self
            .combattants
            .get_mut(victime)
            .ok_or_else(|| impossible(format!("Pas de combattant n° {victime} dans ce combat.")))?;
        Ok(blesser(&mut self.des, curseur, combattant, degats))
    }

    // --- Après les coups -----------------------------------------------------------------------------------

    /// Un jet de Médecine (action simple) pour stabiliser un mourant.
    pub fn stabiliser(&mut self, soigneur: usize, mourant: usize) -> Result<Resultat, ActionImpossible> {
        let m = self.c(mourant)?;
        if m.fiche.etat() != Etat::Mourant {
            return Err(impossible(format!("{} n'est pas mourant.", m.nom)));
        }
        self.agir(soigneur, TypeAction::Simple)?;
        let valeur = self.valeur(soigneur, "Médecine")?;
        let resultat = tester(&mut self.des, valeur, Difficulte::Normale, false, 0);
        self.c(soigneur)?.cocher("Médecine", &resultat);
        if resultat.reussi() {
            self.c_mut(mourant)?.fiche.set_etat(Etat::Stable);
        }
        Ok(resultat)
    }

    /// Les mourants font leur test de Constitution, puis on passe au round suivant. Sursis : celui qui vient de
    /// tomber ne fait son premier test qu'à la fin du round suivant.
    pub fn fin_de_round(&mut self) -> Vec<(String, Resultat)> {
        let mut tests = Vec::new();
        let premier_round = self.round == 1;
        for i in self.ordre.clone() {
            let Some(c) = self.combattants.get_mut(i) else {
                continue;
            };
            if c.sursis {
                c.sursis = false;
            } else if c.fiche.etat() == Etat::Mourant {
                let constitution = c.fiche.carac(Caracteristique::Constitution);
                let test = tester(&mut self.des, constitution, Difficulte::Normale, false, 0);
                tests.push((c.nom.clone(), test));
                if !test.reussi() {
                    c.fiche.set_etat(Etat::Mort);
                }
            }
            c.budget = BudgetRound::nouveau();
            c.defenses_ce_round = 0;
            c.vise = false; // la visée ne vaut que pour le round où elle est prise
            c.a_vise = false;
            for effet in &mut c.effets {
                if !effet.persistant
                    && let Some(rounds) = &mut effet.rounds
                {
                    *rounds -= 1;
                }
            }
            c.effets
                .retain(|e| e.persistant || e.rounds.is_none_or(|r| r > 0));
            if premier_round {
                c.surpris = false;
            }
        }
        self.fumee = 0.max(self.fumee - 1);
        self.round += 1;
        self.actif = self.prochain(0);
        tests
    }

    /// Les combattants de ce camp encore en jeu, dans l'ordre d'initiative.
    pub fn actifs(&self, camp: &str) -> Vec<usize> {
        self.ordre
            .iter()
            .copied()
            .filter(|&i| {
                self.combattants
                    .get(i)
                    .is_some_and(|c| c.camp == camp && c.conscient() && !c.hors_combat())
            })
            .collect()
    }
}

fn verifier_tireur(arme: &Arme, tireur: &str) -> Result<(), ActionImpossible> {
    if malus_tireur(tireur).is_none() {
        let noms: Vec<&str> = TIREURS.iter().map(|(t, _)| *t).collect();
        return Err(impossible(format!(
            "Tireur inconnu « {tireur} » : {}.",
            noms.join(", ")
        )));
    }
    if tireur == "conducteur" && arme.a(Propriete::DeuxMains) {
        return Err(impossible(format!(
            "Au volant, on ne tire qu'à une main : pas avec {}.",
            arme.nom
        )));
    }
    if arme.montee && tireur != "tourelle" {
        return Err(impossible(format!(
            "{} se tire seulement d'une tourelle (ou d'un trépied).",
            arme.nom
        )));
    }
    Ok(())
}

// --- Hors de l'objet combat ------------------------------------------------------------------------------------

/// Un drone devient un combattant : sa structure fait ses PV, son blindage son armure. Autonome, il agit à son tour
/// avec un score de 40 ; télépiloté, avec l'action de son opérateur (son indice dans le combat).
pub fn combattant_drone(
    engin: Engin,
    camp: &str,
    arme: Option<Arme>,
    operateur: Option<usize>,
    blindage_iem: bool,
) -> Combattant {
    let fiche = FichePnj {
        dexterite: 50,
        perception: SCORE_DRONE_AUTONOME,
        pv: engin.structure,
        ..FichePnj::nouvelle(engin.nom(), SCORE_DRONE_AUTONOME, engin.modele.structure_max())
    };
    let blindage = engin.modele.blindage_total();
    let armure = (blindage != 0).then(|| Armure::nouvelle("Blindage", blindage));
    let mut drone = Combattant::nouveau(fiche, camp, arme, armure);
    drone.drone = Some(engin);
    drone.operateur = operateur;
    drone.blindage_iem = blindage_iem;
    drone
}

/// Retire des PV et applique blessure grave, mort instantanée et agonie (REGLES.md 7.6), en combat comme dehors (un
/// accident de la route).
pub fn blesser(des: &mut Des, curseur: Curseur, victime: &mut Combattant, degats: i32) -> RapportBlessure {
    let pv = victime.fiche.pv();
    let mut rapport = RapportBlessure {
        victime: victime.nom.clone(),
        degats,
        pv_avant: pv,
        pv_apres: pv,
        blessure_grave: false,
        test_constitution: None,
        etat: Etat::Actif,
        mort_instantanee: false,
    };
    if degats <= 0 {
        rapport.etat = victime.fiche.etat();
        return rapport;
    }
    if let Some(drone) = &mut victime.drone {
        // un drone n'a ni blessure grave ni agonie : à 0, c'est une épave
        let pv = 0.max(pv - degats);
        victime.fiche.set_pv(pv);
        drone.structure = pv;
        if pv == 0 {
            victime.fiche.set_etat(Etat::Mort);
        }
        rapport.pv_apres = pv;
        rapport.etat = victime.fiche.etat();
        return rapport;
    }

    let fiche = &mut victime.fiche;
    let base = fiche.pv_max_base();
    if curseur.mort_instantanee() && degats >= base {
        fiche.set_pv(0);
        fiche.set_etat(Etat::Mort);
        rapport.pv_apres = 0;
        rapport.etat = Etat::Mort;
        rapport.mort_instantanee = true;
        return rapport;
    }

    fiche.set_pv(0.max(pv - degats));
    if degats * 2 >= base {
        rapport.blessure_grave = true;
        fiche.set_blessure_grave(true);
        let pv = fiche.pv().min(fiche.pv_max());
        fiche.set_pv(pv);
    }
    if fiche.pv() == 0 {
        if !matches!(fiche.etat(), Etat::Mort | Etat::Mourant) {
            fiche.set_etat(Etat::Mourant);
            victime.sursis = true;
        }
    } else if rapport.blessure_grave && fiche.etat() == Etat::Actif {
        let test = tester(
            des,
            fiche.carac(Caracteristique::Constitution),
            Difficulte::Normale,
            false,
            0,
        );
        rapport.test_constitution = Some(test);
        if !test.reussi() {
            fiche.set_etat(Etat::Inconscient);
        }
    }
    rapport.pv_apres = victime.fiche.pv();
    rapport.etat = victime.fiche.etat();
    rapport
}

/// Une IEM coupe l'électronique d'un combattant pendant 1 round (REGLES.md 7.10) : ses implants (bonus, armure,
/// armes implantées) et les bonus électroniques de ses armes. Un implant ne grille jamais ; des yeux cybernétiques
/// coupés l'aveuglent. Le blindage IEM le protège de tout.
pub fn subir_iem(combattant: &mut Combattant, source: &str) -> Vec<String> {
    if let Some(drone) = &mut combattant.drone {
        if combattant.blindage_iem {
            combattant
                .effets
                .push(EffetEnCours::nouveau(source, NATURE_IEM, 0, Some(1)));
            return vec!["drone blindé : coupé 1 round".to_string()];
        }
        drone.structure = 0;
        combattant.fiche.set_pv(0);
        combattant.fiche.set_etat(Etat::Mort);
        return vec!["drone grillé : une épave, à réparer en atelier".to_string()];
    }
    if combattant.blindage_iem {
        return vec!["blindage IEM : aucun effet".to_string()];
    }
    combattant
        .effets
        .push(EffetEnCours::nouveau(source, NATURE_IEM, 0, Some(1)));
    let mut textes = vec![
        "électronique coupée 1 round : implants sans effet, viseurs et armes intelligentes sans bonus"
            .to_string(),
    ];
    if combattant.fiche.a_implant(YEUX_CYBERNETIQUES) {
        combattant
            .effets
            .push(EffetEnCours::nouveau(source, "entrave", MALUS_AVEUGLE, Some(1)));
        textes.push(format!(
            "yeux cybernétiques coupés : aveuglé, {MALUS_AVEUGLE} à tout pendant 1 round"
        ));
    }
    textes
}

/// Une IEM sur un véhicule (REGLES.md 7.10) : un cran de vitesse et le pilote automatique coupés 1 round. Un
/// véhicule aérien demande en plus un test de Pilotage difficile à son pilote (le MJ le fait passer avec piloter).
/// Le blindage IEM le protège ; un véhicule mécanique ne craint rien.
pub fn iem_sur_engin(engin: &mut Engin) -> Vec<String> {
    if !engin.modele.electronique {
        return vec![format!("{} : mécanique, rien ne se passe", engin.nom())];
    }
    if engin.modele.a(BLINDAGE_IEM) {
        return vec![format!("{} : blindage IEM, aucun effet", engin.nom())];
    }
    engin.coupe = 1;
    let mut textes = vec![format!(
        "{} : électronique coupée 1 round, un cran de vitesse en moins, pilote automatique coupé",
        engin.nom()
    )];
    if engin.modele.type_ == "aérien" {
        textes.push(format!(
            "{} : véhicule aérien, test de Pilotage difficile pour le pilote, sinon l'accident",
            engin.nom()
        ));
    }
    textes
}

/// Dépense un point de destin pour transformer une mort en « laissé pour mort » (REGLES.md 7.7).
pub fn laisser_pour_mort(combattant: &mut Combattant) -> Result<(), ActionImpossible> {
    let fiche = &mut combattant.fiche;
    if fiche.etat() != Etat::Mort {
        return Err(impossible(format!("{} n'est pas mort.", combattant.nom)));
    }
    if fiche.points_destin() <= 0 {
        return Err(impossible(format!(
            "{} n'a plus de point de destin.",
            combattant.nom
        )));
    }
    fiche.set_points_destin(fiche.points_destin() - 1);
    fiche.set_pv(0);
    fiche.set_etat(Etat::Stable);
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::equipement::{Modification, Munitions, Qualite, verifier_arme};
    use crate::grille::{Terrain, case, colonne_ligne, distance};
    use crate::inventaire::{Armurerie, Contenu, Famille, GARNISSEUR, equipement_de_depart};
    use crate::personnage::{Dict, creer_personnage};
    use crate::progression::tests::netrunner;
    use crate::ressources;
    use crate::vehicules::Vehicule;
    use crate::vehicules::tests::{moto, voiture};

    // --- Les armes et les combattants des tests Python ------------------------------------------------------

    fn couteau() -> Arme {
        Arme::nouvelle("Couteau", CORPS_A_CORPS, "1d4", Portee::Contact)
    }

    fn pistolet() -> Arme {
        Arme {
            munitions: Some(Munitions::nouvelles(8, Recharge::Mineure)),
            ..Arme::nouvelle("Pistolet", ARMES_A_DISTANCE, "1d10", Portee::Courte)
        }
    }

    fn fusil() -> Arme {
        Arme {
            munitions: Some(Munitions::nouvelles(30, Recharge::Mineure)),
            ..Arme::nouvelle("Fusil", ARMES_A_DISTANCE, "2d6+2", Portee::Longue)
        }
    }

    fn gilet() -> Armure {
        Armure::nouvelle("Gilet pare-balles", 3)
    }

    fn armure_avec_malus(nom: &str, protection: i32, competence: &str, malus: i32) -> Armure {
        Armure {
            malus: [(competence.to_string(), malus)].into_iter().collect(),
            ..Armure::nouvelle(nom, protection)
        }
    }

    /// Le Netrunner : Dextérité 60, Esquive 50, Corps à corps 25, Armes à distance 50, Force 35, 8 PV.
    fn kaito_avec(arme: Option<Arme>, armure: Option<Armure>) -> Combattant {
        Combattant::nouveau(creer_personnage(&netrunner()).unwrap(), "joueur", arme, armure)
    }

    fn kaito() -> Combattant {
        kaito_avec(Some(pistolet()), None)
    }

    /// Un ennemi type : 45 % en combat, 10 PV, Dextérité 55.
    fn fiche_ganger(nom: &str) -> FichePnj {
        FichePnj {
            dexterite: 55,
            ..FichePnj::nouvelle(nom, 45, 10)
        }
    }

    fn ganger_avec(nom: &str, arme: Option<Arme>, armure: Option<Armure>) -> Combattant {
        Combattant::nouveau(fiche_ganger(nom), "ennemis", arme, armure)
    }

    fn ganger() -> Combattant {
        ganger_avec("Ganger", Some(couteau()), None)
    }

    fn ganger_fiche(fiche: FichePnj) -> Combattant {
        Combattant::nouveau(fiche, "ennemis", Some(couteau()), None)
    }

    fn combat(des: &[u32], combattants: Vec<Combattant>) -> Combat {
        Combat::nouveau(Des::truques(des), combattants, OptionsCombat::default())
    }

    fn combat_avec(des: &[u32], combattants: Vec<Combattant>, options: OptionsCombat) -> Combat {
        Combat::nouveau(Des::truques(des), combattants, options)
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

    fn noms(c: &Combat) -> Vec<&str> {
        c.ordre.iter().map(|&i| c.combattants[i].nom()).collect()
    }

    fn erreur<T: fmt::Debug>(r: Result<T, ActionImpossible>) -> String {
        r.unwrap_err().0
    }

    // --- Initiative et budget ------------------------------------------------------------------------------

    #[test]
    fn initiative_par_dexterite_puis_perception() {
        let lent = ganger_fiche(FichePnj {
            dexterite: 30,
            ..fiche_ganger("Lent")
        });
        let vigilant = ganger_fiche(FichePnj {
            perception: 60,
            ..fiche_ganger("Vigilant")
        });
        let c = combat(&[], vec![lent, ganger(), kaito(), vigilant]);
        assert_eq!(noms(&c), ["Kaito", "Vigilant", "Ganger", "Lent"]);
    }

    #[test]
    fn tour_par_tour() {
        let lent = ganger_fiche(FichePnj {
            dexterite: 30,
            ..fiche_ganger("Lent")
        });
        let options = OptionsCombat {
            surpris: vec![1],
            tour_par_tour: true,
            ..OptionsCombat::default()
        };
        let mut c = combat_avec(&[], vec![lent, ganger(), kaito()], options);
        assert_eq!(c.au_tour_de(), Some(2)); // le ganger, surpris, est sauté au round 1
        assert!(erreur(c.deplacer(0, None)).contains("c'est au tour de Kaito"));
        c.deplacer(2, None).unwrap();
        assert!(c.fin_de_tour().is_empty());
        assert_eq!(c.au_tour_de(), Some(0));
        c.fin_de_tour(); // fin du round 1 : retour au premier, le ganger n'est plus surpris
        assert_eq!((c.round, c.au_tour_de()), (2, Some(2)));
        c.fin_de_tour();
        assert_eq!(c.au_tour_de(), Some(1));
    }

    #[test]
    fn un_renfort_rejoint_le_combat() {
        let options = OptionsCombat {
            tour_par_tour: true,
            ..OptionsCombat::default()
        };
        let mut c = combat_avec(&[], vec![kaito(), ganger()], options);
        c.fin_de_tour();
        assert_eq!(c.au_tour_de(), Some(1));
        let rapide = ganger_fiche(FichePnj {
            dexterite: 70,
            ..fiche_ganger("Rapide")
        });
        let lent = ganger_fiche(FichePnj {
            dexterite: 30,
            ..fiche_ganger("Lent")
        });
        assert_eq!(c.rejoindre(rapide).unwrap(), 2);
        assert_eq!(c.rejoindre(lent).unwrap(), 3);
        assert_eq!(noms(&c), ["Rapide", "Kaito", "Ganger", "Lent"]);
        assert_eq!(c.au_tour_de(), Some(1)); // le tour en cours ne change pas
        c.fin_de_tour();
        assert_eq!(c.au_tour_de(), Some(3)); // placé après celui qui jouait : il agit dès ce round
        c.fin_de_tour();
        assert_eq!((c.round, c.au_tour_de()), (2, Some(2))); // placé avant : il agit au round suivant
        // La même fiche de personnage ne rejoint pas deux fois (en Python : le même combattant).
        let encore = c.combattants[0].clone();
        assert!(erreur(c.rejoindre(encore)).contains("déjà dans le combat"));
    }

    #[test]
    fn sans_personne_pour_agir() {
        let options = OptionsCombat {
            tour_par_tour: true,
            ..OptionsCombat::default()
        };
        let mut c = combat_avec(&[], vec![kaito(), ganger()], options);
        c.combattants[0].fiche.set_etat(Etat::Inconscient);
        c.combattants[1].fiche.set_etat(Etat::Inconscient);
        c.fin_de_tour();
        assert_eq!(c.au_tour_de(), None);
    }

    #[test]
    fn budget_option_a_un_deplacement_une_simple_une_mineure() {
        let mut budget = BudgetRound::nouveau();
        for action in TypeAction::TOUS {
            budget.utiliser(action).unwrap();
        }
        for action in TypeAction::TOUS {
            assert!(!budget.peut(action));
        }
    }

    #[test]
    fn budget_option_b_deux_deplacements_une_mineure() {
        let mut budget = BudgetRound::nouveau();
        budget.utiliser(TypeAction::Deplacement).unwrap();
        budget.utiliser(TypeAction::Deplacement).unwrap();
        assert!(!budget.peut(TypeAction::Simple));
        budget.utiliser(TypeAction::Mineure).unwrap();
        assert!(!budget.peut(TypeAction::Mineure));
    }

    #[test]
    fn budget_pas_de_second_deplacement_apres_une_action_simple() {
        let mut budget = BudgetRound::nouveau();
        budget.utiliser(TypeAction::Simple).unwrap();
        budget.utiliser(TypeAction::Deplacement).unwrap();
        assert!(budget.utiliser(TypeAction::Deplacement).is_err());
        assert_eq!(BudgetRound::nouveau().restants(TypeAction::Deplacement), 2);
    }

    // --- Corps à corps -------------------------------------------------------------------------------------

    #[test]
    fn attaque_touche_si_l_esquive_rate() {
        // Ganger 30 (réussite), esquive de Kaito 62 (échec), couteau 3
        let mut c = combat(&[30, 62, 3], vec![kaito(), ganger()]);
        let r = c.attaquer(1, 0, defense(Defense::Esquive)).unwrap();
        assert_eq!(r.issue, Issue::Attaquant);
        assert_eq!(r.touche.as_deref(), Some("Kaito"));
        assert_eq!(c.combattants[0].fiche.pv(), 5);
        assert!(!r.blessure.unwrap().blessure_grave); // 3 < 8 / 2
    }

    #[test]
    fn egalite_l_esquive_gagne() {
        let mut c = combat(&[30, 40], vec![kaito(), ganger()]);
        let r = c.attaquer(1, 0, defense(Defense::Esquive)).unwrap(); // réussite contre réussite
        assert_eq!(r.issue, Issue::Defenseur);
        assert_eq!(r.touche, None);
        assert_eq!(c.combattants[0].fiche.pv(), 8);
    }

    #[test]
    fn egalite_la_riposte_perd() {
        let mut c = combat(&[30, 20, 2], vec![kaito(), ganger()]);
        let r = c.attaquer(1, 0, defense(Defense::Riposte)).unwrap();
        assert_eq!(r.issue, Issue::Attaquant);
        assert_eq!(c.combattants[0].fiche.pv(), 6);
    }

    #[test]
    fn riposte_gagnante_touche_l_attaquant() {
        // Riposte de Kaito à 25 : 05 = critique. Mains nues 1d3 au maximum (3), Force 35 donc −1 : 2 dégâts.
        let mut c = combat(&[30, 5], vec![kaito(), ganger()]);
        let r = c.attaquer(1, 0, defense(Defense::Riposte)).unwrap();
        assert_eq!(r.issue, Issue::Defenseur);
        assert_eq!(r.touche.as_deref(), Some("Ganger"));
        assert_eq!(r.degats_bruts, 2);
        assert_eq!(c.combattants[1].fiche.pv(), 8);
    }

    #[test]
    fn defense_supplementaire_a_moins_20() {
        let mut c = combat(
            &[80, 40, 80, 40],
            vec![kaito(), ganger(), ganger_avec("Ganger 2", Some(couteau()), None)],
        );
        assert_eq!(
            c.attaquer(1, 0, defense(Defense::Esquive))
                .unwrap()
                .defense
                .unwrap()
                .valeur,
            50
        );
        assert_eq!(
            c.attaquer(2, 0, defense(Defense::Esquive))
                .unwrap()
                .defense
                .unwrap()
                .valeur,
            30
        );
    }

    // --- Tir -----------------------------------------------------------------------------------------------

    #[test]
    fn tir_sans_esquive_avec_couvert_et_munitions() {
        // Couvert partiel : 50 − 20 = 30. Jet 20 (réussite), 1d10 = 6, puis test de Constitution raté (70).
        let mut c = combat(&[20, 6, 70], vec![kaito(), ganger()]);
        let options = OptionsAttaque {
            couvert: Couvert::Partiel,
            ..defense(Defense::Esquive)
        };
        let r = c.attaquer(0, 1, options).unwrap();
        assert_eq!(r.attaque.valeur, 30);
        assert_eq!(r.defense, None); // on n'esquive pas une balle
        assert_eq!(c.combattants[0].munitions_restantes(), Some(7));
        assert!(r.blessure.unwrap().blessure_grave); // 6 ≥ 10 / 2
        let g = &c.combattants[1].fiche;
        assert_eq!((g.pv(), g.pv_max(), g.etat()), (4, 5, Etat::Inconscient));
    }

    #[test]
    fn viser_puis_tirer_dans_le_meme_round() {
        let mut c = combat(&[80, 80], vec![kaito(), ganger()]);
        c.viser(0).unwrap(); // action mineure
        assert_eq!(c.attaquer(0, 1, rien()).unwrap().attaque.valeur, 70);
        assert!(!c.combattants[0].vise); // le bonus ne sert qu'une fois
        c.fin_de_round();
        assert_eq!(c.attaquer(0, 1, rien()).unwrap().attaque.valeur, 50);
    }

    #[test]
    fn viser_interdit_de_se_deplacer_ce_round() {
        let mut c = combat(&[], vec![kaito(), ganger()]);
        c.deplacer(0, None).unwrap();
        assert!(c.viser(0).is_err());
        c.fin_de_round();
        c.viser(0).unwrap();
        assert!(c.deplacer(0, None).is_err());
    }

    #[test]
    fn pas_de_deplacement_apres_un_tir_vise() {
        let mut c = combat(&[80], vec![kaito(), ganger()]);
        c.viser(0).unwrap();
        c.attaquer(0, 1, rien()).unwrap(); // le bonus est consommé…
        assert!(c.deplacer(0, None).is_err()); // … mais il a quand même visé ce round
    }

    #[test]
    fn la_visee_se_perd_en_fin_de_round() {
        let mut c = combat(&[80], vec![kaito(), ganger()]);
        c.viser(0).unwrap();
        c.fin_de_round();
        assert_eq!(c.attaquer(0, 1, rien()).unwrap().attaque.valeur, 50);
    }

    #[test]
    fn arme_vide_puis_rechargement() {
        let un_coup = Arme {
            munitions: Some(Munitions::nouvelles(1, Recharge::Simple)),
            ..Arme::nouvelle("Fusil à un coup", ARMES_A_DISTANCE, "2d6", Portee::Longue)
        };
        let mut c = combat(&[90, 90], vec![kaito_avec(Some(un_coup), None), ganger()]);
        c.attaquer(0, 1, rien()).unwrap();
        c.fin_de_round();
        assert!(erreur(c.attaquer(0, 1, rien())).contains("vide"));
        c.recharger(0).unwrap(); // rechargement en action simple : plus d'attaque ce round
        assert!(c.attaquer(0, 1, rien()).is_err());
        c.fin_de_round();
        c.attaquer(0, 1, rien()).unwrap();
    }

    #[test]
    fn arme_de_lancer_quitte_la_main() {
        let javelot = Arme {
            proprietes: [Propriete::Lancer].into(),
            ..Arme::nouvelle("Javelot", ARMES_A_DISTANCE, "1d8", Portee::Courte)
        };
        let mut c = combat(&[60], vec![kaito_avec(Some(javelot), None), ganger()]);
        let r = c.attaquer(0, 1, rien()).unwrap();
        assert!(c.combattants[0].arme.is_none());
        assert!(r.effets.iter().any(|e| e.contains("lancée")));
    }

    // --- Degrés de réussite ----------------------------------------------------------------------------------

    #[test]
    fn critique_degats_max_et_armure_a_moitie() {
        // 05 ≤ 50 / 5 : critique. 1d10 au maximum = 10, gilet 3 // 2 = 1, donc 9 dégâts. Constitution réussie (20).
        let mut c = combat(
            &[5, 20],
            vec![kaito(), ganger_avec("Ganger", Some(couteau()), Some(gilet()))],
        );
        let r = c.attaquer(0, 1, rien()).unwrap();
        assert_eq!(r.attaque.degre, Degre::Critique);
        assert_eq!((r.degats_bruts, r.protection), (10, 1));
        assert_eq!(c.combattants[1].fiche.pv(), 1);
        assert_eq!(c.combattants[1].fiche.etat(), Etat::Actif);
    }

    #[test]
    fn majeure_de_supplementaire() {
        // 20 ≤ 50 / 2 : majeure. 1d10 = 4, +1d10 = 3, donc 7. Constitution réussie (10).
        let mut c = combat(&[20, 4, 3, 10], vec![kaito(), ganger()]);
        assert_eq!(c.attaquer(0, 1, rien()).unwrap().degats_bruts, 7);
        assert_eq!(c.combattants[1].fiche.pv(), 3);
    }

    #[test]
    fn majeure_desarmer() {
        let mut c = combat(&[15, 2], vec![kaito(), ganger()]);
        let options = OptionsAttaque {
            bonus_majeure: Majeure::Bonus(BonusMajeure::Desarmer),
            ..rien()
        };
        let r = c.attaquer(1, 0, options).unwrap();
        assert_eq!(r.attaque.degre, Degre::Majeure);
        assert!(c.combattants[0].arme.is_none());
        assert_eq!(c.combattants[0].fiche.pv(), 6);
    }

    /// Le choix du bonus se fait quand la majeure tombe, parmi les options possibles (le choix de bonus de la 0.3).
    #[test]
    fn le_bonus_d_une_majeure_se_choisit_quand_elle_tombe() {
        let mut c = combat(&[15, 2], vec![kaito(), ganger()]);
        let mut vus = Vec::new();
        let mut choisir = |s: &Combattant, v: &Combattant, options: &[BonusMajeure]| {
            vus.push((s.nom().to_string(), v.nom().to_string(), options.to_vec()));
            BonusMajeure::Desarmer
        };
        let options = OptionsAttaque {
            bonus_majeure: Majeure::Choix(&mut choisir),
            ..OptionsAttaque::default()
        };
        let r = c.attaquer(1, 0, options).unwrap();
        assert!(r.effets.contains(&"Kaito est désarmé (Pistolet).".to_string()));
        use BonusMajeure::*;
        assert_eq!(
            vus,
            [(
                "Ganger".into(),
                "Kaito".into(),
                vec![DeSupplementaire, Desarmer, Repousser]
            )]
        );
    }

    #[test]
    fn maladresse_brise_une_arme_fragile() {
        let batte = Arme {
            proprietes: [Propriete::Fragile].into(),
            ..Arme::nouvelle("Batte fêlée", CORPS_A_CORPS, "1d6", Portee::Contact)
        };
        let mut c = combat(&[97, 3], vec![kaito(), ganger_avec("Ganger", Some(batte), None)]);
        let r = c.attaquer(1, 0, rien()).unwrap(); // combat 45 : maladresse de 96 à 100
        assert_eq!(r.attaque.degre, Degre::Maladresse);
        assert!(c.combattants[1].arme.is_none());
        assert_eq!(c.combattants[0].fiche.pv(), 8);
    }

    // --- Blessures, agonie et destin ---------------------------------------------------------------------------

    #[test]
    fn mort_instantanee_seulement_en_realiste() {
        let brute = || {
            ganger_avec(
                "Ganger",
                Some(Arme::nouvelle(
                    "Masse lourde",
                    CORPS_A_CORPS,
                    "2d6+2",
                    Portee::Contact,
                )),
                None,
            )
        };
        let realiste = OptionsCombat {
            curseur: Curseur::Realiste,
            ..OptionsCombat::default()
        };
        let mut c = combat_avec(&[3], vec![kaito(), brute()], realiste);
        let r = c.attaquer(1, 0, rien()).unwrap(); // critique : 14
        assert!(r.blessure.unwrap().mort_instantanee);
        assert_eq!(c.combattants[0].fiche.etat(), Etat::Mort);

        let mut c = combat(&[3], vec![kaito(), brute()]);
        c.attaquer(1, 0, rien()).unwrap();
        assert_eq!(c.combattants[0].fiche.pv(), 0);
        assert_eq!(c.combattants[0].fiche.etat(), Etat::Mourant);
    }

    #[test]
    fn le_mourant_teste_sa_constitution_en_fin_de_round() {
        let mut k = kaito();
        k.fiche.set_pv(0);
        k.fiche.set_etat(Etat::Mourant);
        let mut c = combat(&[30, 60], vec![k, ganger()]);
        assert!(c.fin_de_round()[0].1.reussi()); // Constitution 45 : 30 réussit
        assert_eq!(c.combattants[0].fiche.etat(), Etat::Mourant);
        c.fin_de_round(); // 60 échoue
        assert_eq!(c.combattants[0].fiche.etat(), Etat::Mort);
    }

    #[test]
    fn sursis_du_mourant() {
        let mut k = kaito();
        k.fiche.set_pv(2);
        let mut c = combat(&[30, 3, 60], vec![k, ganger()]);
        c.attaquer(1, 0, rien()).unwrap(); // couteau : 3 dégâts, Kaito tombe à 0 et devient mourant
        assert_eq!(c.combattants[0].fiche.etat(), Etat::Mourant);
        assert!(c.fin_de_round().is_empty()); // sursis : pas de test à la fin du round où il tombe
        assert_eq!(c.fin_de_round()[0].1.jet, 60); // premier test à la fin du round suivant
        assert_eq!(c.combattants[0].fiche.etat(), Etat::Mort);
    }

    #[test]
    fn stabiliser_un_mourant() {
        let mut g = ganger();
        g.fiche.set_pv(0);
        g.fiche.set_etat(Etat::Mourant);
        let mut c = combat(&[3], vec![kaito(), g]);
        assert!(c.stabiliser(0, 1).unwrap().reussi()); // Médecine 5
        assert_eq!(c.combattants[1].fiche.etat(), Etat::Stable);
    }

    #[test]
    fn point_de_destin_laisse_pour_mort() {
        let mut k = kaito();
        k.fiche.set_points_destin(1);
        k.fiche.set_pv(0);
        k.fiche.set_etat(Etat::Mort);
        laisser_pour_mort(&mut k).unwrap();
        assert_eq!(k.fiche.etat(), Etat::Stable);
        assert_eq!(k.fiche.points_destin(), 0);
        k.fiche.set_etat(Etat::Mort);
        assert!(laisser_pour_mort(&mut k).is_err());
    }

    #[test]
    fn difficulte_choisie_par_le_mj() {
        let mut k = kaito();
        k.fiche.set_etat(Etat::Inconscient);
        let mut c = combat(&[60, 2], vec![k, ganger()]);
        let options = OptionsAttaque {
            difficulte: Some(Difficulte::Facile),
            ..rien()
        };
        let r = c.attaquer(1, 0, options).unwrap();
        assert_eq!(r.attaque.valeur, 65); // 45 + 20 contre une cible sans défense
        assert_eq!(r.issue, Issue::Attaquant);
    }

    #[test]
    fn pnj_competences_hors_combat() {
        let mut medecin = FichePnj {
            competences: [("Médecine".to_string(), 70)].into_iter().collect(),
            ..FichePnj::nouvelle("Charcudoc", 30, 10)
        };
        assert_eq!(medecin.competence("Médecine"), 70);
        assert_eq!(medecin.competence("Esquive"), 30); // compétence de combat
        assert_eq!(medecin.competence("Perception"), 25);
        assert_eq!(medecin.competence("Piratage"), 25); // valeur par défaut
        medecin.blessure_grave = true;
        assert_eq!(medecin.valeur("Médecine"), 50);
    }

    #[test]
    fn on_n_attaque_pas_un_mort() {
        let mut g = ganger();
        g.fiche.set_etat(Etat::Mort);
        assert!(combat(&[], vec![kaito(), g]).attaquer(0, 1, rien()).is_err());
    }

    // --- Malus ---------------------------------------------------------------------------------------------

    #[test]
    fn malus_de_blessure_grave_et_d_armure() {
        let mut k = kaito_avec(
            Some(pistolet()),
            Some(armure_avec_malus("Exosquelette", 5, "Esquive", -20)),
        );
        assert_eq!(k.valeur("Esquive").unwrap(), 30);
        k.fiche.set_blessure_grave(true);
        assert_eq!(k.valeur("Esquive").unwrap(), 10);
        assert_eq!(k.valeur("Perception").unwrap(), 30);
        assert_eq!(k.fiche.pv_max(), 4);
    }

    // --- Embuscade -------------------------------------------------------------------------------------------

    #[test]
    fn embuscade() {
        // Discrétion 60 : 10 = critique ; Perception 50 : 40 = réussite. Victimes surprises.
        let r = tester_embuscade(&mut Des::truques(&[10, 40]), 50, 60);
        assert!(r.surpris);
        assert_eq!(
            (r.discretion.degre, r.perception.degre),
            (Degre::Critique, Degre::Reussite)
        );
        // Majeure contre majeure : l'égalité profite aux victimes.
        assert!(!tester_embuscade(&mut Des::truques(&[20, 20]), 50, 60).surpris);
    }

    #[test]
    fn le_camp_surpris_perd_son_premier_round() {
        let options = OptionsCombat {
            surpris: vec![0],
            ..OptionsCombat::default()
        };
        let mut c = combat_avec(&[40, 2], vec![kaito(), ganger()], options);
        assert!(!c.peut_agir(0));
        assert!(c.deplacer(0, None).is_err());
        let r = c.attaquer(1, 0, defense(Defense::Esquive)).unwrap();
        assert_eq!(r.defense, None); // surpris : pas de défense
        c.fin_de_round();
        assert!(c.peut_agir(0));
    }

    #[test]
    fn une_arme_perforante_divise_l_armure() {
        let fusil = Arme {
            munitions: Some(Munitions::nouvelles(8, Recharge::Mineure)),
            proprietes: [Propriete::Perforante].into(),
            ..Arme::nouvelle("Fusil perforant", ARMES_A_DISTANCE, "1d10", Portee::Courte)
        };
        let garde = Combattant::nouveau(
            FichePnj::nouvelle("Garde", 45, 30),
            "ennemis",
            None,
            Some(armure_avec_malus("Armure tactique", 4, "Discrétion", -20)),
        );
        // 30 : réussite ; 8 dégâts, l'armure n'en arrête que 2
        let mut c = combat(&[30, 8], vec![kaito_avec(Some(fusil), None), garde]);
        let r = c.attaquer(0, 1, rien()).unwrap();
        assert_eq!(r.protection, 2);
        assert_eq!(r.blessure.unwrap().degats, 6);
    }

    #[test]
    fn la_fiche_d_un_pnj_s_ecrit_et_se_relit_comme_la_dataclass() {
        let fiche = FichePnj {
            competences: [("Médecine".to_string(), 70)].into_iter().collect(),
            ..FichePnj::nouvelle("Doc", 30, 10)
        };
        let attendu = json!({"nom": "Doc", "combat": 30, "pv_max_base": 10, "dexterite": 50, "constitution": 50,
            "perception": 25, "competences": {"Médecine": 70}, "competence_defaut": 25, "pv": 10, "etat": "actif",
            "blessure_grave": false, "points_destin": 0, "pm": 0, "sorts": [], "dernier_soin_magique": null,
            "lanceurs_en_echec": [], "moment_echecs_magie": null});
        assert_eq!(
            serde_json::to_string(&fiche.vers_json()).unwrap(),
            attendu.to_string()
        );
        assert_eq!(FichePnj::depuis_json(&attendu).unwrap(), fiche);
        // des PV absents valent les PV max, comme __post_init__
        let courte = FichePnj::depuis_json(&json!({"nom": "Doc", "combat": 30, "pv_max_base": 12})).unwrap();
        assert_eq!((courte.pv, courte.dexterite, courte.perception), (12, 50, 25));
    }

    #[test]
    fn la_fiche_du_personnage_est_partagee_avec_la_session() {
        let fiche = partager(creer_personnage(&netrunner()).unwrap());
        let k = Combattant::nouveau(Rc::clone(&fiche), "joueur", Some(pistolet()), None);
        // Tir réussi (30), 6 dégâts, le ganger réussit sa Constitution (10) ; puis l'esquive réussie de Kaito.
        let mut c = combat(&[30, 6, 10, 30, 40, 20, 70, 3], vec![k, ganger()]);
        c.attaquer(0, 1, rien()).unwrap();
        c.attaquer(1, 0, defense(Defense::Esquive)).unwrap();
        c.fin_de_round();
        c.attaquer(1, 0, defense(Defense::Esquive)).unwrap(); // 20 touche (25 avec sa blessure grave), 70 rate l'esquive, 3 dégâts
        assert_eq!(fiche.borrow().pv, 5); // la session le voit aussitôt
    }

    // --- Le combat sur la carte (test_combat_carte.py) ---------------------------------------------------------

    fn sur_la_carte_avec(
        places: Vec<(Combattant, i32, i32)>,
        terrain: &[(Case, Terrain)],
        des: &[u32],
        largeur: i32,
    ) -> Combat {
        let mut carte = Carte::nouvelle(largeur, 30, terrain.iter().copied().collect());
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
        combat_avec(des, combattants, options)
    }

    fn sur_la_carte(places: Vec<(Combattant, i32, i32)>, terrain: &[(Case, Terrain)]) -> Combat {
        sur_la_carte_avec(places, terrain, &[], 50)
    }

    fn placer(c: &mut Combat, qui: usize, colonne: i32, ligne: i32) {
        let pion = c.pion(qui).unwrap();
        c.carte
            .as_mut()
            .unwrap()
            .positions
            .insert(pion, case(colonne, ligne));
    }

    #[test]
    fn le_joueur_et_ses_allies_d_un_cote_les_ennemis_de_l_autre_les_neutres_de_personne() {
        let (k, mut g) = (kaito(), ganger());
        let (mut allie, mut neutre) = (
            ganger_avec("Mira", None, None),
            ganger_avec("Passant", None, None),
        );
        allie.camp = "allies".into();
        neutre.camp = "neutres".into();
        assert!(meme_cote(&k, &allie) && !meme_cote(&k, &g) && !meme_cote(&neutre, &neutre));
        assert!(debout(&k));
        g.moral = Moral::Rendu;
        assert!(!debout(&g));
    }

    #[test]
    fn sur_la_carte_un_deplacement_dit_ou_il_va_et_coute_un_deplacement() {
        let mut c = sur_la_carte(vec![(kaito(), 2, 5), (ganger(), 20, 5)], &[]);
        assert!(erreur(c.deplacer(0, None)).contains("dit où il va"));
        assert_eq!(c.deplacer(0, Some(case(8, 5))).unwrap(), Some(6));
        assert_eq!(c.position(0), Some(case(8, 5)));
        assert_eq!(c.combattants[0].budget.utilise(TypeAction::Deplacement), 1);
    }

    #[test]
    fn un_deplacement_ne_depasse_pas_six_cases_et_ne_coute_rien_s_il_est_refuse() {
        let mut c = sur_la_carte(vec![(kaito(), 2, 5), (ganger(), 20, 5)], &[]);
        assert!(erreur(c.deplacer(0, Some(case(9, 5)))).contains("ne peut pas atteindre"));
        assert_eq!(c.combattants[0].budget.utilise(TypeAction::Deplacement), 0);
        assert_eq!(c.position(0), Some(case(2, 5)));
    }

    #[test]
    fn deux_deplacements_font_douze_cases_puis_le_budget_est_vide() {
        let mut c = sur_la_carte(vec![(kaito(), 2, 5), (ganger(), 30, 5)], &[]);
        c.deplacer(0, Some(case(8, 5))).unwrap();
        c.deplacer(0, Some(case(14, 5))).unwrap();
        assert!(c.deplacer(0, Some(case(15, 5))).is_err());
    }

    #[test]
    fn un_ennemi_debout_bloque_le_couloir() {
        let couloir: Vec<(Case, Terrain)> = (0..50)
            .flat_map(|colonne| [4, 6].map(|rang| (case(colonne, rang), Terrain::Plein)))
            .collect();
        let mut c = sur_la_carte(vec![(kaito(), 2, 5), (ganger(), 4, 5)], &couloir);
        assert!(c.deplacer(0, Some(case(6, 5))).is_err());
    }

    #[test]
    fn apres_avoir_vise_on_ne_bouge_plus_et_apres_avoir_bouge_on_ne_vise_plus() {
        let mut c = sur_la_carte(vec![(kaito(), 2, 5), (ganger(), 8, 5)], &[]);
        c.viser(0).unwrap();
        assert!(erreur(c.deplacer(0, Some(case(3, 5)))).contains("a visé"));
        let mut c2 = sur_la_carte(vec![(kaito(), 2, 5), (ganger(), 8, 5)], &[]);
        c2.deplacer(0, Some(case(3, 5))).unwrap();
        assert!(erreur(c2.viser(0)).contains("déplacé"));
    }

    #[test]
    fn sur_la_carte_se_mettre_a_couvert_n_est_plus_une_action() {
        let mut c = sur_la_carte(vec![(kaito(), 2, 5), (ganger(), 8, 5)], &[]);
        assert!(erreur(c.se_mettre_a_couvert(1)).contains("derrière un obstacle"));
    }

    #[test]
    fn la_melee_exige_le_contact() {
        let mut c = sur_la_carte(
            vec![(kaito_avec(Some(couteau()), None), 2, 5), (ganger(), 4, 5)],
            &[],
        );
        assert!(c.raison_de_ne_pas_attaquer(1, 0).unwrap().contains("au contact"));
        assert!(erreur(c.attaquer(1, 0, rien())).contains("au contact"));
        assert_eq!(c.combattants[1].budget.utilise(TypeAction::Simple), 0); // refusée : rien n'est dépensé
        placer(&mut c, 1, 3, 5);
        assert_eq!(c.raison_de_ne_pas_attaquer(1, 0), None);
    }

    #[test]
    fn au_dela_de_sa_portee_une_arme_ne_tire_pas() {
        for (arme, portee) in [(pistolet(), 8), (fusil(), 40)] {
            let mut c = sur_la_carte_avec(
                vec![(kaito_avec(Some(arme), None), 0, 5), (ganger(), portee, 5)],
                &[],
                &[],
                60,
            );
            assert_eq!(c.raison_de_ne_pas_attaquer(0, 1), None);
            placer(&mut c, 1, portee + 1, 5);
            assert!(
                c.raison_de_ne_pas_attaquer(0, 1)
                    .unwrap()
                    .contains("hors de portée")
            );
            assert!(erreur(c.attaquer(0, 1, rien())).contains("hors de portée"));
            assert_eq!(c.chance_de_toucher(0, 1, Couvert::Aucun, A_PIED), 0);
        }
    }

    #[test]
    fn un_tir_au_contact_n_a_pas_de_malus() {
        let c = sur_la_carte(vec![(kaito(), 2, 5), (ganger(), 3, 5)], &[]);
        assert_eq!(c.chance_de_toucher(0, 1, Couvert::Aucun, A_PIED), 50); // Armes à distance 50
    }

    #[test]
    fn le_couvert_vient_des_obstacles_de_la_carte() {
        for (terrain, chance, couvert) in [
            (None, 50, Couvert::Aucun),
            (Some(Terrain::Bas), 30, Couvert::Partiel),
            (Some(Terrain::Blinde), 10, Couvert::Lourd),
        ] {
            let terrain: Vec<(Case, Terrain)> = terrain.map(|t| (case(5, 5), t)).into_iter().collect();
            let c = sur_la_carte(vec![(kaito(), 0, 5), (ganger(), 6, 5)], &terrain);
            assert_eq!(c.chance_de_toucher(0, 1, Couvert::Aucun, A_PIED), chance);
            assert_eq!(c.couvert_sur_la_carte(0, 1), couvert);
        }
    }

    #[test]
    fn un_mur_coupe_la_ligne_de_tir() {
        let mut c = sur_la_carte(
            vec![(kaito(), 0, 5), (ganger(), 6, 5)],
            &[(case(3, 5), Terrain::Plein)],
        );
        assert!(
            c.raison_de_ne_pas_attaquer(0, 1)
                .unwrap()
                .contains("coupe la ligne de tir")
        );
        assert_eq!(c.chance_de_toucher(0, 1, Couvert::Aucun, A_PIED), 0);
        assert!(erreur(c.attaquer(0, 1, rien())).contains("coupe la ligne de tir"));
    }

    #[test]
    fn le_tireur_tire_par_dessus_l_obstacle_colle_a_lui() {
        let c = sur_la_carte(
            vec![(kaito(), 0, 5), (ganger(), 6, 5)],
            &[(case(1, 5), Terrain::Bas)],
        );
        assert_eq!(c.chance_de_toucher(0, 1, Couvert::Aucun, A_PIED), 50);
    }

    #[test]
    fn le_couvert_ne_joue_pas_au_corps_a_corps() {
        let c = sur_la_carte(
            vec![(kaito_avec(Some(couteau()), None), 2, 5), (ganger(), 3, 5)],
            &[],
        );
        assert_eq!(c.couvert_sur_la_carte(1, 0), Couvert::Aucun);
    }

    #[test]
    fn le_jet_d_attaque_compte_le_couvert_de_la_carte() {
        // 31 touche à 50 %, rate à 30 % (50 −20 du couvert partiel) ; 1 aux dégâts : pas de blessure grave
        for (terrain, touche) in [(vec![], true), (vec![(case(5, 5), Terrain::Bas)], false)] {
            let mut c = sur_la_carte_avec(vec![(kaito(), 0, 5), (ganger(), 6, 5)], &terrain, &[31, 1], 50);
            assert_eq!(c.attaquer(0, 1, rien()).unwrap().attaque.reussi(), touche);
        }
    }

    #[test]
    fn un_combattant_hors_de_la_carte_ne_peut_ni_attaquer_ni_etre_vise() {
        let mut c = sur_la_carte(vec![(kaito(), 0, 5), (ganger(), 6, 5)], &[]);
        let pion = c.pion(1).unwrap();
        c.carte.as_mut().unwrap().retirer(&pion);
        assert!(
            c.raison_de_ne_pas_attaquer(0, 1)
                .unwrap()
                .contains("n'est pas sur la carte")
        );
    }

    #[test]
    fn repousser_fait_reculer_d_une_case_si_elle_est_libre() {
        let mut c = sur_la_carte(
            vec![(kaito_avec(Some(couteau()), None), 4, 5), (ganger(), 5, 5)],
            &[],
        );
        assert_eq!(c.repousser(0, 1), "Ganger recule d'une case.");
        assert_eq!(c.position(1), Some(case(6, 5)));
    }

    #[test]
    fn repousser_ne_deplace_rien_contre_un_mur() {
        let mut c = sur_la_carte(
            vec![(kaito_avec(Some(couteau()), None), 4, 5), (ganger(), 5, 5)],
            &[(case(6, 5), Terrain::Plein)],
        );
        assert!(c.repousser(0, 1).contains("ne peut pas reculer"));
        assert_eq!(c.position(1), Some(case(5, 5)));
    }

    #[test]
    fn un_fuyard_qui_part_quitte_la_carte() {
        let mut c = sur_la_carte(vec![(kaito(), 0, 5), (ganger(), 6, 5)], &[]);
        c.combattants[1].moral = Moral::EnFuite;
        c.combattants[1].tours_avant_de_partir = 1;
        c.fin_du_tour(1);
        assert_eq!(c.combattants[1].moral, Moral::Parti);
        assert_eq!(c.position(1), None);
    }

    #[test]
    fn sans_carte_le_combat_reste_celui_d_avant() {
        let mut c = combat(&[], vec![kaito(), ganger()]);
        assert!(c.carte.is_none() && c.raison_de_ne_pas_attaquer(0, 1).is_none());
        assert_eq!(c.chance_de_toucher(0, 1, Couvert::Aucun, A_PIED), 50);
        assert_eq!(c.deplacer(0, None).unwrap(), None);
        assert_eq!(c.se_mettre_a_couvert(1).unwrap(), Couvert::Partiel);
    }

    // --- Les armes de zone et l'IEM (test_zone.py) --------------------------------------------------------------

    fn de_zone(nom: &str, degats: Option<&str>, zone: &str, effets: &[&str]) -> Arme {
        Arme {
            degats: degats.map(str::to_string),
            proprietes: [Propriete::Lancer].into(),
            zone: Some(zone.into()),
            effets: effets.iter().map(|e| e.to_string()).collect(),
            usage_unique: true,
            ..Arme::nouvelle(nom, ARMES_A_DISTANCE, "", Portee::Courte)
        }
    }

    fn grenade() -> Arme {
        de_zone("Grenade à fragmentation", Some("3d6"), "petite", &[])
    }

    fn incendiaire() -> Arme {
        de_zone("Grenade incendiaire", Some("2d6"), "petite", &[BRULURE])
    }

    fn flash() -> Arme {
        de_zone("Grenade flash", None, "petite", &[AVEUGLANT])
    }

    fn fumigene() -> Arme {
        de_zone("Grenade fumigène", None, "petite", &[FUMEE])
    }

    fn grenade_iem() -> Arme {
        Arme {
            electronique: true,
            ..de_zone("Grenade IEM", None, "petite", &[IEM])
        }
    }

    fn lance_roquettes() -> Arme {
        Arme {
            munitions: Some(Munitions::nouvelles(1, Recharge::Simple)),
            proprietes: [
                Propriete::DeuxMains,
                Propriete::Perforante,
                Propriete::Encombrante,
            ]
            .into(),
            zone: Some("moyenne".into()),
            ..Arme::nouvelle("Lance-roquettes", ARMES_A_DISTANCE, "4d6", Portee::Longue)
        }
    }

    fn charge() -> Arme {
        Arme {
            zone: Some("grande".into()),
            usage_unique: true,
            posee: true,
            ..Arme::nouvelle("Charge d'explosif", ARMES_A_DISTANCE, "4d6", Portee::Contact)
        }
    }

    fn zone_simple() -> OptionsZone<'static> {
        OptionsZone::default()
    }

    #[test]
    fn les_armes_de_zone_respectent_leurs_bornes() {
        for arme in [
            grenade(),
            incendiaire(),
            flash(),
            fumigene(),
            grenade_iem(),
            lance_roquettes(),
            charge(),
        ] {
            assert_eq!(verifier_arme(&arme, false), Vec::<String>::new(), "{}", arme.nom);
        }
        let petard = de_zone("Pétard", Some("1d6"), "petite", &[]);
        assert!(
            verifier_arme(&petard, false)
                .iter()
                .any(|e| e.contains("hors des bornes"))
        );
        let bombe = Arme {
            usage_unique: false,
            ..de_zone("Bombe", Some("3d6"), "immense", &[])
        };
        assert!(
            verifier_arme(&bombe, false)
                .iter()
                .any(|e| e.contains("Zone inconnue"))
        );
        let vide = Arme {
            usage_unique: false,
            ..de_zone("Rien", None, "petite", &[])
        };
        assert!(
            verifier_arme(&vide, false)
                .iter()
                .any(|e| e.contains("Ni dégâts"))
        );
        let canon = Arme {
            montee: true,
            ..Arme::nouvelle("Canon", ARMES_A_DISTANCE, "4d6", Portee::Longue)
        };
        assert!(
            verifier_arme(&canon, false)
                .iter()
                .any(|e| e.contains("arme montée"))
        ); // s'arrête à 3d6
    }

    #[test]
    fn une_grenade_touche_toute_la_zone() {
        // Athlétisme 20 : 15 réussit. 3d6 = 12. Ganger 1 rate son esquive (80) : 12, il tombe.
        // Ganger 2 esquive (30) : la moitié, 6, blessure grave, et il tient (Constitution 20).
        let mut c = combat(
            &[15, 4, 4, 4, 80, 30, 20],
            vec![
                kaito_avec(Some(grenade()), None),
                ganger_avec("Ganger 1", Some(couteau()), None),
                ganger_avec("Ganger 2", Some(couteau()), None),
            ],
        );
        let r = c.attaquer_zone(0, &[1, 2], zone_simple()).unwrap();
        assert_eq!(
            (r.competence.as_str(), r.issue, r.jet_degats),
            ("Athlétisme", IssueZone::Reussite, 12)
        );
        assert_eq!(c.combattants[1].fiche.etat(), Etat::Mourant);
        assert_eq!(r.cibles[1].degats_bruts, 6);
        assert_eq!(
            (c.combattants[2].fiche.pv(), c.combattants[2].fiche.etat()),
            (4, Etat::Actif)
        );
        assert!(c.combattants[0].arme.is_none()); // une grenade ne sert qu'une fois
    }

    #[test]
    fn ratee_elle_devie() {
        // 50 rate : la moitié des dégâts (6), et +20 pour esquiver (45 + 20 = 65 ; 70 rate). Le gilet en arrête 3.
        let mut c = combat(
            &[50, 4, 4, 4, 70],
            vec![
                kaito_avec(Some(grenade()), None),
                ganger_avec("Ganger", Some(couteau()), Some(gilet())),
            ],
        );
        let r = c.attaquer_zone(0, &[1], zone_simple()).unwrap();
        assert_eq!(r.issue, IssueZone::Deviation);
        assert_eq!(r.cibles[0].esquive.unwrap().valeur, 65);
        assert_eq!(
            (
                r.cibles[0].degats_bruts,
                r.cibles[0].protection,
                c.combattants[1].fiche.pv()
            ),
            (6, 3, 7)
        );
    }

    #[test]
    fn maladresse_aux_pieds_du_lanceur() {
        let allie = Combattant::nouveau(fiche_ganger("Ganger"), "joueur", None, None);
        // 96 : maladresse. Les cibles prévues sont épargnées ; Kaito et son voisin prennent 3 chacun.
        let mut c = combat(
            &[96, 1, 1, 1, 99, 90],
            vec![kaito_avec(Some(grenade()), None), ganger(), allie],
        );
        let options = OptionsZone {
            voisins: vec![2],
            ..zone_simple()
        };
        let r = c.attaquer_zone(0, &[1], options).unwrap();
        assert_eq!(r.issue, IssueZone::Maladresse);
        assert_eq!(
            r.cibles.iter().map(|x| x.qui.as_str()).collect::<Vec<_>>(),
            ["Kaito", "Ganger"]
        );
        assert_eq!(c.combattants[1].fiche.pv(), 10);
        assert_eq!(
            c.combattants[0].fiche.pv(),
            c.combattants[0].fiche.pv_max_base() - 3
        );
        assert_eq!(c.combattants[2].fiche.pv(), 7);
    }

    #[test]
    fn esquive_majeure_couvert_lourd_et_sans_esquive() {
        // Armes à distance 50 : 20 réussit. 4d6 = 12. A rate son esquive mais il est à couvert : 6 (blessure grave,
        // il tient sa Constitution : 20). B esquive en majeure (10) : rien. C n'esquive pas : 12.
        let mut c = combat(
            &[20, 3, 3, 3, 3, 90, 20, 10],
            vec![
                kaito_avec(Some(lance_roquettes()), None),
                ganger_avec("A", Some(couteau()), None),
                ganger_avec("B", Some(couteau()), None),
                ganger_avec("C", Some(couteau()), None),
            ],
        );
        let options = OptionsZone {
            couverts_lourds: vec![1],
            sans_esquive: vec![3],
            ..zone_simple()
        };
        let r = c.attaquer_zone(0, &[1, 2, 3], options).unwrap();
        assert_eq!(
            r.cibles.iter().map(|x| x.degats_bruts).collect::<Vec<_>>(),
            [6, 0, 12]
        );
        assert!(r.cibles[2].esquive.is_none() && c.combattants[2].fiche.pv() == 10);
        assert_eq!(c.combattants[0].munitions_restantes(), Some(0));
        assert!(erreur(c.attaquer_zone(0, &[1], zone_simple())).contains("vide"));
    }

    #[test]
    fn une_roquette_perforante_ne_laisse_que_la_moitie_de_l_armure() {
        let mut c = combat(
            &[20, 1, 1, 1, 1, 90],
            vec![
                kaito_avec(Some(lance_roquettes()), None),
                ganger_avec("Ganger", Some(couteau()), Some(gilet())),
            ],
        );
        assert_eq!(
            c.attaquer_zone(0, &[1], zone_simple()).unwrap().cibles[0].protection,
            1
        );
    }

    #[test]
    fn les_limites_de_la_zone() {
        let gangers = (0..3).map(|i| ganger_avec(&format!("G{i}"), Some(couteau()), None));
        let mut c = combat(
            &[],
            std::iter::once(kaito_avec(Some(grenade()), None))
                .chain(gangers)
                .collect(),
        );
        assert!(erreur(c.attaquer_zone(0, &[1, 2, 3], zone_simple())).contains("2 cibles au plus"));
        assert!(erreur(c.attaquer_zone(0, &[1, 1], zone_simple())).contains("deux fois"));
        assert!(erreur(c.attaquer(0, 1, rien())).contains("attaque de zone"));
        c.combattants[0].arme = None;
        assert!(erreur(c.attaquer_zone(0, &[1], zone_simple())).contains("pas d'arme de zone"));
    }

    #[test]
    fn un_pnj_lance_avec_son_pourcentage_de_combat() {
        let mut c = combat(
            &[30, 1, 1, 1, 90],
            vec![kaito(), ganger_avec("Ganger", Some(grenade()), None)],
        );
        let r = c.attaquer_zone(1, &[0], zone_simple()).unwrap();
        assert_eq!(
            (r.competence.as_str(), r.attaque.valeur),
            ("Armes à distance", 45)
        );
    }

    #[test]
    fn une_charge_posee_se_joue_en_artisanat_sans_explosifs() {
        let mut c = combat(
            &[20, 1, 1, 1, 1, 90],
            vec![kaito_avec(Some(charge()), None), ganger()],
        );
        assert_eq!(
            c.attaquer_zone(0, &[1], zone_simple()).unwrap().competence,
            "Artisanat"
        );
    }

    #[test]
    fn brulure_persistante() {
        // 2d6 = 4. A rate son esquive : il brûle. B esquive en majeure (10) : ni dégâts ni brûlure.
        let mut c = combat(
            &[15, 2, 2, 90, 10],
            vec![
                kaito_avec(Some(incendiaire()), None),
                ganger_avec("A", Some(couteau()), None),
                ganger_avec("B", Some(couteau()), None),
            ],
        );
        let r = c.attaquer_zone(0, &[1, 2], zone_simple()).unwrap();
        let effets = &c.combattants[1].effets;
        assert!(effets.len() == 1 && effets[0].nature == "attaque" && effets[0].persistant);
        assert!(c.combattants[2].effets.is_empty() && r.cibles[1].effets.is_empty());
    }

    #[test]
    fn flash_aveuglant() {
        // Pas d'esquive ni de dégâts : chacun teste sa Constitution (50). A rate (80), B tient (20).
        let mut c = combat(
            &[15, 80, 20],
            vec![
                kaito_avec(Some(flash()), None),
                ganger_avec("A", Some(couteau()), None),
                ganger_avec("B", Some(couteau()), None),
            ],
        );
        let r = c.attaquer_zone(0, &[1, 2], zone_simple()).unwrap();
        assert!(r.jet_degats == 0 && r.cibles[0].blessure.is_none());
        assert_eq!(c.combattants[1].valeur("Esquive").unwrap(), 25);
        assert_eq!(c.combattants[2].valeur("Esquive").unwrap(), 45);
    }

    #[test]
    fn fumee() {
        let mut c = combat(&[15], vec![kaito_avec(Some(fumigene()), None), ganger()]);
        let r = c.attaquer_zone(0, &[], zone_simple()).unwrap();
        assert_eq!(c.fumee, 3);
        assert!(r.effets.last().unwrap().contains("couvert lourd"));
        c.fin_de_round();
        assert_eq!(c.fumee, 2);
    }

    fn pistolet_viseur() -> Arme {
        Arme {
            munitions: Some(Munitions::nouvelles(10, Recharge::Simple)),
            qualite: Qualite::Origine,
            modifications: vec![Modification {
                electronique: true,
                ..Modification::nouvelle("Viseur holographique", "précision", 5)
            }],
            ..Arme::nouvelle("Pistolet", ARMES_A_DISTANCE, "1d8", Portee::Courte)
        }
    }

    fn mantis() -> Arme {
        Arme {
            proprietes: [Propriete::DeuxMains].into(),
            ..Arme::nouvelle("Lames-mantis", CORPS_A_CORPS, "2d6", Portee::Contact)
        }
    }

    fn implants_de_kaito() -> Vec<Dict> {
        let implants = json!([{"nom": "Yeux cybernétiques", "qualite": "d'origine", "sm": 2},
            {"nom": "Kerenzikov", "qualite": "d'origine", "sm": 4, "competence": "Esquive", "bonus": 5}]);
        serde_json::from_value(implants).unwrap()
    }

    fn kaito_augmente() -> Combattant {
        let mut k = kaito_avec(Some(pistolet_viseur()), None);
        if let Some(p) = k.fiche.personnage() {
            p.borrow_mut().implants = implants_de_kaito();
        }
        k.armure_implantee = Some(Armure::nouvelle("Peau dermique", 2));
        k.armes_implantees = ["Lames-mantis".to_string()].into();
        k
    }

    #[test]
    fn l_iem_coupe_les_implants() {
        let k = kaito_augmente();
        assert_eq!(
            (
                k.valeur("Esquive").unwrap(),
                k.protection(),
                pistolet_viseur().bonus().jet
            ),
            (55, 2, 5)
        );
        let mut c = combat(&[15], vec![k, ganger_avec("Ganger", Some(grenade_iem()), None)]);
        let r = c.attaquer_zone(1, &[0], zone_simple()).unwrap();
        assert!(
            r.cibles[0]
                .effets
                .iter()
                .any(|e| e.contains("yeux cybernétiques"))
        );
        let k = &c.combattants[0];
        assert!(k.iem());
        assert_eq!(k.valeur("Esquive").unwrap(), 50 - 20); // plus de Kerenzikov, et aveuglé
        assert_eq!(k.protection(), 0);
        assert_eq!(pistolet_viseur().bonus_sans(true).jet, 0);
        c.combattants[0].arme = Some(mantis());
        assert!(erreur(c.attaquer(0, 1, rien())).contains("coupée par l'IEM"));
        c.fin_de_round();
        let k = &c.combattants[0];
        assert!(!k.iem() && k.valeur("Esquive").unwrap() == 55 && k.protection() == 2);
    }

    #[test]
    fn le_tir_perd_son_viseur_sous_l_iem() {
        let mut k = kaito_augmente();
        subir_iem(&mut k, "Grenade IEM");
        let mut c = combat(&[99, 3], vec![k, ganger()]);
        // Armes à distance 50, sans le viseur, et aveuglé
        assert_eq!(c.attaquer(0, 1, rien()).unwrap().attaque.valeur, 50 - 20);
    }

    #[test]
    fn le_blindage_iem_protege() {
        let mut k = kaito_augmente();
        k.blindage_iem = true;
        assert_eq!(subir_iem(&mut k, "Grenade IEM"), ["blindage IEM : aucun effet"]);
        assert!(!k.iem());
    }

    // --- Les véhicules et les drones en combat (test_armement.py) -----------------------------------------------

    fn mitrailleuse_lourde() -> Arme {
        Arme {
            munitions: Some(Munitions::nouvelles(100, Recharge::Simple)),
            proprietes: [Propriete::Perforante].into(),
            montee: true,
            ..Arme::nouvelle("Mitrailleuse lourde", ARMES_A_DISTANCE, "3d6", Portee::Longue)
        }
    }

    fn blinde() -> Vehicule {
        Vehicule {
            places: 8,
            electronique: true,
            systemes: vec!["Lance-fumigènes".into()],
            ..Vehicule::nouveau("Blindé", "terrestre", "lourd", "moyenne", -10, 50, 6)
        }
    }

    fn av() -> Vehicule {
        Vehicule {
            electronique: true,
            systemes: vec!["Leurres".into()],
            ..Vehicule::nouveau("AV", "aérien", "lourd", "très rapide", 0, 50, 6)
        }
    }

    fn drone() -> Vehicule {
        Vehicule {
            places: 0,
            electronique: true,
            ..Vehicule::nouveau("Drone de combat", "aérien", "drone", "rapide", 10, 10, 1)
        }
    }

    fn tireur(t: &str) -> OptionsAttaque<'_> {
        OptionsAttaque {
            tireur: t,
            ..OptionsAttaque::default()
        }
    }

    #[test]
    fn tirer_depuis_un_vehicule() {
        let mut c = combat(&[99, 3], vec![kaito(), ganger()]);
        assert_eq!(
            c.attaquer(0, 1, tireur("conducteur")).unwrap().attaque.valeur,
            50 - 20
        );
        let mut c = combat(&[99, 3], vec![kaito(), ganger()]);
        assert_eq!(
            c.attaquer(0, 1, tireur("passager")).unwrap().attaque.valeur,
            50 - 10
        );
        let a_deux_mains = Arme {
            proprietes: [Propriete::DeuxMains].into(),
            ..fusil()
        };
        let mut c = combat(&[], vec![kaito_avec(Some(a_deux_mains), None), ganger()]);
        assert!(erreur(c.attaquer(0, 1, tireur("conducteur"))).contains("une main"));
        let mut c = combat(&[], vec![kaito_avec(Some(mitrailleuse_lourde()), None), ganger()]);
        assert!(erreur(c.attaquer(0, 1, rien())).contains("tourelle"));
    }

    #[test]
    fn tirer_sur_la_carrosserie() {
        let mut voiture = Engin::nouveau(voiture());
        let mut c = combat(&[20, 7], vec![kaito()]);
        let r = c
            .tirer_sur_vehicule(0, &mut voiture, "carrosserie", A_PIED, Difficulte::Normale)
            .unwrap();
        assert_eq!(
            (r.degats_bruts, r.blindage, r.structure_perdue, voiture.structure),
            (7, 2, 5, 25)
        );
        let perforant = Arme {
            munitions: Some(Munitions::nouvelles(5, Recharge::Simple)),
            proprietes: [Propriete::DeuxMains, Propriete::Perforante].into(),
            ..Arme::nouvelle("Fusil perforant", ARMES_A_DISTANCE, "2d6", Portee::Longue)
        };
        let mut blinde = Engin::nouveau(blinde());
        let mut c = combat(&[20, 4, 4], vec![kaito_avec(Some(perforant), None)]);
        let r = c
            .tirer_sur_vehicule(0, &mut blinde, "carrosserie", A_PIED, Difficulte::Normale)
            .unwrap();
        assert_eq!((r.blindage, r.structure_perdue), (3, 5));
    }

    #[test]
    fn viser_les_pneus() {
        let mut voiture = Engin::nouveau(voiture());
        let mut c = combat(&[25], vec![kaito()]);
        let r = c
            .tirer_sur_vehicule(0, &mut voiture, "pneus", A_PIED, Difficulte::Normale)
            .unwrap();
        assert!(r.attaque.unwrap().valeur == 30 && r.touche); // difficile
        assert!(voiture.vitesse() == "moyenne" && voiture.structure == 30);
        let mut blinde = Engin::nouveau(blinde());
        let r = combat(&[], vec![kaito()]).tirer_sur_vehicule(
            0,
            &mut blinde,
            "pneus",
            A_PIED,
            Difficulte::Normale,
        );
        assert!(erreur(r).contains("blindé"));
    }

    #[test]
    fn les_leurres_detournent_une_roquette() {
        let mut av = Engin::nouveau(av());
        let mut c = combat(&[], vec![kaito_avec(Some(lance_roquettes()), None)]);
        let r = c
            .tirer_sur_vehicule(0, &mut av, "carrosserie", A_PIED, Difficulte::Normale)
            .unwrap();
        assert!(r.attaque.is_none() && r.effets[0].contains("leurres") && av.structure == 50);
        assert!(av.systemes_utilises.contains("Leurres"));
    }

    #[test]
    fn eperonner_un_pieton_puis_une_moto() {
        // Pilotage 40 : 10 réussit, l'Esquive du ganger rate (90). 2d6 + 1d6 (rapide) = 9 ; Constitution 20.
        let mut voiture_k = Engin::nouveau(voiture());
        let mut c = combat(&[10, 90, 3, 3, 3, 20], vec![kaito(), ganger()]);
        let r = c.eperonner(0, &mut voiture_k, 1, None).unwrap();
        assert!(r.touche && r.degats == 9 && c.combattants[1].fiche.pv() == 1);
        assert!(r.recul == 2 && voiture_k.structure == 28); // la moitié (4), moins son blindage (2)
        let mut moto = Engin::nouveau(moto());
        let mut c = combat(
            &[10, 90, 3, 3, 3],
            vec![kaito(), ganger_avec("Motard", Some(couteau()), None)],
        );
        let r = c
            .eperonner(0, &mut Engin::nouveau(voiture()), 1, Some(&mut moto))
            .unwrap();
        assert_eq!(r.defense.valeur, 25 + 10); // Pilotage du PNJ, plus la maniabilité de la moto
        assert_eq!(moto.structure, 15 - (9 - 1));
    }

    #[test]
    fn la_cible_evite_le_choc() {
        let mut c = combat(&[30, 10], vec![kaito(), ganger()]);
        let r = c.eperonner(0, &mut Engin::nouveau(voiture()), 1, None).unwrap();
        assert!(!r.touche && c.combattants[1].fiche.pv() == 10);
    }

    #[test]
    fn iem_sur_les_vehicules() {
        assert!(iem_sur_engin(&mut Engin::nouveau(voiture()))[0].contains("mécanique"));
        let mut electrique = Engin::nouveau(Vehicule {
            electronique: true,
            ..voiture()
        });
        iem_sur_engin(&mut electrique);
        assert!(electrique.coupe == 1 && electrique.vitesse() == "moyenne");
        let mut blinde = Engin::nouveau(Vehicule {
            electronique: true,
            systemes: vec!["Blindage IEM de véhicule".into()],
            ..voiture()
        });
        assert!(iem_sur_engin(&mut blinde)[0].contains("aucun effet") && blinde.coupe == 0);
        assert_eq!(iem_sur_engin(&mut Engin::nouveau(av())).len(), 2); // un véhicule aérien : le test de Pilotage
    }

    #[test]
    fn une_grenade_touche_aussi_le_vehicule() {
        let mut voiture = Engin::nouveau(voiture());
        let mut c = combat(
            &[15, 4, 4, 4, 90],
            vec![kaito_avec(Some(grenade()), None), ganger()],
        );
        let options = OptionsZone {
            vehicules: vec![&mut voiture],
            ..zone_simple()
        };
        let r = c.attaquer_zone(0, &[1], options).unwrap();
        assert_eq!(
            r.vehicules,
            [("Voiture".to_string(), 10, "intact".to_string(), vec![])]
        );
        assert_eq!(voiture.structure, 20);
    }

    #[test]
    fn un_drone_autonome() {
        let mut d = combattant_drone(Engin::nouveau(drone()), "ennemis", Some(pistolet()), None, false);
        assert!(d.valeur("Armes à distance").unwrap() == 40 && d.protection() == 1 && d.fiche.pv() == 10);
        let r = blesser(&mut Des::truques(&[]), Curseur::Standard, &mut d, 12);
        assert_eq!(r.etat, Etat::Mort);
        assert_eq!(d.drone.as_ref().unwrap().structure, 0);
    }

    #[test]
    fn un_drone_telepilote_agit_avec_l_action_de_son_operateur() {
        // En Rust, l'opérateur est désigné par son indice dans le combat : le drone y entre avec lui.
        let g = ganger_fiche(FichePnj {
            dexterite: 40,
            ..fiche_ganger("Ganger")
        });
        let d = combattant_drone(
            Engin::nouveau(drone()),
            "joueur",
            Some(pistolet()),
            Some(0),
            false,
        );
        let options = OptionsCombat {
            tour_par_tour: true,
            ..OptionsCombat::default()
        };
        let mut c = combat_avec(&[99, 3], vec![kaito(), g, d], options);
        assert_eq!(c.valeur(2, "Armes à distance").unwrap(), 40); // le Pilotage de Kaito
        let jouent: Vec<&str> = c
            .ordre
            .iter()
            .filter(|&&i| c.peut_agir(i))
            .map(|&i| c.combattants[i].nom())
            .collect();
        assert_eq!(jouent, ["Kaito", "Ganger"]); // pas de tour à lui
        c.attaquer(2, 1, rien()).unwrap();
        assert!(erreur(c.attaquer(0, 1, rien())).contains("budget")); // Kaito a piloté : plus d'action simple
        if let Some(p) = c.combattants[0].fiche.personnage() {
            p.borrow_mut().implants =
                serde_json::from_value(json!([{"nom": "Neuroport", "qualite": "d'origine", "sm": 2}]))
                    .unwrap();
        }
        assert_eq!(c.valeur(2, "Armes à distance").unwrap(), 75); // son Piratage, par le neuroport
    }

    #[test]
    fn l_iem_grille_un_drone_sauf_blindage() {
        let mut d = combattant_drone(Engin::nouveau(drone()), "ennemis", Some(pistolet()), None, false);
        assert!(subir_iem(&mut d, "Grenade IEM")[0].contains("grillé") && d.fiche.etat() == Etat::Mort);
        let mut blinde = combattant_drone(Engin::nouveau(drone()), "ennemis", Some(pistolet()), None, true);
        assert!(subir_iem(&mut blinde, "Grenade IEM")[0].contains("coupé"));
        assert!(!combat(&[], vec![blinde]).peut_agir(0));
    }

    // --- Les munitions comptées en combat (la partie combat de test_inventaire.py) -------------------------------

    fn cyberpunk() -> Rc<Vec<Arme>> {
        let univers: Value = ressources::lire_univers("cyberpunk.json").unwrap();
        Rc::new(
            univers["armes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| Arme::depuis_json(a).unwrap())
                .collect(),
        )
    }

    /// Yuki, la Solo des tests Python, équipée au départ (son arme, deux chargeurs, une boîte, le gilet), en combat
    /// avec son inventaire pour réserve.
    fn yuki_en_combat(arme: &str, armes_a_distance: i32) -> (Combat, Partage<Personnage>) {
        let u = cyberpunk();
        let caracs = Caracteristique::TOUTES.into_iter().map(|c| (c, 50)).collect();
        let competences = [(ARMES_A_DISTANCE.to_string(), armes_a_distance)]
            .into_iter()
            .collect();
        let mut p = Personnage::nouveau("Yuki", "Solo", caracs, competences, "m", "l", "d");
        p.caracteristiques.insert(Caracteristique::Force, 60);
        let objets = [
            "chargeurs de rechange".to_string(),
            "lunettes de vision nocturne".to_string(),
        ];
        drop(equipement_de_depart(&mut p, &*u, Some(arme), Some("Gilet balistique"), &objets).unwrap());
        let p = partager(p);
        let mut k = Combattant::nouveau(Rc::clone(&p), "joueur", u.arme(arme).cloned(), None);
        k.reserve = Some(ReserveCombattant::Inventaire(Rc::clone(&u)));
        (combat(&[], vec![k, ganger()]), p)
    }

    fn contenu(p: &Partage<Personnage>) -> Contenu {
        Contenu::depuis_dict(p.borrow().inventaire.as_ref().unwrap()).unwrap()
    }

    fn cartouches(p: &Partage<Personnage>) -> Vec<i64> {
        contenu(p).chargeurs.iter().map(|c| c.cartouches).collect()
    }

    fn vider_chargeurs(p: &Partage<Personnage>) {
        let mut contenu = contenu(p);
        for c in &mut contenu.chargeurs {
            c.cartouches = 0;
        }
        p.borrow_mut().inventaire = Some(contenu.vers_dict());
    }

    #[test]
    fn changer_de_chargeur_puis_garnir_a_la_main() {
        let (mut c, p) = yuki_en_combat("Pistolet lourd", 40);
        c.combattants[0].munitions.insert("Pistolet lourd".into(), 3);
        c.recharger(0).unwrap(); // une action mineure : le chargeur de rechange
        assert_eq!(c.combattants[0].munitions_restantes(), Some(8));
        assert_eq!(c.combattants[0].budget.restants(TypeAction::Mineure), 0);
        assert_eq!(cartouches(&p), [3]); // celui qu'on a retiré est gardé, entamé
        c.combattants[0].munitions.insert("Pistolet lourd".into(), 0);
        c.combattants[0].budget = BudgetRound::nouveau();
        c.recharger(0).unwrap(); // le chargeur entamé : 3 cartouches
        assert_eq!(c.combattants[0].munitions_restantes(), Some(3));
        assert_eq!(cartouches(&p), [0]);
        c.combattants[0].budget = BudgetRound::nouveau();
        c.combattants[0].munitions.insert("Pistolet lourd".into(), 0);
        assert!(erreur(c.recharger(0)).contains("Plus de chargeur garni sous la main"));
        assert_eq!(c.combattants[0].budget.restants(TypeAction::Mineure), 1); // l'action n'est pas perdue
        // Garnir à la main : 3 cartouches par action simple à moins de 50, + 2 avec l'action mineure
        assert_eq!(c.garnir(0, true).unwrap(), 5);
        assert_eq!(cartouches(&p), [5]);
        assert_eq!(contenu(&p).vrac.values().sum::<i64>(), 15);
        let budget = c.combattants[0].budget;
        assert_eq!(
            (
                budget.restants(TypeAction::Simple),
                budget.restants(TypeAction::Mineure)
            ),
            (0, 0)
        );
    }

    #[test]
    fn un_tireur_expert_et_un_garnisseur() {
        let (mut c, p) = yuki_en_combat("Pistolet lourd", 80);
        vider_chargeurs(&p);
        assert_eq!(c.garnir(0, false).unwrap(), 7); // 75 et plus : 7 à la main
        {
            let u = cyberpunk();
            let mut perso = p.borrow_mut();
            let mut i = Inventaire::new(&mut perso, &*u).unwrap();
            i.ajouter(GARNISSEUR, Famille::Outil, None, Dict::new()).unwrap();
        }
        vider_chargeurs(&p);
        c.combattants[0].budget = BudgetRound::nouveau();
        assert_eq!(c.garnir(0, false).unwrap(), 8); // 14 avec le garnisseur, mais le chargeur n'en tient que 8
    }

    #[test]
    fn une_arme_sans_chargeur_se_garnit_directement() {
        let (mut c, p) = yuki_en_combat("Fusil à pompe", 60);
        assert!(!a_chargeur(c.combattants[0].arme.as_ref().unwrap()) && cartouches(&p).is_empty());
        c.combattants[0].munitions.insert("Fusil à pompe".into(), 0);
        c.recharger(0).unwrap(); // pas de chargeur : on garnit, 5 cartouches à 60
        assert_eq!(c.combattants[0].munitions_restantes(), Some(5));
        assert_eq!(c.combattants[0].budget.restants(TypeAction::Simple), 0);
        c.combattants[0].budget = BudgetRound::nouveau();
        assert_eq!(c.garnir(0, false).unwrap(), 1);
        assert_eq!(c.combattants[0].munitions_restantes(), Some(6)); // l'arme est pleine
        let mut sans_vrac = contenu(&p);
        sans_vrac.vrac.clear();
        p.borrow_mut().inventaire = Some(sans_vrac.vers_dict());
        c.combattants[0].munitions.insert("Fusil à pompe".into(), 0);
        c.combattants[0].budget = BudgetRound::nouveau();
        assert!(erreur(c.recharger(0)).contains("Plus de cartouches en vrac"));
    }

    // --- Des combats complets, avec les dés au hasard : le même déroulé que le Python ----------------------------

    /// La trace des combats joués par le script de référence (`reference_combat.py`, hors du dépôt) avec le moteur
    /// Python de la 0.3 : mêlée et moral, tir sur la carte, grenades et IEM, véhicules et drone, effets persistants.
    const REFERENCE: &str = include_str!("../tests/donnees/combat/combats-a-graine.txt");
    const GRAINES: [i128; 4] = [1, 7, 42, 2026];

    struct Trace(Vec<String>);

    impl Trace {
        fn ligne(&mut self, texte: String) {
            self.0.push(texte);
        }

        fn fin_de_tour(&mut self, c: &mut Combat) {
            for (nom, t) in c.fin_de_tour() {
                self.ligne(format!("mourant {nom} {}", res(Some(&t))));
            }
            for s in c.sauvegardes.drain(..) {
                self.0.push(format!(
                    "sauvegarde {} {} {} degats={} fini={}",
                    s.qui,
                    s.sort,
                    res(Some(&s.test)),
                    s.degats,
                    u8::from(s.fini)
                ));
            }
        }

        fn fin_de_round(&mut self, c: &mut Combat) {
            for (nom, t) in c.fin_de_round() {
                self.ligne(format!("mourant {nom} {}", res(Some(&t))));
            }
        }

        fn zone(&mut self, r: &RapportZone) {
            self.ligne(format!(
                "zone {} {} {} {} {} jet={} {}",
                r.attaquant,
                r.arme,
                r.competence,
                res(Some(&r.attaque)),
                r.issue.valeur(),
                r.jet_degats,
                eff(&r.effets)
            ));
            for x in &r.cibles {
                self.ligne(format!(
                    "  cible {} esq={} cl={} brut={} prot={} {} tc={} {}",
                    x.qui,
                    res(x.esquive.as_ref()),
                    u8::from(x.couvert_lourd),
                    x.degats_bruts,
                    x.protection,
                    bl(x.blessure.as_ref()),
                    res(x.test_constitution.as_ref()),
                    eff(&x.effets)
                ));
            }
            for (nom, perdue, etat, textes) in &r.vehicules {
                self.ligne(format!("  vehicule {nom} {perdue} {etat} {}", eff(textes)));
            }
        }

        fn etats(&mut self, c: &Combat, engins: &[&Engin]) {
            for &i in &c.ordre {
                let x = &c.combattants[i];
                let mun = x.munitions_restantes().map_or("-".to_string(), |m| m.to_string());
                self.ligne(format!(
                    "fin {} pv={} {} moral={} arme={} mun={mun} effets={}",
                    x.nom(),
                    x.fiche.pv(),
                    x.fiche.etat().valeur(),
                    x.moral.valeur(),
                    x.arme.as_ref().map_or("-", |a| a.nom.as_str()),
                    x.effets.len()
                ));
            }
            for e in engins {
                self.ligne(format!(
                    "engin {} {} {} vp={} coupe={}",
                    e.nom(),
                    e.structure,
                    e.etat(),
                    e.vitesse_perdue,
                    e.coupe
                ));
            }
            self.ligne(format!("round {}", c.round));
        }

        fn moral(&mut self, c: &mut Combat, a: usize) {
            if c.combattants[a].camp == "ennemis"
                && let Some(rm) = c.tester_moral(a)
            {
                self.ligne(format!(
                    "moral {} [{}] {} {}",
                    rm.qui,
                    rm.declencheurs.join(", "),
                    res(rm.test.as_ref()),
                    rm.moral.valeur()
                ));
            }
        }
    }

    fn res(r: Option<&Resultat>) -> String {
        r.map_or("-".to_string(), |r| {
            format!("{}/{}:{}", r.jet, r.valeur, r.degre.libelle())
        })
    }

    fn bl(b: Option<&RapportBlessure>) -> String {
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

    fn eff(liste: &[String]) -> String {
        format!("[{}]", liste.join(" | "))
    }

    fn att(r: &RapportAttaque) -> String {
        format!(
            "attaque {}>{} {} def={} {} touche={} brut={} prot={} {} {}",
            r.attaquant,
            r.cible,
            res(Some(&r.attaque)),
            res(r.defense.as_ref()),
            r.issue.valeur(),
            r.touche.as_deref().unwrap_or("-"),
            r.degats_bruts,
            r.protection,
            bl(r.blessure.as_ref()),
            eff(&r.effets)
        )
    }

    fn tirv(r: &RapportTirVehicule) -> String {
        format!(
            "tirv {}>{} {} {} touche={} brut={} bl={} perdue={} {} {}",
            r.attaquant,
            r.vehicule,
            r.partie,
            res(r.attaque.as_ref()),
            u8::from(r.touche),
            r.degats_bruts,
            r.blindage,
            r.structure_perdue,
            r.etat,
            eff(&r.effets)
        )
    }

    fn epe(r: &RapportEperonnage) -> String {
        format!(
            "eperon {}>{} {} {} touche={} degats={} sc={} {} recul={} {}",
            r.attaquant,
            r.cible,
            res(Some(&r.attaque)),
            res(Some(&r.defense)),
            u8::from(r.touche),
            r.degats,
            r.structure_cible.map_or("-".to_string(), |s| s.to_string()),
            bl(r.blessure.as_ref()),
            r.recul,
            eff(&r.effets)
        )
    }

    fn pnj(
        nom: &str,
        combat: i32,
        pv: i32,
        dex: i32,
        arme: Option<Arme>,
        armure: Option<Armure>,
        camp: &str,
    ) -> Combattant {
        let fiche = FichePnj {
            dexterite: dex,
            ..FichePnj::nouvelle(nom, combat, pv)
        };
        Combattant::nouveau(fiche, camp, arme, armure)
    }

    fn ennemis_de(c: &Combat, a: usize) -> Vec<usize> {
        c.ordre
            .iter()
            .copied()
            .filter(|&x| {
                let (ca, cx) = (&c.combattants[a], &c.combattants[x]);
                !meme_cote(ca, cx) && cx.conscient() && !cx.hors_combat()
            })
            .collect()
    }

    fn fini(c: &Combat) -> bool {
        c.actifs("ennemis").is_empty() || (c.actifs("joueur").is_empty() && c.actifs("allies").is_empty())
    }

    fn en_tour_par_tour() -> OptionsCombat {
        OptionsCombat {
            tour_par_tour: true,
            ..OptionsCombat::default()
        }
    }

    fn melee(graine: i128, t: &mut Trace) {
        t.ligne(format!("=== melee {graine}"));
        let masse = Arme::nouvelle("Masse lourde", CORPS_A_CORPS, "2d6+2", Portee::Contact);
        let machette = Arme::nouvelle("Machette", CORPS_A_CORPS, "1d6", Portee::Contact);
        let batte = Arme {
            proprietes: [Propriete::Fragile].into(),
            ..Arme::nouvelle("Batte fêlée", CORPS_A_CORPS, "1d6", Portee::Contact)
        };
        let combattants = vec![
            kaito_avec(Some(couteau()), None),
            pnj("Mira", 55, 12, 58, Some(machette), None, "allies"),
            pnj("Brute", 65, 14, 45, Some(masse), None, "ennemis"),
            pnj("Ganger", 45, 10, 55, Some(couteau()), None, "ennemis"),
            pnj("Batteur", 40, 9, 52, Some(batte), None, "ennemis"),
        ];
        let mut c = Combat::nouveau(Des::avec_graine(graine), combattants, en_tour_par_tour());
        for _ in 0..40 {
            let Some(a) = c.au_tour_de() else { break };
            if fini(&c) {
                break;
            }
            t.moral(&mut c, a);
            let cibles = ennemis_de(&c, a);
            if c.combattants[a].moral == Moral::Normal && !cibles.is_empty() {
                let cible = cibles[0];
                let essai = (|| -> Result<(), ActionImpossible> {
                    if c.combattants[a].arme.is_none() && c.combattants[a].arme_lachee.is_some() {
                        let arme = c.combattants[a].arme_lachee.clone();
                        c.degainer(a, arme, false)?;
                        t.ligne(format!("reprend {}", c.combattants[a].nom()));
                    }
                    let defense = c.defense_par_defaut(cible);
                    let mut choix_vus = Vec::new();
                    let mut choisir = |s: &Combattant, v: &Combattant, options: &[BonusMajeure]| {
                        let liste: Vec<&str> = options.iter().map(|o| o.valeur()).collect();
                        choix_vus.push(format!("choix {}>{} {}", s.nom(), v.nom(), liste.join(",")));
                        options.last().copied().unwrap_or_default()
                    };
                    let options = OptionsAttaque {
                        defense: Some(defense),
                        bonus_majeure: Majeure::Choix(&mut choisir),
                        ..OptionsAttaque::default()
                    };
                    let r = c.attaquer(a, cible, options);
                    t.0.extend(choix_vus);
                    t.ligne(att(&r?));
                    Ok(())
                })();
                if let Err(e) = essai {
                    t.ligne(format!("refus {} : {e}", c.combattants[a].nom()));
                }
            }
            t.fin_de_tour(&mut c);
        }
        t.etats(&c, &[]);
    }

    fn tir_sur_la_carte(graine: i128, t: &mut Trace) {
        t.ligne(format!("=== carte {graine}"));
        let combattants = [
            (kaito(), 2, 5),
            (pnj("Mira", 50, 10, 58, Some(pistolet()), None, "allies"), 2, 7),
            (pnj("Tireur", 45, 10, 50, Some(fusil()), None, "ennemis"), 20, 5),
            (
                pnj("Cogneur", 45, 10, 57, Some(couteau()), Some(gilet()), "ennemis"),
                16,
                7,
            ),
        ];
        let terrain: IndexMap<Case, Terrain> = [
            (case(8, 5), Terrain::Bas),
            (case(9, 6), Terrain::Bas),
            (case(14, 4), Terrain::Blinde),
            (case(12, 7), Terrain::Plein),
            (case(12, 8), Terrain::Plein),
            (case(6, 6), Terrain::Difficile),
        ]
        .into_iter()
        .collect();
        let mut carte = Carte::nouvelle(30, 12, terrain);
        let mut liste = Vec::new();
        for (i, (x, colonne, ligne)) in combattants.into_iter().enumerate() {
            carte
                .placer(&Pion::nouveau(i, x.nom()), case(colonne, ligne))
                .unwrap();
            liste.push(x);
        }
        let options = OptionsCombat {
            carte: Some(carte),
            ..en_tour_par_tour()
        };
        let mut c = Combat::nouveau(Des::avec_graine(graine), liste, options);
        c.malus_tir = -10;
        c.malus_tir_long = -10;
        for _ in 0..40 {
            let Some(a) = c.au_tour_de() else { break };
            if fini(&c) {
                break;
            }
            let cibles = ennemis_de(&c, a);
            if c.combattants[a].moral == Moral::Normal && !cibles.is_empty() {
                let ecart = |x: usize| distance(c.position(a).unwrap(), c.position(x).unwrap());
                let mut cible = cibles[0];
                for &x in &cibles {
                    if ecart(x) < ecart(cible) {
                        cible = x;
                    }
                }
                let essai = (|| -> Result<(), ActionImpossible> {
                    let k = &c.combattants[a];
                    if k.arme.as_ref().is_some_and(|x| x.munitions.is_some())
                        && k.munitions_restantes() == Some(0)
                    {
                        c.recharger(a)?;
                        t.ligne(format!("recharge {}", c.combattants[a].nom()));
                    }
                    let mut bouge = false;
                    if c.raison_de_ne_pas_attaquer(a, cible).is_some() {
                        let possibles = c.atteignables(a)?;
                        let but = c.position(cible).unwrap();
                        let mut vers: Option<Case> = None;
                        for &p in possibles.keys() {
                            if vers.is_none_or(|v| distance(p, but) < distance(v, but)) {
                                vers = Some(p);
                            }
                        }
                        if let Some(v) = vers {
                            let cout = c.deplacer(a, Some(v))?.unwrap();
                            bouge = true;
                            let (colonne, ligne) = colonne_ligne(v);
                            t.ligne(format!(
                                "deplace {} ({colonne}, {ligne}) {cout}",
                                c.combattants[a].nom()
                            ));
                        }
                    }
                    match c.raison_de_ne_pas_attaquer(a, cible) {
                        None => {
                            if !bouge && !c.combattants[a].arme_en_main().corps_a_corps() && c.round % 2 == 0
                            {
                                c.viser(a)?;
                                t.ligne(format!("vise {}", c.combattants[a].nom()));
                            }
                            t.ligne(format!(
                                "chance {}>{} {} couvert={}",
                                c.combattants[a].nom(),
                                c.combattants[cible].nom(),
                                c.chance_de_toucher(a, cible, Couvert::Aucun, A_PIED),
                                c.couvert_sur_la_carte(a, cible).valeur()
                            ));
                            let r = c.attaquer(a, cible, defense(c.defense_par_defaut(cible)))?;
                            t.ligne(att(&r));
                        }
                        Some(raison) => t.ligne(format!("raison {} : {raison}", c.combattants[a].nom())),
                    }
                    Ok(())
                })();
                if let Err(e) = essai {
                    t.ligne(format!("refus {} : {e}", c.combattants[a].nom()));
                }
            }
            t.fin_de_tour(&mut c);
        }
        t.etats(&c, &[]);
        for &i in &c.ordre {
            if let Some(p) = c.position(i) {
                let (colonne, ligne) = colonne_ligne(p);
                t.ligne(format!(
                    "position {} ({colonne}, {ligne})",
                    c.combattants[i].nom()
                ));
            }
        }
    }

    fn zones(graine: i128, t: &mut Trace) {
        t.ligne(format!("=== zone {graine}"));
        let mut k = kaito_avec(Some(grenade()), None);
        if let Some(p) = k.fiche.personnage() {
            p.borrow_mut().implants = implants_de_kaito();
        }
        k.armure_implantee = Some(Armure::nouvelle("Peau dermique", 2));
        let combattants = vec![
            k,
            pnj("Mira", 50, 12, 58, Some(flash()), None, "allies"),
            pnj("Pyro", 45, 10, 55, Some(incendiaire()), None, "ennemis"),
            pnj("Tech", 45, 10, 53, Some(grenade_iem()), None, "ennemis"),
            pnj("Garde", 50, 12, 50, Some(fusil()), Some(gilet()), "ennemis"),
        ];
        let mut c = Combat::nouveau(Des::avec_graine(graine), combattants, en_tour_par_tour());
        for _ in 0..40 {
            let Some(a) = c.au_tour_de() else { break };
            if fini(&c) {
                break;
            }
            t.moral(&mut c, a);
            let cibles = ennemis_de(&c, a);
            if c.combattants[a].moral == Moral::Normal && !cibles.is_empty() {
                let essai = (|| -> Result<(), ActionImpossible> {
                    let x = &c.combattants[a];
                    let de_zone = x.arme.as_ref().is_some_and(|w| w.zone.is_some());
                    let vide = x.arme.as_ref().is_some_and(|w| w.munitions.is_some())
                        && x.munitions_restantes() == Some(0);
                    if de_zone {
                        let voisins: Vec<usize> = c
                            .ordre
                            .iter()
                            .copied()
                            .filter(|&v| v != a && meme_cote(&c.combattants[a], &c.combattants[v]))
                            .collect();
                        let options = OptionsZone {
                            voisins,
                            ..zone_simple()
                        };
                        let touches: Vec<usize> = cibles.iter().copied().take(2).collect();
                        let r = c.attaquer_zone(a, &touches, options)?;
                        t.zone(&r);
                    } else if vide {
                        c.recharger(a)?;
                        t.ligne(format!("recharge {}", c.combattants[a].nom()));
                    } else {
                        if a == 0 && c.combattants[a].arme.is_none() {
                            c.degainer(a, Some(pistolet_viseur()), false)?;
                            t.ligne(format!("degaine {}", c.combattants[a].nom()));
                        }
                        let r = c.attaquer(a, cibles[0], defense(c.defense_par_defaut(cibles[0])))?;
                        t.ligne(att(&r));
                    }
                    Ok(())
                })();
                if let Err(e) = essai {
                    t.ligne(format!("refus {} : {e}", c.combattants[a].nom()));
                }
            }
            t.fin_de_tour(&mut c);
        }
        t.etats(&c, &[]);
    }

    fn vehicules(graine: i128, t: &mut Trace) {
        t.ligne(format!("=== vehicules {graine}"));
        let combattants = vec![
            kaito(),
            pnj("Roq", 50, 12, 52, Some(lance_roquettes()), None, "allies"),
            combattant_drone(Engin::nouveau(drone()), "ennemis", Some(pistolet()), None, false),
            pnj("Motard", 45, 10, 50, Some(couteau()), None, "ennemis"),
        ];
        let (k, roq, d, g) = (0, 1, 2, 3);
        let (mut voiture, mut moto, mut av) = (
            Engin::nouveau(voiture()),
            Engin::nouveau(moto()),
            Engin::nouveau(av()),
        );
        let mut c = Combat::nouveau(Des::avec_graine(graine), combattants, OptionsCombat::default());
        let n = Difficulte::Normale;
        let essayer = |t: &mut Trace, r: Result<Option<String>, ActionImpossible>| match r {
            Ok(Some(ligne)) => t.ligne(ligne),
            Ok(None) => {}
            Err(e) => t.ligne(format!("refus : {e}")),
        };
        // Round 1
        let r = c
            .tirer_sur_vehicule(k, &mut voiture, "carrosserie", A_PIED, n)
            .map(|r| Some(tirv(&r)));
        essayer(t, r);
        let r = c
            .tirer_sur_vehicule(roq, &mut av, "carrosserie", A_PIED, n)
            .map(|r| Some(tirv(&r)));
        essayer(t, r);
        let r = c.attaquer(d, k, rien()).map(|r| Some(att(&r)));
        essayer(t, r);
        let r = c.eperonner(g, &mut moto, k, None).map(|r| Some(epe(&r)));
        essayer(t, r);
        t.fin_de_round(&mut c);
        // Round 2
        let r = c
            .tirer_sur_vehicule(k, &mut voiture, "pneus", A_PIED, n)
            .map(|r| Some(tirv(&r)));
        essayer(t, r);
        let r = c.recharger(roq).map(|()| None);
        essayer(t, r);
        let r = c.attaquer(d, k, tireur("tourelle")).map(|r| Some(att(&r)));
        essayer(t, r);
        let r = c
            .eperonner(g, &mut moto, k, Some(&mut voiture))
            .map(|r| Some(epe(&r)));
        essayer(t, r);
        t.fin_de_round(&mut c);
        // Round 3
        let r = c.attaquer(k, d, rien()).map(|r| Some(att(&r)));
        essayer(t, r);
        let options = OptionsZone {
            vehicules: vec![&mut voiture],
            ..zone_simple()
        };
        match c.attaquer_zone(roq, &[d, g], options) {
            Ok(r) => t.zone(&r),
            Err(e) => t.ligne(format!("refus : {e}")),
        }
        let r = c.attaquer(d, k, rien()).map(|r| Some(att(&r)));
        essayer(t, r);
        let r = c.eperonner(g, &mut moto, k, None).map(|r| Some(epe(&r)));
        essayer(t, r);
        t.fin_de_round(&mut c);
        // Round 4
        let r = c.degainer(k, Some(grenade()), false).map(|()| None);
        essayer(t, r);
        let options = OptionsZone {
            vehicules: vec![&mut moto],
            ..zone_simple()
        };
        match c.attaquer_zone(k, &[g], options) {
            Ok(r) => t.zone(&r),
            Err(e) => t.ligne(format!("refus : {e}")),
        }
        let r = c.degainer(roq, Some(grenade_iem()), false).map(|()| None);
        essayer(t, r);
        let options = OptionsZone {
            vehicules: vec![&mut av, &mut voiture],
            ..zone_simple()
        };
        match c.attaquer_zone(roq, &[d], options) {
            Ok(r) => t.zone(&r),
            Err(e) => t.ligne(format!("refus : {e}")),
        }
        let r = c
            .tirer_sur_vehicule(g, &mut moto, "carrosserie", "conducteur", n)
            .map(|r| Some(tirv(&r)));
        essayer(t, r);
        t.fin_de_round(&mut c);
        t.etats(&c, &[&voiture, &moto, &av]);
    }

    fn persistants(graine: i128, t: &mut Trace) {
        t.ligne(format!("=== persistants {graine}"));
        let mut roc = pnj("Roc", 20, 30, 45, None, None, "allies");
        roc.effets.push(EffetEnCours {
            persistant: true,
            ..EffetEnCours::nouveau("Malédiction", "entrave", -10, None)
        });
        let combattants = vec![
            pnj("Tank", 20, 30, 50, None, None, "allies"),
            pnj("Pyro", 60, 10, 55, Some(incendiaire()), None, "ennemis"),
            roc,
        ];
        let mut c = Combat::nouveau(Des::avec_graine(graine), combattants, en_tour_par_tour());
        for tour in 0..14 {
            let Some(a) = c.au_tour_de() else { break };
            t.ligne(format!("tour {} {}", c.round, c.combattants[a].nom()));
            if a == 1 && c.combattants[a].arme.is_some() {
                match c.attaquer_zone(a, &[0, 2], zone_simple()) {
                    Ok(r) => t.zone(&r),
                    Err(e) => t.ligne(format!("refus {} : {e}", c.combattants[a].nom())),
                }
            }
            if tour == 5 {
                c.rejoindre(pnj("Renfort", 40, 10, 70, None, None, "allies"))
                    .unwrap();
                let liste: Vec<String> = noms(&c).iter().map(|n| format!("'{n}'")).collect();
                t.ligne(format!("rejoint [{}]", liste.join(", ")));
            }
            t.fin_de_tour(&mut c);
        }
        t.etats(&c, &[]);
    }

    #[test]
    fn combats_a_graine_comme_le_python() {
        let mut t = Trace(Vec::new());
        for scenario in [melee, tir_sur_la_carte, zones, vehicules, persistants] {
            for graine in GRAINES {
                scenario(graine, &mut t);
            }
        }
        let attendu: Vec<&str> = REFERENCE.lines().collect();
        for (n, (obtenu, attendu)) in t.0.iter().zip(&attendu).enumerate() {
            assert_eq!(obtenu, attendu, "ligne {}", n + 1);
        }
        assert_eq!(t.0.len(), attendu.len());
    }
}
