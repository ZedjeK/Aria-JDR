//! Les armes et les armures : qualité, modifications et fabricants.
//!
//! Référence : REGLES.md 7.5. Chaque univers a sa propre armurerie : ce module ne définit que le format des fiches et
//! les vérifications communes. Les bonus d'un objet viennent de ses modifications (un viseur, un nouveau calibre, des
//! plaques de renfort…), dont le nombre dépend de sa qualité : usé, d'origine, personnalisé, unique.
//!
//! Le JSON des fiches est celui de la 0.3 : `_arme_vers_dict`, `_armure_vers_dict` (dans `univers.py`) et
//! `modification_vers_dict` pour l'écriture, leurs inverses `…_depuis_dict` pour la lecture. Les univers, la
//! bibliothèque et les sauvegardes de la 0.3 se relisent donc tels quels.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashSet};

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::des::{Formule, FormuleInvalide};

pub const CORPS_A_CORPS: &str = "Corps à corps";
pub const ARMES_A_DISTANCE: &str = "Armes à distance";

/// La portée d'une arme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Portee {
    #[serde(rename = "contact")]
    Contact,
    #[serde(rename = "courte")]
    Courte,
    #[serde(rename = "moyenne")]
    Moyenne,
    #[serde(rename = "longue")]
    Longue,
}

impl Portee {
    pub const TOUTES: [Portee; 4] = [Portee::Contact, Portee::Courte, Portee::Moyenne, Portee::Longue];

    pub fn valeur(self) -> &'static str {
        match self {
            Portee::Contact => "contact",
            Portee::Courte => "courte",
            Portee::Moyenne => "moyenne",
            Portee::Longue => "longue",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUTES.into_iter().find(|p| p.valeur() == valeur)
    }
}

/// Les propriétés d'une arme. Elles se rangent dans l'ordre de leur valeur, comme `sorted(p.value …)` en Python.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Propriete {
    #[serde(rename = "deux mains")]
    DeuxMains,
    #[serde(rename = "rafale")]
    Rafale,
    /// L'armure ne compte qu'à moitié.
    #[serde(rename = "perforante")]
    Perforante,
    #[serde(rename = "dissimulable")]
    Dissimulable,
    #[serde(rename = "lancer")]
    Lancer,
    #[serde(rename = "silencieuse")]
    Silencieuse,
    #[serde(rename = "encombrante")]
    Encombrante,
    /// Peut casser sur une maladresse.
    #[serde(rename = "fragile")]
    Fragile,
}

impl Propriete {
    pub const TOUTES: [Propriete; 8] = [
        Propriete::DeuxMains,
        Propriete::Rafale,
        Propriete::Perforante,
        Propriete::Dissimulable,
        Propriete::Lancer,
        Propriete::Silencieuse,
        Propriete::Encombrante,
        Propriete::Fragile,
    ];

    pub fn valeur(self) -> &'static str {
        match self {
            Propriete::DeuxMains => "deux mains",
            Propriete::Rafale => "rafale",
            Propriete::Perforante => "perforante",
            Propriete::Dissimulable => "dissimulable",
            Propriete::Lancer => "lancer",
            Propriete::Silencieuse => "silencieuse",
            Propriete::Encombrante => "encombrante",
            Propriete::Fragile => "fragile",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUTES.into_iter().find(|p| p.valeur() == valeur)
    }
}

impl Ord for Propriete {
    fn cmp(&self, autre: &Self) -> Ordering {
        self.valeur().cmp(autre.valeur())
    }
}

impl PartialOrd for Propriete {
    fn partial_cmp(&self, autre: &Self) -> Option<Ordering> {
        Some(self.cmp(autre))
    }
}

/// Le type d'action que coûte un rechargement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Recharge {
    #[serde(rename = "mineure")]
    Mineure,
    #[serde(rename = "simple")]
    Simple,
}

impl Recharge {
    pub const TOUTES: [Recharge; 2] = [Recharge::Mineure, Recharge::Simple];

    pub fn valeur(self) -> &'static str {
        match self {
            Recharge::Mineure => "mineure",
            Recharge::Simple => "simple",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUTES.into_iter().find(|r| r.valeur() == valeur)
    }
}

/// L'échelle de qualité (REGLES.md 7.5) : elle donne les emplacements de modification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Qualite {
    #[serde(rename = "usé")]
    Use,
    #[default]
    #[serde(rename = "d'origine")]
    Origine,
    #[serde(rename = "personnalisé")]
    Personnalise,
    #[serde(rename = "unique")]
    Unique,
    /// Écrit à la main pour la campagne, hors échelle.
    #[serde(rename = "légendaire")]
    Legendaire,
}

impl Qualite {
    pub const TOUTES: [Qualite; 5] = [
        Qualite::Use,
        Qualite::Origine,
        Qualite::Personnalise,
        Qualite::Unique,
        Qualite::Legendaire,
    ];

    pub fn valeur(self) -> &'static str {
        match self {
            Qualite::Use => "usé",
            Qualite::Origine => "d'origine",
            Qualite::Personnalise => "personnalisé",
            Qualite::Unique => "unique",
            Qualite::Legendaire => "légendaire",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUTES.into_iter().find(|q| q.valeur() == valeur)
    }

    /// Le nombre d'emplacements de modification ; aucun nombre pour un objet légendaire, hors échelle.
    pub fn emplacements(self) -> Option<usize> {
        match self {
            Qualite::Use => Some(0),
            Qualite::Origine => Some(1),
            Qualite::Personnalise => Some(2),
            Qualite::Unique => Some(3),
            Qualite::Legendaire => None,
        }
    }
}

// Les effets d'une modification (REGLES.md 7.5)
pub const PRECISION: &str = "précision";
pub const PUISSANCE: &str = "puissance";
pub const PROPRIETE: &str = "propriété";
pub const MUNITIONS: &str = "munitions";
pub const CONFORT: &str = "confort";
pub const UTILITAIRE: &str = "utilitaire";
pub const CHARGEUR_DOUBLE: &str = "chargeur doublé";
pub const RECHARGE_RAPIDE: &str = "recharge rapide";
pub const PLAFOND_JET: i32 = 10;
pub const PLAFOND_DEGATS: i32 = 2;
pub const PLAFOND_PROTECTION: i32 = 2;
pub const PLAFOND_PROPRIETES: usize = 1;
// Le défaut d'un objet usé
pub const DEFAUT_JET: &str = "−5 au jet";
pub const DEFAUT_FRAGILE: &str = "fragile";
pub const DEFAUT_PROTECTION: &str = "−1 de protection";
pub const DEFAUT_MALUS: &str = "malus de −10 en plus";
pub const DEFAUTS_ARME: [&str; 2] = [DEFAUT_JET, DEFAUT_FRAGILE];
pub const DEFAUTS_ARMURE: [&str; 2] = [DEFAUT_PROTECTION, DEFAUT_MALUS];

// --- Aides au JSON (les clés « vides » ne s'écrivent pas, comme en Python) ----------

fn texte_absent(texte: &Option<String>) -> bool {
    texte.as_deref().is_none_or(str::is_empty)
}

fn est_faux(valeur: &bool) -> bool {
    !*valeur
}

fn est_zero(valeur: &i32) -> bool {
    *valeur == 0
}

fn categorie_armures() -> String {
    "armures".to_string()
}

/// Une clé présente (même à `null`) donne `Some`, une clé absente `None` (avec `#[serde(default)]`).
fn presente<'de, D, T>(lecteur: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(lecteur).map(Some)
}

/// Une propriété inconnue (ou qui n'est pas un texte) se lit comme aucune propriété, comme en Python.
fn propriete_connue<'de, D>(lecteur: D) -> Result<Option<Propriete>, D::Error>
where
    D: Deserializer<'de>,
{
    let valeur = Option::<Value>::deserialize(lecteur)?;
    Ok(valeur
        .as_ref()
        .and_then(Value::as_str)
        .and_then(Propriete::depuis_valeur))
}

/// Un chargeur `null` ou vide (`{}`) se lit comme pas de chargeur (`if munitions` en Python).
fn munitions_lues<'de, D>(lecteur: D) -> Result<Option<Munitions>, D::Error>
where
    D: Deserializer<'de>,
{
    match Option::<Value>::deserialize(lecteur)? {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(champs)) if champs.is_empty() => Ok(None),
        Some(valeur) => Munitions::deserialize(valeur)
            .map(Some)
            .map_err(serde::de::Error::custom),
    }
}

// --- Les fiches -------------------------------------------------------------------

/// Une modification : un seul petit effet (REGLES.md 7.5).
///
/// En JSON (`modification_vers_dict`), seuls `nom` et `effet` s'écrivent toujours ; les autres clés seulement si elles
/// ne sont pas vides.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "ModificationLue")]
pub struct Modification {
    pub nom: String,
    /// Un des effets : [`PRECISION`], [`PUISSANCE`], [`PROPRIETE`], [`MUNITIONS`], [`CONFORT`], [`UTILITAIRE`].
    pub effet: String,
    #[serde(skip_serializing_if = "est_zero")]
    pub valeur: i32,
    /// Pour l'effet « propriété ».
    #[serde(skip_serializing_if = "Option::is_none")]
    pub propriete: Option<Propriete>,
    /// Pour un confort qui ne vaut que pour une compétence.
    #[serde(skip_serializing_if = "texte_absent")]
    pub competence: Option<String>,
    /// Pour l'effet « munitions » : [`CHARGEUR_DOUBLE`] ou [`RECHARGE_RAPIDE`].
    #[serde(skip_serializing_if = "texte_absent")]
    pub munitions: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Coupée par une IEM (REGLES.md 7.10).
    #[serde(skip_serializing_if = "est_faux")]
    pub electronique: bool,
}

/// Une modification telle que l'écrivent un univers ou la bibliothèque (`modification_depuis_dict`).
#[derive(Deserialize)]
struct ModificationLue {
    nom: String,
    effet: String,
    #[serde(default)]
    valeur: i32,
    #[serde(default, deserialize_with = "propriete_connue")]
    propriete: Option<Propriete>,
    #[serde(default)]
    competence: Option<String>,
    #[serde(default, deserialize_with = "presente")]
    munitions: Option<Option<String>>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    electronique: bool,
}

impl From<ModificationLue> for Modification {
    fn from(lue: ModificationLue) -> Self {
        let description = lue.description.unwrap_or_default();
        // Sans précision, une modification de munitions se devine à sa description.
        let munitions = match lue.munitions {
            Some(munitions) => munitions,
            None if lue.effet == MUNITIONS => Some(
                if description.contains("doubl") {
                    CHARGEUR_DOUBLE
                } else {
                    RECHARGE_RAPIDE
                }
                .to_string(),
            ),
            None => None,
        };
        Self {
            nom: lue.nom,
            effet: lue.effet,
            valeur: lue.valeur,
            propriete: lue.propriete,
            competence: lue.competence,
            munitions,
            description,
            electronique: lue.electronique,
        }
    }
}

impl Modification {
    /// Une modification sans propriété, compétence, munitions ni description, non électronique.
    pub fn nouvelle(nom: &str, effet: &str, valeur: i32) -> Self {
        Self {
            nom: nom.to_string(),
            effet: effet.to_string(),
            valeur,
            propriete: None,
            competence: None,
            munitions: None,
            description: String::new(),
            electronique: false,
        }
    }

    /// Relit une modification écrite en JSON (`modification_depuis_dict`).
    pub fn depuis_json(valeur: &Value) -> Result<Self, serde_json::Error> {
        Self::deserialize(valeur)
    }

    /// La modification en JSON (`modification_vers_dict`).
    pub fn vers_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// Un chargeur : sa capacité et le type d'action que coûte sa recharge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Munitions {
    pub capacite: i64,
    pub recharge: Recharge,
}

impl Munitions {
    /// Un chargeur de cette capacité.
    pub fn nouvelles(capacite: i64, recharge: Recharge) -> Self {
        Self { capacite, recharge }
    }
}

/// Ce que les modifications (et le défaut) apportent à une arme, tout compte fait.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BonusArme {
    pub jet: i32,
    pub degats: i32,
    pub proprietes: BTreeSet<Propriete>,
}

fn somme<'a>(modifications: impl IntoIterator<Item = &'a Modification>, effet: &str) -> i32 {
    modifications
        .into_iter()
        .filter(|m| m.effet == effet)
        .map(|m| m.valeur)
        .sum()
}

/// Une arme. Les champs suivent l'ordre des clés du JSON de la 0.3 (`_arme_vers_dict`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Arme {
    pub nom: String,
    /// [`CORPS_A_CORPS`] ou [`ARMES_A_DISTANCE`].
    pub competence: String,
    /// Formule de dés, par exemple « 2d6+2 » ; aucune (`null`) pour une grenade sans dégâts. `Some("")` et `None`
    /// valent tous deux « sans dégâts », mais restent distincts pour réécrire le JSON tel quel.
    pub degats: Option<String>,
    pub portee: Portee,
    /// Le chargeur d'origine ; aucun pour une arme de mêlée ou de lancer. Toujours écrit (`null` s'il manque).
    #[serde(default, deserialize_with = "munitions_lues")]
    pub munitions: Option<Munitions>,
    #[serde(default)]
    pub proprietes: BTreeSet<Propriete>,
    #[serde(default)]
    pub categorie: String,
    // Les armes de zone et les armes lourdes montées (REGLES.md 7.9 et 12.7)
    /// « petite », « moyenne » ou « grande ».
    #[serde(default, skip_serializing_if = "texte_absent")]
    pub zone: Option<String>,
    /// Brûlure, fumée, aveuglant, IEM.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub effets: BTreeSet<String>,
    /// Une grenade, une charge : elle se consomme.
    #[serde(default, skip_serializing_if = "est_faux")]
    pub usage_unique: bool,
    /// Une charge ou une mine se pose au contact.
    #[serde(default, skip_serializing_if = "est_faux")]
    pub posee: bool,
    /// Trop lourde pour un homme : seulement sur un véhicule ou un trépied.
    #[serde(default, skip_serializing_if = "est_faux")]
    pub montee: bool,
    #[serde(default, skip_serializing_if = "est_faux")]
    pub electronique: bool,
    /// Une étiquette (« .45 ACP ») : aucun effet sur les dégâts.
    #[serde(default, skip_serializing_if = "texte_absent")]
    pub calibre: Option<String>,
    #[serde(default)]
    pub qualite: Qualite,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifications: Vec<Modification>,
    #[serde(default, skip_serializing_if = "texte_absent")]
    pub fabricant: Option<String>,
    /// Le défaut d'une arme usée.
    #[serde(default, skip_serializing_if = "texte_absent")]
    pub defaut: Option<String>,
}

impl Arme {
    /// Une arme d'origine, sans munitions, propriété, modification ni rien d'autre : le reste se complète avec
    /// `Arme { munitions: …, ..Arme::nouvelle(…) }`.
    pub fn nouvelle(nom: &str, competence: &str, degats: &str, portee: Portee) -> Self {
        Self {
            nom: nom.to_string(),
            competence: competence.to_string(),
            degats: Some(degats.to_string()),
            portee,
            munitions: None,
            proprietes: BTreeSet::new(),
            categorie: String::new(),
            zone: None,
            effets: BTreeSet::new(),
            usage_unique: false,
            posee: false,
            montee: false,
            electronique: false,
            calibre: None,
            qualite: Qualite::Origine,
            modifications: Vec::new(),
            fabricant: None,
            defaut: None,
        }
    }

    /// Relit une arme écrite en JSON (`_arme_depuis_dict`) ; les clés inconnues sont ignorées.
    pub fn depuis_json(valeur: &Value) -> Result<Self, serde_json::Error> {
        Self::deserialize(valeur)
    }

    /// L'arme en JSON (`_arme_vers_dict`).
    pub fn vers_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// La formule de dégâts écrite sur la fiche ; vide pour une arme sans dégâts.
    pub fn degats_texte(&self) -> &str {
        self.degats.as_deref().unwrap_or("")
    }

    /// Vrai pour une arme de corps à corps.
    pub fn corps_a_corps(&self) -> bool {
        self.competence == CORPS_A_CORPS
    }

    /// Les bonus de l'arme, modifications électroniques comprises.
    pub fn bonus(&self) -> BonusArme {
        self.bonus_sans(false)
    }

    /// Les bonus de l'arme ; `electronique = true` les calcule sans les modifications électroniques, coupées par
    /// une IEM (REGLES.md 7.10).
    pub fn bonus_sans(&self, electronique: bool) -> BonusArme {
        let mods: Vec<&Modification> = self
            .modifications
            .iter()
            .filter(|m| !(electronique && m.electronique))
            .collect();
        let defaut = self.defaut.as_deref();
        let jet = somme(mods.iter().copied(), PRECISION) - if defaut == Some(DEFAUT_JET) { 5 } else { 0 };
        let mut proprietes: BTreeSet<Propriete> = mods
            .iter()
            .filter(|m| m.effet == PROPRIETE)
            .filter_map(|m| m.propriete)
            .collect();
        if defaut == Some(DEFAUT_FRAGILE) {
            proprietes.insert(Propriete::Fragile);
        }
        BonusArme {
            jet,
            degats: somme(mods.iter().copied(), PUISSANCE),
            proprietes,
        }
    }

    /// Le chargeur réel : un chargeur grande capacité double la capacité, un rechargeur rapide rend la recharge
    /// mineure.
    pub fn chargeur(&self) -> Option<Munitions> {
        let munitions = self.munitions?;
        let effets: HashSet<&str> = self
            .modifications
            .iter()
            .filter(|m| m.effet == MUNITIONS)
            .filter_map(|m| m.munitions.as_deref())
            .collect();
        let capacite = munitions.capacite * if effets.contains(CHARGEUR_DOUBLE) { 2 } else { 1 };
        let recharge = if effets.contains(RECHARGE_RAPIDE) {
            Recharge::Mineure
        } else {
            munitions.recharge
        };
        Some(Munitions { capacite, recharge })
    }

    /// Vrai si l'arme a cette propriété, de base ou grâce à une modification.
    pub fn a(&self, propriete: Propriete) -> bool {
        self.proprietes.contains(&propriete) || self.bonus().proprietes.contains(&propriete)
    }
}

/// Ce que les modifications (et le défaut) apportent à une armure.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BonusArmure {
    pub protection: i32,
    /// Points de malus retirés à chaque compétence pénalisée.
    pub malus_en_moins: i32,
    pub proprietes: BTreeSet<String>,
}

/// Une armure. Les champs suivent l'ordre des clés du JSON de la 0.3 (`_armure_vers_dict`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Armure {
    pub nom: String,
    /// Points de dégâts retirés à chaque coup reçu.
    pub protection: i32,
    /// Par exemple `{"Discrétion": -20}`.
    #[serde(default)]
    pub malus: IndexMap<String, i32>,
    #[serde(default)]
    pub proprietes: BTreeSet<String>,
    #[serde(default = "categorie_armures")]
    pub categorie: String,
    #[serde(default)]
    pub qualite: Qualite,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifications: Vec<Modification>,
    #[serde(default, skip_serializing_if = "texte_absent")]
    pub fabricant: Option<String>,
    /// Le défaut d'une armure usée.
    #[serde(default, skip_serializing_if = "texte_absent")]
    pub defaut: Option<String>,
}

impl Armure {
    /// Une armure d'origine, sans malus, propriété ni modification, de la catégorie « armures ».
    pub fn nouvelle(nom: &str, protection: i32) -> Self {
        Self {
            nom: nom.to_string(),
            protection,
            malus: IndexMap::new(),
            proprietes: BTreeSet::new(),
            categorie: categorie_armures(),
            qualite: Qualite::Origine,
            modifications: Vec::new(),
            fabricant: None,
            defaut: None,
        }
    }

    /// Relit une armure écrite en JSON (`_armure_depuis_dict`) ; les clés inconnues sont ignorées.
    pub fn depuis_json(valeur: &Value) -> Result<Self, serde_json::Error> {
        Self::deserialize(valeur)
    }

    /// L'armure en JSON (`_armure_vers_dict`).
    pub fn vers_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// Les bonus de l'armure : protection des modifications (moins le défaut) et confort général.
    pub fn bonus(&self) -> BonusArmure {
        let protection = somme(&self.modifications, PUISSANCE)
            - if self.defaut.as_deref() == Some(DEFAUT_PROTECTION) {
                1
            } else {
                0
            };
        let confort = self
            .modifications
            .iter()
            .filter(|m| m.effet == CONFORT && m.competence.is_none())
            .map(|m| m.valeur)
            .sum();
        BonusArmure {
            protection,
            malus_en_moins: confort,
            proprietes: BTreeSet::new(),
        }
    }

    /// La protection avec les modifications ; un défaut ne la fait jamais tomber sous 1.
    pub fn protection_totale(&self) -> i32 {
        let plancher = if self.protection != 0 { 1 } else { 0 };
        plancher.max(self.protection + self.bonus().protection)
    }

    /// Le malus que l'armure impose à une compétence (0 ou un nombre négatif). Le confort en retire, sans jamais en
    /// faire un bonus ; le défaut d'une armure usée en ajoute.
    pub fn malus_pour(&self, competence: &str) -> i32 {
        let mut malus = self.malus.get(competence).copied().unwrap_or(0);
        if self.defaut.as_deref() == Some(DEFAUT_MALUS)
            && (malus < 0 || (self.malus.is_empty() && competence == "Discrétion"))
        {
            malus -= 10;
        }
        if malus >= 0 {
            return 0;
        }
        let confort: i32 = self
            .modifications
            .iter()
            .filter(|m| m.effet == CONFORT && m.competence.as_deref().is_none_or(|c| c == competence))
            .map(|m| m.valeur)
            .sum();
        0.min(malus + confort)
    }
}

/// Le bonus de Force aux dégâts au corps à corps (REGLES.md 7.5), sous forme de formule.
pub fn bonus_force(force: i32) -> Option<&'static str> {
    if force <= 40 {
        Some("-1")
    } else if force <= 60 {
        None
    } else if force <= 75 {
        Some("1d4")
    } else {
        Some("1d6")
    }
}

/// La formule complète des dégâts : arme, modifications, et bonus de Force au corps à corps.
pub fn formule_degats(arme: &Arme, force: Option<i32>) -> Result<Formule, FormuleInvalide> {
    let mut texte = arme.degats_texte().to_string();
    let mut ajouter = |morceau: &str| {
        if !morceau.starts_with('-') {
            texte.push('+');
        }
        texte.push_str(morceau);
    };
    let degats = arme.bonus().degats;
    if degats != 0 {
        ajouter(&degats.to_string());
    }
    if arme.corps_a_corps()
        && let Some(bonus) = force.and_then(bonus_force)
    {
        ajouter(bonus);
    }
    Formule::lire(&texte)
}

// --- Vérifications -----------------------------------------------------------------

// Bornes de l'armurerie (REGLES.md 7.5), avant les modifications ; un objet légendaire y échappe
/// Moyenne minimale des dégâts (1d4).
pub const MOYENNE_MIN: f64 = 2.5;
/// Moyenne maximale des dégâts (2d6+2).
pub const MOYENNE_MAX: f64 = 9.0;
pub const MAXIMUM_DEGATS: i64 = 14;
/// Au-delà de 1d10, il faut deux mains.
pub const MOYENNE_UNE_MAIN: f64 = 5.5;
/// De 2d6 à 4d6 : moyenne mini, moyenne maxi, maximum (REGLES.md 7.9).
pub const BORNES_ZONE: (f64, f64, i64) = (7.0, 14.0, 24);
/// Jusqu'à 3d6 (REGLES.md 12.7).
pub const BORNES_MONTEE: (f64, f64, i64) = (2.5, 10.5, 18);
pub const ZONES: [&str; 3] = ["petite", "moyenne", "grande"];
pub const EFFETS_DE_ZONE: [&str; 4] = ["brûlure", "fumée", "aveuglant", "IEM"];
pub const PROTECTION_MAX: i32 = 4;
/// Dès 3 de protection, au moins un malus de −10.
pub const PROTECTION_LOURDE: i32 = 3;
pub const MALUS_LOURD: i32 = -10;
pub const EFFETS_ARME: [&str; 5] = [PRECISION, PUISSANCE, PROPRIETE, MUNITIONS, UTILITAIRE];
pub const EFFETS_ARMURE: [&str; 3] = [PUISSANCE, CONFORT, UTILITAIRE];

/// La moyenne d'une formule, (minimum + maximum) / 2, comme en Python.
fn moyenne(formule: &Formule) -> f64 {
    // Les extrêmes d'une formule de dégâts restent petits : la conversion en f64 est exacte.
    (formule.minimum() + formule.maximum()) as f64 / 2.0
}

/// Ce que les armes et les armures ont en commun pour la vérification de leur qualité.
struct Qualifie<'a> {
    qualite: Qualite,
    defaut: Option<&'a str>,
    modifications: &'a [Modification],
}

/// Qualité, défaut, emplacements et plafond des modifications (REGLES.md 7.5).
fn verifier_qualite(
    objet: Qualifie<'_>,
    generee: bool,
    effets_permis: &[&str],
    defauts: &[&str],
    plafond_puissance: i32,
) -> Vec<String> {
    if objet.qualite == Qualite::Legendaire {
        return if generee {
            vec![
                "Un objet légendaire s'écrit à la main pour la campagne : il ne peut pas être généré."
                    .to_string(),
            ]
        } else {
            Vec::new()
        };
    }
    let mut erreurs = Vec::new();
    let mods = objet.modifications;
    if objet.qualite == Qualite::Use {
        if !objet.defaut.is_some_and(|d| defauts.contains(&d)) {
            erreurs.push(format!(
                "Un objet usé a un défaut, parmi : {}.",
                defauts.join(", ")
            ));
        }
    } else if objet.defaut.is_some() {
        erreurs.push("Seul un objet usé a un défaut.".to_string());
    }
    if let Some(emplacements) = objet.qualite.emplacements()
        && mods.len() > emplacements
    {
        erreurs.push(format!(
            "Un objet {} a {} emplacement(s) de modification, pas {}.",
            objet.qualite.valeur(),
            emplacements,
            mods.len()
        ));
    }
    let noms: HashSet<&str> = mods.iter().map(|m| m.nom.as_str()).collect();
    if noms.len() != mods.len() {
        erreurs.push("Une modification ne se pose qu'une fois par objet.".to_string());
    }
    for m in mods {
        if !effets_permis.contains(&m.effet.as_str()) {
            erreurs.push(format!(
                "« {} » : l'effet « {} » ne va pas sur cet objet.",
                m.nom, m.effet
            ));
        }
        if ((m.effet == PRECISION || m.effet == CONFORT) && m.valeur != 5)
            || (m.effet == PUISSANCE && m.valeur != 1)
        {
            erreurs.push(format!(
                "« {} » : une modification vaut +5 (précision, confort) ou +1 (puissance).",
                m.nom
            ));
        }
    }
    if somme(mods, PRECISION) > PLAFOND_JET {
        erreurs.push(format!("Plafond : +{PLAFOND_JET} au jet au plus."));
    }
    if somme(mods, PUISSANCE) > plafond_puissance {
        erreurs.push(format!("Plafond : +{plafond_puissance} au plus."));
    }
    if mods.iter().filter(|m| m.effet == PROPRIETE).count() > PLAFOND_PROPRIETES {
        erreurs.push("Plafond : une seule propriété ajoutée.".to_string());
    }
    erreurs
}

fn verifier_degats(arme: &Arme, degats: &Formule) -> Vec<String> {
    let moyenne = moyenne(degats);
    let mut erreurs = Vec::new();
    if !(MOYENNE_MIN..=MOYENNE_MAX).contains(&moyenne) || degats.maximum() > MAXIMUM_DEGATS {
        erreurs.push(format!(
            "Les dégâts vont de 1d4 à 2d6+2 (moyenne de {MOYENNE_MIN} à {MOYENNE_MAX}, {MAXIMUM_DEGATS} au plus), \
             pas {degats}."
        ));
    }
    if moyenne > MOYENNE_UNE_MAIN && !arme.a(Propriete::DeuxMains) {
        erreurs.push(format!(
            "Au-delà de 1d10, une arme se tient à deux mains : {degats} sans « deux mains »."
        ));
    }
    erreurs
}

/// Liste les problèmes d'une fiche d'arme (vide si elle est valide).
///
/// `generee` : vrai si l'arme vient du LLM et pas d'un humain (les légendaires sont alors refusées).
pub fn verifier_arme(arme: &Arme, generee: bool) -> Vec<String> {
    let mut erreurs = Vec::new();
    if arme.nom.trim().is_empty() {
        erreurs.push("L'arme n'a pas de nom.".to_string());
    }
    if arme.competence != CORPS_A_CORPS && arme.competence != ARMES_A_DISTANCE {
        erreurs.push(format!("Compétence d'arme inconnue : « {} ».", arme.competence));
    }
    if let Some(zone) = &arme.zone
        && !ZONES.contains(&zone.as_str())
    {
        erreurs.push(format!("Zone inconnue : « {zone} »."));
    }
    for effet in &arme.effets {
        if !EFFETS_DE_ZONE.contains(&effet.as_str()) {
            erreurs.push(format!("Effet de zone inconnu : « {effet} »."));
        }
    }
    let de_zone = !texte_absent(&arme.zone);
    if arme.degats_texte().is_empty() {
        // Une grenade fumigène, flash ou IEM : un effet sans dégâts
        if !(de_zone && !arme.effets.is_empty()) {
            erreurs.push("Ni dégâts ni effet de zone.".to_string());
        }
    } else {
        match Formule::lire(arme.degats_texte()) {
            Err(erreur) => erreurs.push(erreur.to_string()),
            Ok(degats) => {
                if de_zone || arme.montee {
                    let (bas, haut, maximum) = if de_zone { BORNES_ZONE } else { BORNES_MONTEE };
                    let moyenne = moyenne(&degats);
                    if !(bas..=haut).contains(&moyenne) || degats.maximum() > maximum {
                        let genre = if de_zone { "de zone" } else { "montée" };
                        erreurs.push(format!("Dégâts {degats} hors des bornes d'une arme {genre}."));
                    }
                } else if arme.qualite != Qualite::Legendaire {
                    erreurs.extend(verifier_degats(arme, &degats));
                }
            }
        }
    }
    if arme.corps_a_corps() {
        if arme.portee != Portee::Contact {
            erreurs.push("Une arme de corps à corps a une portée « contact ».".to_string());
        }
        if arme.munitions.is_some() {
            erreurs.push("Une arme de corps à corps n'a pas de munitions.".to_string());
        }
        if arme.modifications.iter().any(|m| m.effet == MUNITIONS) {
            erreurs.push("Une arme de corps à corps n'a pas de modification de munitions.".to_string());
        }
    } else if arme.competence == ARMES_A_DISTANCE {
        if arme.munitions.is_none() && !(arme.a(Propriete::Lancer) || arme.usage_unique || arme.montee) {
            erreurs.push("Une arme à distance a des munitions, sauf si elle se lance.".to_string());
        }
        if arme.munitions.is_some_and(|m| m.capacite < 1) {
            erreurs.push("La capacité en munitions doit être d'au moins 1.".to_string());
        }
    }
    for m in &arme.modifications {
        if m.effet == PROPRIETE
            && m.propriete == Some(Propriete::Dissimulable)
            && arme.proprietes.contains(&Propriete::DeuxMains)
        {
            erreurs.push(format!(
                "« {} » : une arme à deux mains ne devient pas dissimulable.",
                m.nom
            ));
        }
    }
    let objet = Qualifie {
        qualite: arme.qualite,
        defaut: arme.defaut.as_deref(),
        modifications: &arme.modifications,
    };
    erreurs.extend(verifier_qualite(
        objet,
        generee,
        &EFFETS_ARME,
        &DEFAUTS_ARME,
        PLAFOND_DEGATS,
    ));
    erreurs
}

/// Liste les problèmes d'une fiche d'armure (vide si elle est valide).
///
/// `generee` : vrai si l'armure vient du LLM et pas d'un humain (les légendaires sont alors refusées).
pub fn verifier_armure(armure: &Armure, generee: bool) -> Vec<String> {
    let mut erreurs = Vec::new();
    if armure.nom.trim().is_empty() {
        erreurs.push("L'armure n'a pas de nom.".to_string());
    }
    if armure.protection < 0 {
        erreurs.push("La protection ne peut pas être négative.".to_string());
    }
    if armure.malus.values().any(|valeur| *valeur > 0) {
        erreurs.push("Un malus d'armure est négatif (par exemple −20).".to_string());
    }
    if armure.qualite != Qualite::Legendaire {
        if armure.protection == 0 || armure.protection > PROTECTION_MAX {
            erreurs.push(format!(
                "La protection va de 1 à {PROTECTION_MAX}, pas {}.",
                armure.protection
            ));
        }
        let pire = armure.malus.values().copied().min().unwrap_or(0);
        if armure.protection >= PROTECTION_LOURDE && pire > MALUS_LOURD {
            erreurs.push(format!(
                "Dès {PROTECTION_LOURDE} de protection, l'armure a au moins un malus de {MALUS_LOURD}."
            ));
        }
    }
    let objet = Qualifie {
        qualite: armure.qualite,
        defaut: armure.defaut.as_deref(),
        modifications: &armure.modifications,
    };
    erreurs.extend(verifier_qualite(
        objet,
        generee,
        &EFFETS_ARMURE,
        &DEFAUTS_ARMURE,
        PLAFOND_PROTECTION,
    ));
    erreurs
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::ressources;

    fn viseur() -> Modification {
        Modification::nouvelle("Viseur holographique", PRECISION, 5)
    }
    fn laser() -> Modification {
        Modification::nouvelle("Pointeur laser", PRECISION, 5)
    }
    fn calibre() -> Modification {
        Modification::nouvelle("Nouveau calibre", PUISSANCE, 1)
    }
    fn avec_propriete(nom: &str, propriete: Propriete) -> Modification {
        Modification {
            propriete: Some(propriete),
            ..Modification::nouvelle(nom, PROPRIETE, 0)
        }
    }
    fn silencieux() -> Modification {
        avec_propriete("Silencieux", Propriete::Silencieuse)
    }
    fn perforantes() -> Modification {
        avec_propriete("Munitions perforantes", Propriete::Perforante)
    }
    fn de_munitions(nom: &str, effet: &str) -> Modification {
        Modification {
            munitions: Some(effet.to_string()),
            ..Modification::nouvelle(nom, MUNITIONS, 0)
        }
    }
    fn chargeur() -> Modification {
        de_munitions("Chargeur grande capacité", CHARGEUR_DOUBLE)
    }
    fn rechargeur() -> Modification {
        de_munitions("Rechargeur rapide", RECHARGE_RAPIDE)
    }
    fn plaques() -> Modification {
        Modification::nouvelle("Plaques de renfort", PUISSANCE, 1)
    }
    fn doublure() -> Modification {
        Modification::nouvelle("Doublure souple", CONFORT, 5)
    }
    fn furtif() -> Modification {
        Modification {
            competence: Some("Discrétion".to_string()),
            ..Modification::nouvelle("Revêtement furtif", CONFORT, 5)
        }
    }

    fn proprietes(liste: &[Propriete]) -> BTreeSet<Propriete> {
        liste.iter().copied().collect()
    }

    fn malus(liste: &[(&str, i32)]) -> IndexMap<String, i32> {
        liste.iter().map(|(c, v)| (c.to_string(), *v)).collect()
    }

    fn epee() -> Arme {
        Arme::nouvelle("Épée longue", CORPS_A_CORPS, "1d8", Portee::Contact)
    }

    fn arc_elfique() -> Arme {
        Arme {
            munitions: Some(Munitions::nouvelles(20, Recharge::Mineure)),
            proprietes: proprietes(&[Propriete::DeuxMains, Propriete::Silencieuse]),
            qualite: Qualite::Personnalise,
            modifications: vec![
                Modification::nouvelle("Corde de maître", PRECISION, 5),
                Modification::nouvelle("Flèches équilibrées", PRECISION, 5),
            ],
            ..Arme::nouvelle("Arc long elfique", ARMES_A_DISTANCE, "1d8", Portee::Longue)
        }
    }

    fn pistolet_arasaka() -> Arme {
        Arme {
            munitions: Some(Munitions::nouvelles(8, Recharge::Simple)),
            proprietes: proprietes(&[Propriete::Dissimulable]),
            qualite: Qualite::Personnalise,
            modifications: vec![rechargeur(), calibre()],
            fabricant: Some("Arasaka".to_string()),
            ..Arme::nouvelle("Pistolet lourd Arasaka", ARMES_A_DISTANCE, "1d10", Portee::Courte)
        }
    }

    fn harnois() -> Armure {
        Armure {
            malus: malus(&[("Discrétion", -20), ("Athlétisme", -20), ("Esquive", -20)]),
            ..Armure::nouvelle("Harnois de plates", 4)
        }
    }

    fn contient(erreurs: &[String], morceau: &str) -> bool {
        erreurs.iter().any(|e| e.contains(morceau))
    }

    fn texte_degats(arme: &Arme, force: Option<i32>) -> String {
        formule_degats(arme, force).unwrap().to_string()
    }

    #[test]
    fn les_exemples_des_regles_sont_valides() {
        assert!(verifier_arme(&epee(), false).is_empty());
        assert!(verifier_arme(&arc_elfique(), false).is_empty());
        assert!(verifier_arme(&pistolet_arasaka(), false).is_empty());
        assert!(verifier_armure(&harnois(), false).is_empty());
    }

    #[test]
    fn le_bonus_de_force() {
        let cas = [
            (20, Some("-1")),
            (40, Some("-1")),
            (41, None),
            (60, None),
            (61, Some("1d4")),
            (75, Some("1d4")),
            (76, Some("1d6")),
            (90, Some("1d6")),
        ];
        for (force, attendu) in cas {
            assert_eq!(bonus_force(force), attendu, "force {force}");
        }
    }

    #[test]
    fn la_formule_de_degats_au_corps_a_corps() {
        assert_eq!(texte_degats(&epee(), Some(70)), "1d8+1d4");
        assert_eq!(texte_degats(&epee(), Some(30)), "1d8-1");
        assert_eq!(texte_degats(&epee(), Some(50)), "1d8");
        assert_eq!(texte_degats(&epee(), None), "1d8");
    }

    #[test]
    fn pas_de_bonus_de_force_a_distance() {
        // Seulement le nouveau calibre
        assert_eq!(texte_degats(&pistolet_arasaka(), Some(90)), "1d10+1");
    }

    #[test]
    fn les_modifications_font_les_bonus() {
        assert_eq!(arc_elfique().bonus().jet, 10);
        assert_eq!(pistolet_arasaka().bonus().degats, 1);
        let arme = Arme {
            munitions: Some(Munitions::nouvelles(10, Recharge::Simple)),
            qualite: Qualite::Origine,
            modifications: vec![silencieux()],
            ..Arme::nouvelle("Pistolet", ARMES_A_DISTANCE, "1d8", Portee::Courte)
        };
        assert!(arme.a(Propriete::Silencieuse) && !arme.a(Propriete::Fragile));
    }

    #[test]
    fn les_modifications_de_munitions() {
        let arme = Arme {
            munitions: Some(Munitions::nouvelles(6, Recharge::Simple)),
            proprietes: proprietes(&[Propriete::DeuxMains]),
            qualite: Qualite::Personnalise,
            modifications: vec![chargeur(), rechargeur()],
            ..Arme::nouvelle("Fusil", ARMES_A_DISTANCE, "2d6", Portee::Longue)
        };
        assert_eq!(arme.chargeur(), Some(Munitions::nouvelles(12, Recharge::Mineure)));
        // Le chargeur d'origine ne change pas
        assert_eq!(arme.munitions, Some(Munitions::nouvelles(6, Recharge::Simple)));
    }

    #[test]
    fn la_coherence_du_corps_a_corps() {
        let arme = Arme {
            munitions: Some(Munitions::nouvelles(6, Recharge::Simple)),
            ..Arme::nouvelle("Épée à munitions", CORPS_A_CORPS, "1d8", Portee::Longue)
        };
        let erreurs = verifier_arme(&arme, false);
        assert!(contient(&erreurs, "portée « contact »"));
        assert!(contient(&erreurs, "n'a pas de munitions"));
    }

    #[test]
    fn une_arme_a_distance_sans_munitions() {
        let sans = Arme {
            proprietes: proprietes(&[Propriete::DeuxMains]),
            ..Arme::nouvelle("Fusil vide", ARMES_A_DISTANCE, "2d6+2", Portee::Longue)
        };
        assert!(contient(&verifier_arme(&sans, false), "a des munitions"));
        let javelot = Arme {
            proprietes: proprietes(&[Propriete::Lancer]),
            ..Arme::nouvelle("Javelot", ARMES_A_DISTANCE, "1d8", Portee::Courte)
        };
        assert!(verifier_arme(&javelot, false).is_empty());
    }

    #[test]
    fn une_formule_et_une_competence_invalides() {
        let erreurs = verifier_arme(&Arme::nouvelle("Bâton", "Magie", "4d", Portee::Contact), false);
        assert!(contient(&erreurs, "Compétence d'arme inconnue"));
        assert!(contient(&erreurs, "Formule de dés invalide"));
    }

    fn pistolet(qualite: Qualite, modifications: Vec<Modification>, defaut: Option<&str>) -> Arme {
        Arme {
            munitions: Some(Munitions::nouvelles(10, Recharge::Simple)),
            qualite,
            modifications,
            defaut: defaut.map(str::to_string),
            ..Arme::nouvelle("Pistolet", ARMES_A_DISTANCE, "1d8", Portee::Courte)
        }
    }

    #[test]
    fn la_qualite_et_les_emplacements() {
        let cas = [
            (pistolet(Qualite::Origine, vec![], None), None),
            (pistolet(Qualite::Origine, vec![viseur()], None), None),
            (
                pistolet(Qualite::Origine, vec![viseur(), laser()], None),
                Some("1 emplacement"),
            ),
            (
                pistolet(Qualite::Personnalise, vec![viseur(), laser()], None),
                None,
            ),
            (
                pistolet(Qualite::Personnalise, vec![viseur(), viseur()], None),
                Some("une fois par objet"),
            ),
            (
                pistolet(Qualite::Unique, vec![viseur(), laser(), calibre()], None),
                None,
            ),
            (
                pistolet(Qualite::Unique, vec![silencieux(), perforantes()], None),
                Some("une seule propriété"),
            ),
            (pistolet(Qualite::Use, vec![], Some(DEFAUT_JET)), None),
            (pistolet(Qualite::Use, vec![], None), Some("défaut")),
            (
                pistolet(Qualite::Use, vec![viseur()], Some(DEFAUT_JET)),
                Some("0 emplacement"),
            ),
            (
                pistolet(Qualite::Origine, vec![], Some(DEFAUT_JET)),
                Some("Seul un objet usé"),
            ),
            (
                pistolet(Qualite::Origine, vec![doublure()], None),
                Some("ne va pas"),
            ),
        ];
        for (arme, erreur) in cas {
            let erreurs = verifier_arme(&arme, false);
            match erreur {
                None => assert!(erreurs.is_empty(), "{erreurs:?}"),
                Some(morceau) => assert!(contient(&erreurs, morceau), "{morceau} : {erreurs:?}"),
            }
        }
    }

    #[test]
    fn le_defaut_d_une_arme_usee() {
        assert_eq!(pistolet(Qualite::Use, vec![], Some(DEFAUT_JET)).bonus().jet, -5);
        assert!(pistolet(Qualite::Use, vec![], Some(DEFAUT_FRAGILE)).a(Propriete::Fragile));
    }

    #[test]
    fn pas_de_canon_raccourci_sur_une_arme_a_deux_mains() {
        let raccourci = avec_propriete("Canon raccourci", Propriete::Dissimulable);
        let fusil = Arme {
            munitions: Some(Munitions::nouvelles(6, Recharge::Simple)),
            proprietes: proprietes(&[Propriete::DeuxMains]),
            modifications: vec![raccourci],
            ..Arme::nouvelle("Fusil", ARMES_A_DISTANCE, "2d6", Portee::Longue)
        };
        assert!(contient(&verifier_arme(&fusil, false), "deux mains"));
    }

    #[test]
    fn un_legendaire_n_est_jamais_genere() {
        let arme = Arme {
            qualite: Qualite::Legendaire,
            ..Arme::nouvelle("Épée du destin", CORPS_A_CORPS, "4d20", Portee::Contact)
        };
        assert!(verifier_arme(&arme, false).is_empty());
        assert!(contient(&verifier_arme(&arme, true), "légendaire"));
    }

    #[test]
    fn l_armure_et_ses_malus() {
        assert_eq!(harnois().protection_totale(), 4);
        assert_eq!(harnois().malus_pour("Discrétion"), -20);
        assert_eq!(harnois().malus_pour("Perception"), 0);
    }

    #[test]
    fn les_modifications_d_armure() {
        let gilet = Armure {
            malus: malus(&[("Discrétion", -10)]),
            qualite: Qualite::Personnalise,
            modifications: vec![plaques(), doublure()],
            ..Armure::nouvelle("Gilet balistique", 3)
        };
        assert!(verifier_armure(&gilet, false).is_empty());
        assert_eq!(gilet.protection_totale(), 4);
        assert_eq!(gilet.malus_pour("Discrétion"), -5);
        let confortable = Armure {
            malus: malus(&[("Discrétion", -10)]),
            qualite: Qualite::Personnalise,
            modifications: vec![doublure(), furtif()],
            ..Armure::nouvelle("Gilet", 3)
        };
        // Le malus ne devient jamais un bonus
        assert_eq!(confortable.malus_pour("Discrétion"), 0);
        let tactique = Armure {
            malus: malus(&[("Discrétion", -20), ("Athlétisme", -10)]),
            modifications: vec![furtif()],
            ..Armure::nouvelle("Armure tactique", 4)
        };
        assert_eq!(tactique.malus_pour("Discrétion"), -15);
        assert_eq!(tactique.malus_pour("Athlétisme"), -10);
    }

    #[test]
    fn le_defaut_d_une_armure_usee() {
        let veste = Armure {
            qualite: Qualite::Use,
            defaut: Some(DEFAUT_PROTECTION.to_string()),
            ..Armure::nouvelle("Veste", 1)
        };
        // Jamais en dessous de 1
        assert_eq!(veste.protection_totale(), 1);
        let gilet = Armure {
            malus: malus(&[("Discrétion", -10)]),
            qualite: Qualite::Use,
            defaut: Some(DEFAUT_MALUS.to_string()),
            ..Armure::nouvelle("Gilet", 3)
        };
        assert_eq!(gilet.malus_pour("Discrétion"), -20);
    }

    #[test]
    fn une_armure_invalide() {
        let armure = Armure {
            malus: malus(&[("Discrétion", 20)]),
            qualite: Qualite::Origine,
            modifications: vec![plaques(), plaques()],
            ..Armure::nouvelle("Armure absurde", -1)
        };
        let erreurs = verifier_armure(&armure, false);
        assert!(contient(&erreurs, "protection ne peut pas être négative"));
        assert!(contient(&erreurs, "malus d'armure est négatif"));
        assert!(contient(&erreurs, "1 emplacement"));
    }

    #[test]
    fn les_bornes_des_degats() {
        let deux_mains = &[Propriete::DeuxMains][..];
        let cas: [(&str, &[Propriete], Option<&str>); 8] = [
            ("1d4", &[], None),
            ("1d10", &[], None),
            ("1d12", deux_mains, None),
            ("2d6+2", deux_mains, None),
            ("1d12", &[], Some("deux mains")),
            ("1d3", &[], Some("de 1d4 à 2d6+2")),
            ("3d6", deux_mains, Some("de 1d4 à 2d6+2")), // moyenne 10,5
            ("2d8", deux_mains, Some("de 1d4 à 2d6+2")), // moyenne 9, mais 16 au plus
        ];
        for (degats, liste, erreur) in cas {
            let arme = Arme {
                proprietes: proprietes(liste),
                ..Arme::nouvelle("Arme test", CORPS_A_CORPS, degats, Portee::Contact)
            };
            let erreurs = verifier_arme(&arme, false);
            match erreur {
                None => assert!(erreurs.is_empty(), "{degats} : {erreurs:?}"),
                Some(morceau) => assert!(contient(&erreurs, morceau), "{degats} : {erreurs:?}"),
            }
        }
    }

    #[test]
    fn les_bornes_de_la_protection() {
        assert!(verifier_armure(&Armure::nouvelle("Veste", 1), false).is_empty());
        assert!(contient(
            &verifier_armure(&Armure::nouvelle("Gilet sans gêne", 3), false),
            "au moins un malus"
        ));
        let exosquelette = Armure {
            malus: malus(&[("Esquive", -20)]),
            ..Armure::nouvelle("Exosquelette", 5)
        };
        assert!(contient(&verifier_armure(&exosquelette, false), "de 1 à 4"));
        assert!(contient(
            &verifier_armure(&Armure::nouvelle("Rien du tout", 0), false),
            "de 1 à 4"
        ));
        // Le légendaire s'écrit à la main : il échappe aux bornes
        let egide = Armure {
            qualite: Qualite::Legendaire,
            ..Armure::nouvelle("Égide divine", 8)
        };
        assert!(verifier_armure(&egide, false).is_empty());
    }

    // --- Au-delà des tests Python : messages exacts et JSON, relevés avec la 0.3 -------

    #[test]
    fn les_messages_sont_ceux_de_la_0_3() {
        let absurde = Arme {
            munitions: Some(Munitions::nouvelles(0, Recharge::Simple)),
            zone: Some("énorme".to_string()),
            effets: ["feu".to_string()].into(),
            ..Arme::nouvelle("", "Magie", "3d6", Portee::Longue)
        };
        assert_eq!(
            verifier_arme(&absurde, false),
            [
                "L'arme n'a pas de nom.",
                "Compétence d'arme inconnue : « Magie ».",
                "Zone inconnue : « énorme ».",
                "Effet de zone inconnu : « feu ».",
            ]
        );
        let canon = Arme {
            montee: true,
            ..Arme::nouvelle("Canon", ARMES_A_DISTANCE, "4d6", Portee::Longue)
        };
        assert_eq!(
            verifier_arme(&canon, false),
            ["Dégâts 4d6 hors des bornes d'une arme montée."]
        );
        let bombe = Arme {
            zone: Some("grande".to_string()),
            usage_unique: true,
            ..Arme::nouvelle("Bombe", ARMES_A_DISTANCE, "1d4", Portee::Longue)
        };
        assert_eq!(
            verifier_arme(&bombe, false),
            ["Dégâts 1d4 hors des bornes d'une arme de zone."]
        );
        let gilet = Armure {
            malus: malus(&[("Discrétion", -10)]),
            qualite: Qualite::Use,
            ..Armure::nouvelle("Gilet", 3)
        };
        assert_eq!(
            verifier_armure(&gilet, false),
            ["Un objet usé a un défaut, parmi : −1 de protection, malus de −10 en plus."]
        );
        let trop = pistolet(
            Qualite::Unique,
            vec![
                calibre(),
                Modification::nouvelle("Calibre 2", PUISSANCE, 2),
                Modification::nouvelle("Viseur", PRECISION, 15),
            ],
            None,
        );
        assert_eq!(
            verifier_arme(&trop, false),
            [
                "« Calibre 2 » : une modification vaut +5 (précision, confort) ou +1 (puissance).",
                "« Viseur » : une modification vaut +5 (précision, confort) ou +1 (puissance).",
                "Plafond : +10 au jet au plus.",
                "Plafond : +2 au plus.",
            ]
        );
        let lourde = Arme::nouvelle("Masse", CORPS_A_CORPS, "3d6", Portee::Contact);
        assert_eq!(
            verifier_arme(&lourde, false),
            [
                "Les dégâts vont de 1d4 à 2d6+2 (moyenne de 2.5 à 9, 14 au plus), pas 3d6.",
                "Au-delà de 1d10, une arme se tient à deux mains : 3d6 sans « deux mains ».",
            ]
        );
    }

    #[test]
    fn le_json_d_une_arme_est_celui_de_la_0_3() {
        let arme = Arme {
            proprietes: proprietes(&[Propriete::Dissimulable, Propriete::Rafale, Propriete::DeuxMains]),
            ..pistolet_arasaka()
        };
        let attendu = json!({"nom": "Pistolet lourd Arasaka", "competence": "Armes à distance", "degats": "1d10",
            "portee": "courte", "munitions": {"capacite": 8, "recharge": "simple"},
            "proprietes": ["deux mains", "dissimulable", "rafale"], "categorie": "", "qualite": "personnalisé",
            "modifications": [{"nom": "Rechargeur rapide", "effet": "munitions", "munitions": "recharge rapide"},
                              {"nom": "Nouveau calibre", "effet": "puissance", "valeur": 1}],
            "fabricant": "Arasaka"});
        assert_eq!(
            serde_json::to_string(&arme.vers_json()).unwrap(),
            attendu.to_string()
        );
        assert_eq!(Arme::depuis_json(&attendu).unwrap(), arme);

        let grenade = Arme {
            zone: Some("petite".to_string()),
            effets: ["fumée".to_string(), "IEM".to_string()].into(),
            usage_unique: true,
            qualite: Qualite::Use,
            defaut: Some(DEFAUT_JET.to_string()),
            calibre: Some(String::new()),
            ..Arme::nouvelle("Grenade", ARMES_A_DISTANCE, "", Portee::Courte)
        };
        let attendu = json!({"nom": "Grenade", "competence": "Armes à distance", "degats": "", "portee": "courte",
            "munitions": null, "proprietes": [], "categorie": "", "zone": "petite", "effets": ["IEM", "fumée"],
            "usage_unique": true, "qualite": "usé", "defaut": "−5 au jet"});
        assert_eq!(
            serde_json::to_string(&grenade.vers_json()).unwrap(),
            attendu.to_string()
        );
        assert!(verifier_arme(&grenade, false).is_empty());
        // Un chargeur vide se lit comme pas de chargeur
        let lue = Arme::depuis_json(
            &json!({"nom": "Arc", "competence": "Armes à distance", "degats": "1d6",
            "portee": "longue", "munitions": {}, "apparition": 1200}),
        )
        .unwrap();
        assert_eq!(lue.munitions, None);
        assert_eq!(lue.qualite, Qualite::Origine);
        // Une grenade sans dégâts garde son « null », et les clés de l'univers se remettent dans l'ordre de la 0.3
        let fumigene = Arme::depuis_json(&json!({"nom": "Grenade fumigène", "competence": "Armes à distance",
            "degats": null, "zone": "petite", "effets": ["fumée"], "proprietes": ["lancer"], "portee": "courte",
            "electronique": false, "usage_unique": true, "posee": false, "categorie": "grenades",
            "apparition": 1915}))
        .unwrap();
        assert!(verifier_arme(&fumigene, false).is_empty());
        assert_eq!(
            fumigene.vers_json().to_string(),
            json!({"nom": "Grenade fumigène", "competence": "Armes à distance", "degats": null, "portee": "courte",
                "munitions": null, "proprietes": ["lancer"], "categorie": "grenades", "zone": "petite",
                "effets": ["fumée"], "usage_unique": true, "qualite": "d'origine"})
            .to_string()
        );
        assert!(formule_degats(&fumigene, None).is_err());
    }

    #[test]
    fn le_json_d_une_armure_et_d_une_modification_est_celui_de_la_0_3() {
        let armure = Armure {
            malus: malus(&[("Discrétion", -20), ("Athlétisme", -20)]),
            proprietes: ["z".to_string(), "bruyante".to_string()].into(),
            ..Armure::nouvelle("Harnois", 4)
        };
        let attendu = json!({"nom": "Harnois", "protection": 4, "malus": {"Discrétion": -20, "Athlétisme": -20},
            "proprietes": ["bruyante", "z"], "categorie": "armures", "qualite": "d'origine"});
        assert_eq!(
            serde_json::to_string(&armure.vers_json()).unwrap(),
            attendu.to_string()
        );
        let lue = Armure::depuis_json(&json!({"nom": "Harnois", "protection": 4})).unwrap();
        assert_eq!(lue.categorie, "armures");

        // Sans précision, la description dit ce que fait une modification de munitions ; une propriété inconnue
        // se perd.
        let lue = Modification::depuis_json(&json!({"nom": "Chargeur", "effet": "munitions",
            "description": "Capacité doublée", "propriete": "inconnue"}))
        .unwrap();
        assert_eq!(
            lue.vers_json().to_string(),
            json!({"nom": "Chargeur", "effet": "munitions", "munitions": "chargeur doublé",
                "description": "Capacité doublée"})
            .to_string()
        );
        // Une clé « munitions » à null l'emporte sur la description ; une compétence vide ne s'écrit pas.
        let lue = Modification::depuis_json(
            &json!({"nom": "Chargeur", "effet": "munitions", "munitions": null,
            "electronique": true, "competence": ""}),
        )
        .unwrap();
        assert_eq!(lue.munitions, None);
        assert_eq!(
            lue.vers_json().to_string(),
            json!({"nom": "Chargeur", "effet": "munitions", "electronique": true}).to_string()
        );
        assert!(Modification::depuis_json(&json!({"nom": "Sans effet"})).is_err());
    }

    /// Les armes, armures et modifications des univers étalons et de la bibliothèque se relisent, sont valides, et
    /// se réécrivent sans changer (relire ce qu'on a écrit redonne le même objet).
    #[test]
    fn l_armurerie_des_ressources_se_relit() {
        let mut armes = Vec::new();
        let mut armures = Vec::new();
        for (nom, _) in ressources::UNIVERS {
            let univers: Value = ressources::lire_univers(nom).unwrap();
            armes.extend(univers["armes"].as_array().unwrap().iter().cloned());
            armures.extend(univers["armures"].as_array().unwrap().iter().cloned());
        }
        let liste = |nom: &str| -> Vec<Value> { ressources::lire_bibliotheque(nom).unwrap() };
        armes.extend(liste("armes.json"));
        armures.extend(liste("armures.json"));
        assert_eq!((armes.len(), armures.len()), (121, 24));
        for a in &armes {
            let arme = Arme::depuis_json(a).unwrap();
            assert!(verifier_arme(&arme, false).is_empty(), "{}", arme.nom);
            assert_eq!(Arme::depuis_json(&arme.vers_json()).unwrap(), arme);
        }
        for a in &armures {
            let armure = Armure::depuis_json(a).unwrap();
            assert!(verifier_armure(&armure, false).is_empty(), "{}", armure.nom);
            assert_eq!(Armure::depuis_json(&armure.vers_json()).unwrap(), armure);
        }
        for m in liste("modifications.json") {
            let modification = Modification::depuis_json(&m).unwrap();
            assert_eq!(
                Modification::depuis_json(&modification.vers_json()).unwrap(),
                modification
            );
        }
    }

    #[test]
    fn les_valeurs_des_enums() {
        for p in Propriete::TOUTES {
            assert_eq!(Propriete::depuis_valeur(p.valeur()), Some(p));
            assert_eq!(serde_json::to_value(p).unwrap(), json!(p.valeur()));
        }
        for q in Qualite::TOUTES {
            assert_eq!(Qualite::depuis_valeur(q.valeur()), Some(q));
            assert_eq!(serde_json::to_value(q).unwrap(), json!(q.valeur()));
        }
        for p in Portee::TOUTES {
            assert_eq!(Portee::depuis_valeur(p.valeur()), Some(p));
            assert_eq!(serde_json::to_value(p).unwrap(), json!(p.valeur()));
        }
        for r in Recharge::TOUTES {
            assert_eq!(Recharge::depuis_valeur(r.valeur()), Some(r));
            assert_eq!(serde_json::to_value(r).unwrap(), json!(r.valeur()));
        }
        assert_eq!(Qualite::default(), Qualite::Origine);
        assert_eq!(Qualite::Legendaire.emplacements(), None);
    }
}
