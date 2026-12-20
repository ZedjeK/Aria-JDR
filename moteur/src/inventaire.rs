//! L'inventaire (REGLES.md 13.5 et 13.9) : ce que le personnage porte, ce qu'il a sous la main, ses munitions.
//!
//! L'inventaire est rangé dans la fiche du personnage (`Personnage.inventaire`), sous une forme que la sauvegarde
//! écrit telle quelle :
//!
//! - `objets` : chaque objet porté, avec sa famille (arme, armure, portage, sac, outil, objet) et s'il est prêt ;
//! - `vrac` : les cartouches en vrac, par calibre ;
//! - `chargeurs` : les chargeurs, un par un, avec leur contenu (un chargeur entamé reste entamé).
//!
//! Un personnage sans inventaire (`None`) est un personnage d'avant l'économie : il dégaine toute l'armurerie de
//! l'univers et recharge sans compter. Le banc d'essai et les vieilles sauvegardes s'en servent encore.
//!
//! La fiche garde l'inventaire en objet JSON, comme la 0.3 : [`Contenu`] le lit et le réécrit sans en changer la
//! forme (mêmes clés, dans le même ordre ; les détails libres d'un objet, `charge`, `qualite`, `portee`…, sont
//! gardés tels quels). [`Inventaire`] travaille sur ce contenu et le réécrit dans la fiche quand on le rend.

use std::cmp::Reverse;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::equipement::{Arme, Propriete, Recharge};
use crate::personnage::{Caracteristique, Dict, Personnage};

pub const PRETS_DE_BASE: i32 = 3;
/// Cartouches par boîte : une boîte entamée prend la place d'une boîte.
pub const BOITE: i64 = 20;
pub const SURCHARGE: i32 = -20;
pub const COMPETENCES_SURCHARGE: [&str; 3] = ["Athlétisme", "Esquive", "Discrétion"];
pub const GARNISSEUR: &str = "Garnisseur";
pub const LAME: &str = "Lame-chargeur";
pub const CHARGEUR_RAPIDE: &str = "Chargeur rapide";
pub const PRIX_CHARGEUR: i64 = 50;
pub const FUSILS: [&str; 2] = ["fusils", "fusils de précision"];
/// Ce que le garnisseur sait garnir.
pub const GARNISSABLES: [&str; 4] = [
    "armes de poing",
    "armes intelligentes",
    "fusils",
    "fusils de précision",
];
/// Le prix des outils ; la lame-chargeur se consomme.
pub const OUTILS: [(&str, i64); 2] = [(GARNISSEUR, 100), (LAME, 10)];
pub const BONUS_ACTION_MINEURE: i64 = 2;
/// Les chargeurs garnis d'un PNJ, par défaut.
pub const CHARGEURS_DU_PNJ: usize = 2;

/// Ce que l'inventaire ne permet pas : le message est renvoyé tel quel au MJ.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct InventaireImpossible(pub String);

fn impossible(message: impl Into<String>) -> InventaireImpossible {
    InventaireImpossible(message.into())
}

/// Le message de la 0.3 quand l'univers ne connaît pas une arme (`Univers.arme`).
fn arme_introuvable(nom: &str) -> InventaireImpossible {
    impossible(format!("Introuvable dans cet univers : arme « {nom} »."))
}

// --- Les familles et les places ----------------------------------------------------------------------------

/// La famille d'un objet de l'inventaire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Famille {
    #[serde(rename = "arme")]
    Arme,
    #[serde(rename = "armure")]
    Armure,
    #[serde(rename = "portage")]
    Portage,
    #[serde(rename = "sac")]
    Sac,
    #[serde(rename = "outil")]
    Outil,
    #[serde(rename = "objet")]
    Objet,
}

impl Famille {
    /// Les familles, dans l'ordre de `FAMILLES` en Python.
    pub const TOUTES: [Famille; 6] = [
        Famille::Arme,
        Famille::Armure,
        Famille::Portage,
        Famille::Sac,
        Famille::Outil,
        Famille::Objet,
    ];

    pub fn valeur(self) -> &'static str {
        match self {
            Famille::Arme => "arme",
            Famille::Armure => "armure",
            Famille::Portage => "portage",
            Famille::Sac => "sac",
            Famille::Outil => "outil",
            Famille::Objet => "objet",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUTES.into_iter().find(|f| f.valeur() == valeur)
    }

    /// La famille nommée par le MJ, ou le refus de la 0.3 si elle n'existe pas.
    pub fn lire(valeur: &str) -> Result<Self, InventaireImpossible> {
        Self::depuis_valeur(valeur)
            .ok_or_else(|| impossible(format!("Famille d'objet inconnue : « {valeur} ».")))
    }

    /// Ce qui se porte sur soi : ni prêt ni rangé.
    fn se_porte(self) -> bool {
        matches!(self, Famille::Portage | Famille::Sac | Famille::Armure)
    }
}

/// Un genre de place sous la main : « objet » pour n'importe quoi, ou une place réservée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Genre {
    Objet,
    UneMain,
    Dissimulable,
    DeuxMains,
    Petits,
}

impl Genre {
    pub fn valeur(self) -> &'static str {
        match self {
            Genre::Objet => "objet",
            Genre::UneMain => "une main",
            Genre::Dissimulable => "dissimulable",
            Genre::DeuxMains => "deux mains",
            Genre::Petits => "petits",
        }
    }
}

/// Des emplacements sous la main, par genre de place (le `dict` de `prets()` en Python).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Places {
    pub objet: f64,
    pub une_main: f64,
    pub dissimulable: f64,
    pub deux_mains: f64,
    pub petits: f64,
}

impl Places {
    /// Les emplacements de ce genre.
    pub fn de(&self, genre: Genre) -> f64 {
        match genre {
            Genre::Objet => self.objet,
            Genre::UneMain => self.une_main,
            Genre::Dissimulable => self.dissimulable,
            Genre::DeuxMains => self.deux_mains,
            Genre::Petits => self.petits,
        }
    }

    fn case(&mut self, genre: Genre) -> &mut f64 {
        match genre {
            Genre::Objet => &mut self.objet,
            Genre::UneMain => &mut self.une_main,
            Genre::Dissimulable => &mut self.dissimulable,
            Genre::DeuxMains => &mut self.deux_mains,
            Genre::Petits => &mut self.petits,
        }
    }
}

// --- Le portage et les sacs --------------------------------------------------------------------------------

/// Un équipement de portage : il met des objets sous la main, sans rien ajouter à ce que le corps supporte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Portage {
    pub nom: &'static str,
    /// On n'en porte qu'un de chaque sorte.
    pub sorte: &'static str,
    pub prets: i32,
    /// La place qu'il offre ; [`Genre::Objet`] : n'importe quel objet (`pour = ""` en Python).
    pub pour: Genre,
    pub discret: bool,
    pub malus: &'static [(&'static str, i32)],
    pub prix: i64,
}

/// Un sac : il ajoute des emplacements à ce que le corps supporte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sac {
    pub nom: &'static str,
    pub emplacements: i32,
    /// Des emplacements prêts, sur les côtés.
    pub poches: i32,
    pub discret: bool,
    pub malus: &'static [(&'static str, i32)],
    pub occupe_une_main: bool,
    /// Se porte en plus d'un sac à dos.
    pub sacoche: bool,
    pub prix: i64,
}

const fn portage_de(nom: &'static str, sorte: &'static str, prets: i32, pour: Genre, prix: i64) -> Portage {
    Portage {
        nom,
        sorte,
        prets,
        pour,
        discret: false,
        malus: &[],
        prix,
    }
}

const fn sac_de(nom: &'static str, emplacements: i32, prix: i64) -> Sac {
    Sac {
        nom,
        emplacements,
        poches: 0,
        discret: false,
        malus: &[],
        occupe_une_main: false,
        sacoche: false,
        prix,
    }
}

/// Les équipements de portage, dans l'ordre de la 0.3.
pub const PORTAGES: [Portage; 10] = [
    portage_de("Holster", "holster", 1, Genre::UneMain, 50),
    Portage {
        discret: true,
        ..portage_de(
            "Holster dissimulé",
            "holster dissimulé",
            1,
            Genre::Dissimulable,
            100,
        )
    },
    portage_de("Sangle d'arme", "sangle", 1, Genre::DeuxMains, 50),
    portage_de("Sangles de cuisse", "cuisse", 2, Genre::Petits, 100),
    Portage {
        discret: true,
        ..portage_de("Ceinture renforcée", "ceinture", 1, Genre::Objet, 50)
    },
    portage_de("Ceinture tactique", "ceinture", 2, Genre::Objet, 100),
    portage_de("Ceinture de combat", "ceinture", 3, Genre::Objet, 200),
    Portage {
        discret: true,
        ..portage_de("Gilet tactique léger", "gilet", 2, Genre::Petits, 100)
    },
    portage_de("Gilet tactique moyen", "gilet", 4, Genre::Petits, 200),
    Portage {
        malus: &[("Discrétion", -10)],
        ..portage_de("Gilet tactique lourd", "gilet", 6, Genre::Petits, 500)
    },
];

/// Les sacs, dans l'ordre de la 0.3.
pub const SACS: [Sac; 5] = [
    Sac {
        discret: true,
        sacoche: true,
        ..sac_de("Sacoche", 2, 50)
    },
    Sac {
        discret: true,
        ..sac_de("Sac à dos de ville", 4, 100)
    },
    Sac {
        poches: 2,
        ..sac_de("Sac à dos tactique", 6, 200)
    },
    Sac {
        occupe_une_main: true,
        ..sac_de("Sac de sport", 8, 100)
    },
    Sac {
        poches: 2,
        malus: &[("Athlétisme", -10), ("Esquive", -10)],
        ..sac_de("Sac de randonnée", 10, 200)
    },
];

/// L'équipement de portage de ce nom.
pub fn portage(nom: &str) -> Option<&'static Portage> {
    PORTAGES.iter().find(|p| p.nom == nom)
}

/// Le sac de ce nom.
pub fn sac(nom: &str) -> Option<&'static Sac> {
    SACS.iter().find(|s| s.nom == nom)
}

// --- Les munitions -----------------------------------------------------------------------------------------

/// Le moyen de garnir des chargeurs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Moyen {
    Main,
    Garnisseur,
    Lame,
}

impl Moyen {
    pub fn valeur(self) -> &'static str {
        match self {
            Moyen::Main => "main",
            Moyen::Garnisseur => GARNISSEUR,
            Moyen::Lame => LAME,
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        [Moyen::Main, Moyen::Garnisseur, Moyen::Lame]
            .into_iter()
            .find(|m| m.valeur() == valeur)
    }

    /// Par action simple, selon Armes à distance (moins de 50, de 50 à 74, 75 et plus).
    fn cadences(self) -> [i64; 3] {
        match self {
            Moyen::Main => [3, 5, 7],
            Moyen::Garnisseur => [6, 10, 14],
            Moyen::Lame => [10, 10, 15],
        }
    }
}

/// Le nombre de cartouches garnies en une action simple.
pub fn cadence(armes_a_distance: i32, moyen: Moyen) -> i64 {
    let [faible, moyenne, forte] = moyen.cadences();
    if armes_a_distance < 50 {
        faible
    } else if armes_a_distance < 75 {
        moyenne
    } else {
        forte
    }
}

/// Vrai pour une arme à chargeur amovible (ou à bande, à carquois) : elle se recharge en changeant de chargeur. Les
/// autres (revolver, fusil à pompe, arbalète) se garnissent à la main.
pub fn a_chargeur(arme: &Arme) -> bool {
    arme.munitions.is_some()
        && arme
            .chargeur()
            .is_some_and(|c| c.recharge == Recharge::Mineure || c.capacite > 10)
}

/// Le nom de ses munitions dans le vrac : son calibre, ou à défaut son propre nom (les flèches d'un arc).
pub fn calibre(arme: &Arme) -> String {
    match arme.calibre.as_deref() {
        Some(calibre) if !calibre.is_empty() => calibre.to_string(),
        _ => format!("munitions de {}", arme.nom),
    }
}

/// Ce qu'une arme prend dans l'inventaire : un demi-emplacement pour un petit objet, 3 pour une arme encombrante,
/// 2 à deux mains, 1 sinon.
pub fn emplacements_arme(arme: &Arme) -> f64 {
    if arme.usage_unique || matches!(arme.categorie.as_str(), "grenades" | "armes de lancer") {
        0.5 // un petit objet
    } else if arme.a(Propriete::Encombrante) {
        3.0
    } else if arme.a(Propriete::DeuxMains) {
        2.0
    } else {
        1.0
    }
}

fn genre_de_place(arme: &Arme) -> Genre {
    if emplacements_arme(arme) == 0.5 {
        Genre::Petits
    } else if arme.a(Propriete::DeuxMains) || arme.a(Propriete::Encombrante) {
        Genre::DeuxMains
    } else if arme.a(Propriete::Dissimulable) {
        Genre::Dissimulable
    } else {
        Genre::UneMain
    }
}

/// La capacité réelle du chargeur de l'arme ; la 0.3 plantait sur une arme sans munitions.
fn capacite_de(arme: &Arme) -> Result<i64, InventaireImpossible> {
    arme.chargeur()
        .map(|c| c.capacite)
        .ok_or_else(|| impossible(format!("« {} » n'a pas de chargeur.", arme.nom)))
}

// --- Le contenu, tel que l'écrit la sauvegarde -------------------------------------------------------------

/// Vrai pour une valeur JSON « vraie » au sens de Python (`bool(valeur)`).
fn vrai(valeur: Option<&Value>) -> bool {
    match valeur {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// Un objet de l'inventaire : `{"nom", "famille", "pret", …détails}`, dans cet ordre, comme la 0.3 l'écrit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Objet {
    pub nom: String,
    pub famille: Famille,
    #[serde(default)]
    pub pret: bool,
    /// Le reste, gardé tel quel : `charge` (ce que contient l'arme), `qualite`, `portee` (armure portée), `porte`
    /// (sac porté), `petit`, `valeur`, `marque`…
    #[serde(flatten)]
    pub details: Dict,
}

impl Objet {
    /// Une armure portée.
    pub fn portee(&self) -> bool {
        vrai(self.details.get("portee"))
    }

    /// Un sac porté (vrai si rien ne dit le contraire).
    pub fn porte(&self) -> bool {
        self.details.get("porte").is_none_or(|v| vrai(Some(v)))
    }

    /// Un petit objet (un demi-emplacement).
    pub fn petit(&self) -> bool {
        vrai(self.details.get("petit"))
    }

    /// La qualité écrite sur l'objet, s'il en a une.
    pub fn qualite(&self) -> Option<String> {
        let qualite = self.details.get("qualite");
        if !vrai(qualite) {
            return None;
        }
        qualite.map(|q| match q {
            Value::String(s) => s.clone(),
            autre => autre.to_string(),
        })
    }

    fn ligne(&self) -> String {
        match self.qualite() {
            Some(qualite) => format!("{} ({qualite})", self.nom),
            None => self.nom.clone(),
        }
    }
}

/// Un chargeur, avec ce qu'il contient : `{"arme", "cartouches", "capacite", "pret", "rapide"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chargeur {
    pub arme: String,
    pub cartouches: i64,
    pub capacite: i64,
    #[serde(default)]
    pub pret: bool,
    /// Un chargeur rapide, pour une arme qui se garnit à la main : il se vide dans le barillet.
    #[serde(default)]
    pub rapide: bool,
}

/// L'inventaire tel que la fiche le garde : `{"objets", "vrac", "chargeurs"}`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Contenu {
    #[serde(default)]
    pub objets: Vec<Objet>,
    /// Les cartouches en vrac, par calibre.
    #[serde(default)]
    pub vrac: IndexMap<String, i64>,
    #[serde(default)]
    pub chargeurs: Vec<Chargeur>,
}

impl Contenu {
    /// Relit l'inventaire gardé dans la fiche.
    pub fn depuis_dict(d: &Dict) -> Result<Self, serde_json::Error> {
        Self::deserialize(Value::Object(d.clone()))
    }

    /// L'inventaire en objet JSON, pour la fiche.
    pub fn vers_dict(&self) -> Dict {
        match serde_json::to_value(self) {
            Ok(Value::Object(d)) => d,
            _ => Dict::new(),
        }
    }
}

/// Ce qui connaît les armes de l'univers (`Univers.arme` en Python).
pub trait Armurerie {
    /// La fiche d'une arme de l'univers ; aucune s'il ne la connaît pas.
    fn arme(&self, nom: &str) -> Option<&Arme>;
}

impl Armurerie for [Arme] {
    fn arme(&self, nom: &str) -> Option<&Arme> {
        self.iter().find(|a| a.nom == nom)
    }
}

impl Armurerie for Vec<Arme> {
    fn arme(&self, nom: &str) -> Option<&Arme> {
        self.as_slice().arme(nom)
    }
}

/// Une représentation de texte comme `repr()` en Python : la 0.3 écrit la liste des objets portés ainsi.
fn repr_texte(texte: &str) -> String {
    let guillemet = if texte.contains('\'') && !texte.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut sortie = String::with_capacity(texte.len() + 2);
    sortie.push(guillemet);
    for c in texte.chars() {
        match c {
            '\\' => sortie.push_str("\\\\"),
            '\n' => sortie.push_str("\\n"),
            '\r' => sortie.push_str("\\r"),
            '\t' => sortie.push_str("\\t"),
            c if c == guillemet => {
                sortie.push('\\');
                sortie.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => sortie.push_str(&format!("\\x{:02x}", c as u32)),
            c => sortie.push(c),
        }
    }
    sortie.push(guillemet);
    sortie
}

fn repr_liste(textes: &[&str]) -> String {
    let elements: Vec<String> = textes.iter().map(|t| repr_texte(t)).collect();
    format!("[{}]", elements.join(", "))
}

// --- L'inventaire ------------------------------------------------------------------------------------------

/// L'inventaire d'un personnage, dans un univers (qui connaît ses armes).
///
/// Il emprunte la fiche le temps du travail : son contenu y est réécrit quand il est rendu (à sa destruction), si
/// bien que la fiche relue ensuite est toujours à jour.
pub struct Inventaire<'a> {
    perso: &'a mut Personnage,
    univers: &'a dyn Armurerie,
    contenu: Contenu,
}

impl Drop for Inventaire<'_> {
    fn drop(&mut self) {
        self.perso.inventaire = Some(self.contenu.vers_dict());
    }
}

/// Un objet ou un chargeur prêt, pour `ranger_ce_qui_depasse`.
enum Pret {
    Chargeur(usize),
    Objet(usize),
}

impl<'a> Inventaire<'a> {
    /// L'inventaire du personnage. Refusé s'il n'en a pas (un personnage d'avant l'économie), s'il est illisible, ou
    /// s'il porte une arme que l'univers ne connaît pas.
    pub fn new(perso: &'a mut Personnage, univers: &'a dyn Armurerie) -> Result<Self, InventaireImpossible> {
        let Some(d) = perso.inventaire.as_ref() else {
            return Err(impossible(format!("{} n'a pas d'inventaire.", perso.nom)));
        };
        let contenu = Contenu::depuis_dict(d)
            .map_err(|e| impossible(format!("L'inventaire de {} est illisible : {e}.", perso.nom)))?;
        if let Some(o) = contenu
            .objets
            .iter()
            .find(|o| o.famille == Famille::Arme && univers.arme(&o.nom).is_none())
        {
            return Err(arme_introuvable(&o.nom));
        }
        Ok(Self {
            perso,
            univers,
            contenu,
        })
    }

    /// Donne un inventaire vide au personnage, s'il n'en a pas.
    pub fn creer(perso: &mut Personnage) {
        if perso.inventaire.is_none() {
            perso.inventaire = Some(Contenu::default().vers_dict());
        }
    }

    // --- Lire -----------------------------------------------------------------------------------------------

    /// Le personnage dont c'est l'inventaire.
    pub fn personnage(&self) -> &Personnage {
        self.perso
    }

    /// Le personnage, pour changer sa fiche (son argent, ses commandes…) pendant que l'inventaire l'emprunte. Son
    /// inventaire y est réécrit quand l'inventaire est rendu : il ne se change pas par là.
    pub fn personnage_mut(&mut self) -> &mut Personnage {
        self.perso
    }

    pub fn contenu(&self) -> &Contenu {
        &self.contenu
    }

    pub fn objets(&self) -> &[Objet] {
        &self.contenu.objets
    }

    /// Les objets, pour les changer à la main (une arme ajoutée ainsi doit exister dans l'univers).
    pub fn objets_mut(&mut self) -> &mut Vec<Objet> {
        &mut self.contenu.objets
    }

    pub fn chargeurs(&self) -> &[Chargeur] {
        &self.contenu.chargeurs
    }

    pub fn chargeurs_mut(&mut self) -> &mut Vec<Chargeur> {
        &mut self.contenu.chargeurs
    }

    pub fn vrac(&self) -> &IndexMap<String, i64> {
        &self.contenu.vrac
    }

    pub fn vrac_mut(&mut self) -> &mut IndexMap<String, i64> {
        &mut self.contenu.vrac
    }

    fn indice(&self, nom: &str, famille: Option<Famille>) -> Result<usize, InventaireImpossible> {
        self.contenu
            .objets
            .iter()
            .position(|o| o.nom == nom && famille.is_none_or(|f| f == o.famille))
            .ok_or_else(|| {
                let noms = self.noms(None);
                let porte = if noms.is_empty() {
                    "rien".to_string()
                } else {
                    repr_liste(&noms)
                };
                impossible(format!(
                    "{} n'a pas « {nom} ». Il porte : {porte}.",
                    self.perso.nom
                ))
            })
    }

    /// Le premier objet de ce nom (et de cette famille, si elle est donnée).
    pub fn trouver(&self, nom: &str, famille: Option<Famille>) -> Result<&Objet, InventaireImpossible> {
        let i = self.indice(nom, famille)?;
        self.contenu
            .objets
            .get(i)
            .ok_or_else(|| impossible(format!("{} n'a pas « {nom} ».", self.perso.nom)))
    }

    /// Vrai s'il porte un objet de ce nom (et de cette famille, si elle est donnée).
    pub fn a(&self, nom: &str, famille: Option<Famille>) -> bool {
        self.contenu
            .objets
            .iter()
            .any(|o| o.nom == nom && famille.is_none_or(|f| f == o.famille))
    }

    /// Les noms des objets (de cette famille, si elle est donnée), dans l'ordre de l'inventaire.
    pub fn noms(&self, famille: Option<Famille>) -> Vec<&str> {
        self.contenu
            .objets
            .iter()
            .filter(|o| famille.is_none_or(|f| f == o.famille))
            .map(|o| o.nom.as_str())
            .collect()
    }

    /// Les fiches des armes portées.
    pub fn armes(&self) -> Vec<&'a Arme> {
        let univers = self.univers;
        self.noms(Some(Famille::Arme))
            .into_iter()
            .filter_map(|nom| univers.arme(nom))
            .collect()
    }

    fn fiche(&self, nom: &str) -> Option<&'a Arme> {
        let univers = self.univers;
        univers.arme(nom)
    }

    fn portages(&self) -> Vec<&'static Portage> {
        self.noms(Some(Famille::Portage))
            .into_iter()
            .filter_map(portage)
            .collect()
    }

    fn sacs(&self, portes_seulement: bool) -> Vec<&'static Sac> {
        self.contenu
            .objets
            .iter()
            .filter(|o| o.famille == Famille::Sac && (o.porte() || !portes_seulement))
            .filter_map(|o| sac(&o.nom))
            .collect()
    }

    // --- Les emplacements (13.9) ----------------------------------------------------------------------------

    /// Ce qu'un objet prend : rien pour ce qui est porté sur soi (portage, sac, armure portée). Une arme que
    /// l'univers ne connaît pas (ajoutée à la main) compte comme un objet ordinaire.
    fn place(&self, o: &Objet) -> f64 {
        match o.famille {
            Famille::Portage | Famille::Sac => 0.0,
            Famille::Armure => {
                if o.portee() {
                    0.0
                } else {
                    2.0
                }
            }
            Famille::Arme => self.fiche(&o.nom).map_or(1.0, emplacements_arme),
            Famille::Outil => 0.5,
            Famille::Objet => {
                if o.petit() {
                    0.5
                } else {
                    1.0
                }
            }
        }
    }

    fn genre(&self, o: &Objet) -> Genre {
        if o.famille == Famille::Arme
            && let Some(arme) = self.fiche(&o.nom)
        {
            return genre_de_place(arme);
        }
        if self.place(o) == 0.5 {
            Genre::Petits
        } else {
            Genre::Objet
        }
    }

    /// Ce que le corps supporte, sacs portés compris.
    pub fn capacite(&self) -> i32 {
        4 + self.perso.carac(Caracteristique::Force).div_euclid(10)
            + self.sacs(true).iter().map(|s| s.emplacements).sum::<i32>()
    }

    fn place_du_vrac(&self) -> f64 {
        self.contenu
            .vrac
            .values()
            .filter(|n| **n > 0)
            .map(|n| (n + BOITE - 1).div_euclid(BOITE) as f64 * 0.5)
            .sum()
    }

    /// Les emplacements occupés.
    pub fn utilises(&self) -> f64 {
        self.contenu.objets.iter().map(|o| self.place(o)).sum::<f64>()
            + 0.5 * self.contenu.chargeurs.len() as f64
            + self.place_du_vrac()
    }

    pub fn surcharge(&self) -> bool {
        self.utilises() > f64::from(self.capacite())
    }

    fn verifier_le_poids(&self, en_plus: f64) -> Result<(), InventaireImpossible> {
        let total = self.utilises() + en_plus;
        if total > f64::from(2 * self.capacite()) {
            return Err(impossible(format!(
                "{} ne peut pas porter autant : {total} emplacements, pour {} (le double au plus).",
                self.perso.nom,
                self.capacite()
            )));
        }
        Ok(())
    }

    /// Les emplacements prêts, par genre de place : « objet » pour n'importe quoi.
    pub fn prets(&self) -> Places {
        let mut places = Places {
            objet: f64::from(PRETS_DE_BASE + self.sacs(true).iter().map(|s| s.poches).sum::<i32>()),
            ..Places::default()
        };
        for p in self.portages() {
            *places.case(p.pour) += f64::from(p.prets);
        }
        places
    }

    /// Ce qui reste libre sous la main, par genre de place. Chaque objet prêt va d'abord dans sa place dédiée (une
    /// arme dans son holster, un chargeur dans le gilet), sinon dans une place ordinaire. Un compte « objet »
    /// négatif : il y a trop d'objets prêts.
    pub fn libre(&self) -> Places {
        let mut libre = self.prets();
        let demandes = self
            .contenu
            .objets
            .iter()
            .filter(|o| o.pret)
            .map(|o| (self.genre(o), self.place(o)))
            .chain(
                self.contenu
                    .chargeurs
                    .iter()
                    .filter(|c| c.pret)
                    .map(|_| (Genre::Petits, 0.5)),
            );
        for (genre, place) in demandes {
            match genre {
                Genre::UneMain | Genre::Dissimulable | Genre::DeuxMains => {
                    // un holster ou une sangle tient une arme, quelle que soit sa taille ; une arme dissimulable va
                    // aussi dans un holster ordinaire
                    let cases = if genre == Genre::Dissimulable {
                        [Genre::Dissimulable, Genre::UneMain]
                    } else {
                        [genre, genre]
                    };
                    if let Some(case) = cases.into_iter().find(|c| libre.de(*c) >= 1.0) {
                        *libre.case(case) -= 1.0;
                        continue;
                    }
                }
                Genre::Petits if libre.petits >= place => {
                    libre.petits -= place;
                    continue;
                }
                _ => {}
            }
            libre.objet -= place;
        }
        libre
    }

    pub fn prets_en_trop(&self) -> bool {
        self.libre().objet < -1e-9
    }

    fn peut_etre_pret(&mut self, i: usize) -> bool {
        let Some(avant) = self.contenu.objets.get(i).map(|o| o.pret) else {
            return false;
        };
        self.mettre_pret(i, true);
        let ok = !self.prets_en_trop();
        self.mettre_pret(i, avant);
        ok
    }

    fn mettre_pret(&mut self, i: usize, pret: bool) {
        if let Some(o) = self.contenu.objets.get_mut(i) {
            o.pret = pret;
        }
    }

    /// Retire le premier objet égal à celui-ci, comme `list.remove` en Python.
    fn enlever(&mut self, objet: &Objet) {
        if let Some(i) = self.contenu.objets.iter().position(|o| o == objet) {
            self.contenu.objets.remove(i);
        }
    }

    // --- Ajouter, retirer, ranger ---------------------------------------------------------------------------

    /// Ajoute un objet. `pret` : `None` pour le mettre sous la main s'il y a la place, rangé sinon ; `Some(true)`
    /// pour l'exiger. `details` : les autres clés de l'objet (`charge`, `qualite`, `portee`…).
    pub fn ajouter(
        &mut self,
        nom: &str,
        famille: Famille,
        pret: Option<bool>,
        details: Dict,
    ) -> Result<Objet, InventaireImpossible> {
        let mut objet = Objet {
            nom: nom.to_string(),
            famille,
            pret: false,
            details,
        };
        // en Python, ces clés ne peuvent pas venir des détails
        objet
            .details
            .retain(|cle, _| !matches!(cle.as_str(), "nom" | "famille" | "pret"));
        match famille {
            Famille::Arme => {
                // elle doit exister dans l'univers
                self.fiche(nom).ok_or_else(|| arme_introuvable(nom))?;
            }
            Famille::Portage => {
                let sorte = portage(nom)
                    .ok_or_else(|| impossible(format!("Équipement de portage inconnu : « {nom} ».")))?
                    .sorte;
                if self.portages().iter().any(|p| p.sorte == sorte) {
                    return Err(impossible(format!(
                        "{} porte déjà un équipement de ce genre ({sorte}).",
                        self.perso.nom
                    )));
                }
            }
            Famille::Sac => {
                let nouveau = sac(nom).ok_or_else(|| impossible(format!("Sac inconnu : « {nom} ».")))?;
                if self.sacs(true).iter().any(|s| s.sacoche == nouveau.sacoche) {
                    let lequel = if nouveau.sacoche { "une sacoche" } else { "un sac" };
                    return Err(impossible(format!("{} porte déjà {lequel}.", self.perso.nom)));
                }
                objet.details.insert("porte".to_string(), Value::Bool(true));
            }
            _ => {}
        }
        self.contenu.objets.push(objet.clone());
        let i = self.contenu.objets.len() - 1;
        if let Err(e) = self.verifier_le_poids(0.0) {
            self.enlever(&objet);
            return Err(e);
        }
        if !famille.se_porte() && pret != Some(false) {
            if self.peut_etre_pret(i) {
                self.mettre_pret(i, true);
                objet.pret = true;
            } else if pret == Some(true) {
                self.enlever(&objet);
                return Err(impossible(format!(
                    "Plus de place sous la main pour « {nom} » : range autre chose d'abord."
                )));
            }
        }
        Ok(objet)
    }

    /// Retire un objet (le premier de ce nom) ; sans portage ou sac, ce qui n'a plus sa place sous la main retourne
    /// dans le sac.
    pub fn retirer(&mut self, nom: &str, famille: Option<Famille>) -> Result<Objet, InventaireImpossible> {
        let i = self.indice(nom, famille)?;
        let objet = self.contenu.objets.remove(i);
        if matches!(objet.famille, Famille::Portage | Famille::Sac) {
            self.ranger_ce_qui_depasse();
        }
        Ok(objet)
    }

    /// Après avoir retiré un portage : ce qui n'a plus sa place sous la main retourne dans le sac.
    fn ranger_ce_qui_depasse(&mut self) {
        let mut prets: Vec<Pret> = self
            .contenu
            .chargeurs
            .iter()
            .enumerate()
            .filter(|(_, c)| c.pret)
            .map(|(i, _)| Pret::Chargeur(i))
            .chain(
                self.contenu
                    .objets
                    .iter()
                    .enumerate()
                    .filter(|(_, o)| o.pret)
                    .map(|(i, _)| Pret::Objet(i)),
            )
            .collect();
        while self.prets_en_trop() {
            match prets.pop() {
                Some(Pret::Chargeur(i)) => {
                    if let Some(c) = self.contenu.chargeurs.get_mut(i) {
                        c.pret = false;
                    }
                }
                Some(Pret::Objet(i)) => self.mettre_pret(i, false),
                None => break,
            }
        }
    }

    /// Met un objet rangé sous la main.
    pub fn preparer(&mut self, nom: &str) -> Result<(), InventaireImpossible> {
        let i = self.indice(nom, None)?;
        if self.contenu.objets.get(i).is_some_and(|o| o.famille.se_porte()) {
            return Err(impossible(format!(
                "« {nom} » se porte : il n'est ni prêt ni rangé."
            )));
        }
        if !self.peut_etre_pret(i) {
            return Err(impossible(format!(
                "Plus de place sous la main pour « {nom} » : range autre chose d'abord."
            )));
        }
        self.mettre_pret(i, true);
        Ok(())
    }

    /// Range un objet dans le sac.
    pub fn ranger(&mut self, nom: &str) -> Result<(), InventaireImpossible> {
        let i = self.indice(nom, None)?;
        self.mettre_pret(i, false);
        Ok(())
    }

    /// Vrai si l'objet est sous la main.
    pub fn est_pret(&self, nom: &str) -> Result<bool, InventaireImpossible> {
        Ok(self.trouver(nom, None)?.pret)
    }

    // --- Les munitions (13.5) -------------------------------------------------------------------------------

    /// Ajoute des cartouches en vrac. Comme dans la 0.3, elles restent ajoutées si elles sont de trop : le refus
    /// prévient seulement.
    pub fn ajouter_cartouches(&mut self, arme: &Arme, nombre: i64) -> Result<(), InventaireImpossible> {
        *self.contenu.vrac.entry(calibre(arme)).or_insert(0) += nombre;
        self.verifier_le_poids(0.0)
    }

    /// Un chargeur pour cette arme (un chargeur rapide pour une arme qui se garnit à la main), garni par défaut.
    /// Comme dans la 0.3, il reste ajouté s'il est de trop : le refus prévient seulement.
    pub fn ajouter_chargeur(
        &mut self,
        arme: &Arme,
        cartouches: Option<i64>,
        pret: Option<bool>,
    ) -> Result<Chargeur, InventaireImpossible> {
        let capacite = capacite_de(arme)?;
        self.contenu.chargeurs.push(Chargeur {
            arme: arme.nom.clone(),
            cartouches: cartouches.map_or(capacite, |c| c.min(capacite)),
            capacite,
            pret: false,
            rapide: !a_chargeur(arme),
        });
        let i = self.contenu.chargeurs.len() - 1;
        self.verifier_le_poids(0.0)?;
        if pret != Some(false) {
            self.chargeur_pret(i, true);
            if self.prets_en_trop() {
                self.chargeur_pret(i, false);
            }
        }
        self.contenu
            .chargeurs
            .get(i)
            .cloned()
            .ok_or_else(|| impossible("Chargeur introuvable."))
    }

    fn chargeur_pret(&mut self, i: usize, pret: bool) {
        if let Some(c) = self.contenu.chargeurs.get_mut(i) {
            c.pret = pret;
        }
    }

    fn chargeurs_de<'b>(
        &'b self,
        arme: &'b Arme,
        prets: Option<bool>,
    ) -> impl Iterator<Item = (usize, &'b Chargeur)> + 'b {
        self.contenu
            .chargeurs
            .iter()
            .enumerate()
            .filter(move |(_, c)| c.arme == arme.nom && prets.is_none_or(|p| c.pret == p))
    }

    fn indice_garni(&self, arme: &Arme) -> Option<usize> {
        // le premier des plus garnis, comme max() en Python
        let mut meilleur: Option<(usize, i64)> = None;
        for (i, c) in self.chargeurs_de(arme, Some(true)) {
            if c.cartouches > 0 && meilleur.is_none_or(|(_, n)| c.cartouches > n) {
                meilleur = Some((i, c.cartouches));
            }
        }
        meilleur.map(|(i, _)| i)
    }

    /// Le chargeur prêt le plus garni pour cette arme, s'il en reste un qui n'est pas vide.
    pub fn chargeur_garni(&self, arme: &Arme) -> Option<&Chargeur> {
        self.indice_garni(arme)
            .and_then(|i| self.contenu.chargeurs.get(i))
    }

    /// Engage le chargeur prêt le plus garni ; celui qu'on retire est gardé, avec ce qu'il lui reste. Rend le nombre
    /// de cartouches dans l'arme.
    pub fn changer_chargeur(&mut self, arme: &Arme, restant: i64) -> Result<i64, InventaireImpossible> {
        let Some(i) = self.indice_garni(arme) else {
            let ranges = self
                .chargeurs_de(arme, Some(false))
                .filter(|(_, c)| c.cartouches > 0)
                .count();
            let suite = if ranges > 0 {
                format!(" ({ranges} rangé(s) : il faut d'abord le sortir).")
            } else {
                let vrac = self.contenu.vrac.get(&calibre(arme)).copied().unwrap_or(0);
                format!(" : il reste {vrac} cartouche(s) en vrac à garnir à la main.")
            };
            return Err(impossible(format!(
                "Plus de chargeur garni sous la main pour {}{suite}",
                arme.nom
            )));
        };
        let Some(nouveau) = self.contenu.chargeurs.get_mut(i) else {
            return Err(impossible("Chargeur introuvable."));
        };
        let engage = nouveau.cartouches;
        let rapide = nouveau.rapide;
        nouveau.cartouches = if rapide { 0 } else { restant };
        if rapide {
            // un chargeur rapide se vide dans le barillet : ce qui restait dans l'arme retourne au vrac
            *self.contenu.vrac.entry(calibre(arme)).or_insert(0) += restant;
        }
        Ok(engage)
    }

    /// Le meilleur moyen sous la main : une lame-chargeur (fusils), un garnisseur, ou la main.
    pub fn moyen_de_garnir(&self, arme: &Arme) -> Moyen {
        let categorie = arme.categorie.as_str();
        if FUSILS.contains(&categorie) && self.a(LAME, None) {
            Moyen::Lame
        } else if GARNISSABLES.contains(&categorie) && self.a(GARNISSEUR, None) {
            Moyen::Garnisseur
        } else {
            Moyen::Main
        }
    }

    /// Garnit jusqu'à `nombre` cartouches prises dans le vrac. `dans_l_arme` : ce que contient l'arme si elle se
    /// garnit directement (un revolver, ou une arme à chargeur sans chargeur de rechange) ; sinon, le chargeur de
    /// rechange le moins vide. Rend (cartouches garnies, nouveau contenu de l'arme ou rien). Une lame-chargeur
    /// utilisée est consommée.
    pub fn garnir(
        &mut self,
        arme: &Arme,
        nombre: i64,
        dans_l_arme: Option<i64>,
    ) -> Result<(i64, Option<i64>), InventaireImpossible> {
        let cle = calibre(arme);
        let dispo = self.contenu.vrac.get(&cle).copied().unwrap_or(0);
        if dispo <= 0 {
            return Err(impossible(format!(
                "Plus de cartouches en vrac pour {} ({cle}).",
                arme.nom
            )));
        }
        let (cible, place) = match dans_l_arme {
            None => {
                // le prêt d'abord, puis le plus garni ; le premier en cas d'égalité, comme max() en Python
                let mut cible: Option<(usize, (bool, i64))> = None;
                for (i, c) in self.chargeurs_de(arme, None) {
                    let cle_tri = (c.pret, c.cartouches);
                    if c.cartouches < c.capacite && cible.is_none_or(|(_, k)| cle_tri > k) {
                        cible = Some((i, cle_tri));
                    }
                }
                let Some((i, _)) = cible else {
                    return Err(impossible(format!(
                        "Aucun chargeur à garnir pour {} : ils sont pleins.",
                        arme.nom
                    )));
                };
                let place = self
                    .contenu
                    .chargeurs
                    .get(i)
                    .map_or(0, |c| c.capacite - c.cartouches);
                (Some(i), place)
            }
            Some(contenu) => {
                let place = capacite_de(arme)? - contenu;
                if place <= 0 {
                    return Err(impossible(format!("{} est déjà pleine.", arme.nom)));
                }
                (None, place)
            }
        };
        let garnies = nombre.min(dispo).min(place);
        self.contenu.vrac.insert(cle, dispo - garnies);
        if self.moyen_de_garnir(arme) == Moyen::Lame {
            let i = self.indice(LAME, None)?;
            self.contenu.objets.remove(i);
        }
        match cible {
            Some(i) => {
                if let Some(c) = self.contenu.chargeurs.get_mut(i) {
                    c.cartouches += garnies;
                }
                Ok((garnies, None))
            }
            None => Ok((garnies, dans_l_arme.map(|d| d + garnies))),
        }
    }

    /// Hors combat : regarnit tous les chargeurs tant qu'il reste du vrac (les prêts d'abord, puis les plus
    /// garnis). Rend les cartouches garnies par arme.
    pub fn regarnir_tout(&mut self) -> Result<IndexMap<String, i64>, InventaireImpossible> {
        let mut ordre: Vec<usize> = (0..self.contenu.chargeurs.len()).collect();
        ordre.sort_by_key(|&i| {
            self.contenu
                .chargeurs
                .get(i)
                .map(|c| (!c.pret, Reverse(c.cartouches)))
        });
        let mut garnies: IndexMap<String, i64> = IndexMap::new();
        for i in ordre {
            let Some(nom) = self.contenu.chargeurs.get(i).map(|c| c.arme.clone()) else {
                continue;
            };
            let arme = self.fiche(&nom).ok_or_else(|| arme_introuvable(&nom))?;
            let cle = calibre(arme);
            let dispo = self.contenu.vrac.get(&cle).copied().unwrap_or(0);
            let Some(c) = self.contenu.chargeurs.get_mut(i) else {
                continue;
            };
            let prises = (c.capacite - c.cartouches).min(dispo);
            if prises > 0 {
                c.cartouches += prises;
                *self.contenu.vrac.entry(cle).or_insert(0) -= prises;
                *garnies.entry(arme.nom.clone()).or_insert(0) += prises;
            }
        }
        Ok(garnies)
    }

    // --- Les malus et le résumé -----------------------------------------------------------------------------

    /// La surcharge (−20 en Athlétisme, Esquive, Discrétion), plus ce que le portage et le sac font peser.
    pub fn malus(&self, competence: &str) -> i32 {
        let mut total = if self.surcharge() && COMPETENCES_SURCHARGE.contains(&competence) {
            SURCHARGE
        } else {
            0
        };
        let malus = self
            .portages()
            .into_iter()
            .map(|p| p.malus)
            .chain(self.sacs(true).into_iter().map(|s| s.malus));
        for liste in malus {
            total += liste
                .iter()
                .filter(|(nom, _)| *nom == competence)
                .map(|(_, valeur)| valeur)
                .sum::<i32>();
        }
        total
    }

    /// L'inventaire, pour l'état du personnage et la commande « inventaire ».
    pub fn resume(&self) -> Resume {
        let objets = &self.contenu.objets;
        let surcharge = if self.surcharge() { " — surchargé" } else { "" };
        let mut portage: Vec<String> = self
            .noms(Some(Famille::Portage))
            .into_iter()
            .map(str::to_string)
            .collect();
        portage.extend(self.noms(Some(Famille::Sac)).into_iter().map(str::to_string));
        Resume {
            emplacements: format!("{} / {}{surcharge}", self.utilises(), self.capacite()),
            prets: objets.iter().filter(|o| o.pret).map(Objet::ligne).collect(),
            ranges: objets
                .iter()
                .filter(|o| !o.pret && !matches!(o.famille, Famille::Portage | Famille::Sac) && !o.portee())
                .map(Objet::ligne)
                .collect(),
            portes: objets.iter().filter(|o| o.portee()).map(Objet::ligne).collect(),
            portage,
            chargeurs: self
                .contenu
                .chargeurs
                .iter()
                .map(|c| {
                    format!(
                        "{} : {}/{}{}{}",
                        c.arme,
                        c.cartouches,
                        c.capacite,
                        if c.rapide { " (rapide)" } else { "" },
                        if c.pret { "" } else { ", rangé" }
                    )
                })
                .collect(),
            vrac: self
                .contenu
                .vrac
                .iter()
                .filter(|(_, n)| **n > 0)
                .map(|(cle, n)| (cle.clone(), *n))
                .collect(),
        }
    }
}

/// Le résumé de l'inventaire (`Inventaire.resume()` en Python), dans l'ordre de ses clés.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resume {
    /// « 4 / 10 », suivi de « — surchargé » s'il l'est.
    pub emplacements: String,
    pub prets: Vec<String>,
    pub ranges: Vec<String>,
    pub portes: Vec<String>,
    pub portage: Vec<String>,
    pub chargeurs: Vec<String>,
    pub vrac: IndexMap<String, i64>,
}

impl Resume {
    /// Le résumé en JSON, comme le `dict` de la 0.3.
    pub fn vers_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

// --- Ce que le combat demande aux munitions ----------------------------------------------------------------

/// Les munitions d'un combattant : l'inventaire d'un personnage, ou la réserve d'un PNJ (en Python, les deux
/// classes ont les mêmes méthodes).
pub trait Reserve {
    /// Vrai s'il reste un chargeur garni sous la main pour cette arme.
    fn a_un_chargeur_garni(&self, arme: &Arme) -> bool;
    /// Engage un chargeur garni ; rend le nombre de cartouches dans l'arme.
    fn changer_chargeur(&mut self, arme: &Arme, restant: i64) -> Result<i64, InventaireImpossible>;
    /// Le moyen de garnir sous la main.
    fn moyen_de_garnir(&self, arme: &Arme) -> Moyen;
    /// Garnit des cartouches ; rend (cartouches garnies, nouveau contenu de l'arme ou rien).
    fn garnir(
        &mut self,
        arme: &Arme,
        nombre: i64,
        dans_l_arme: Option<i64>,
    ) -> Result<(i64, Option<i64>), InventaireImpossible>;
    /// Le malus que l'équipement porté donne à cette compétence.
    fn malus(&self, competence: &str) -> i32;
}

impl Reserve for Inventaire<'_> {
    fn a_un_chargeur_garni(&self, arme: &Arme) -> bool {
        self.chargeur_garni(arme).is_some()
    }

    fn changer_chargeur(&mut self, arme: &Arme, restant: i64) -> Result<i64, InventaireImpossible> {
        Inventaire::changer_chargeur(self, arme, restant)
    }

    fn moyen_de_garnir(&self, arme: &Arme) -> Moyen {
        Inventaire::moyen_de_garnir(self, arme)
    }

    fn garnir(
        &mut self,
        arme: &Arme,
        nombre: i64,
        dans_l_arme: Option<i64>,
    ) -> Result<(i64, Option<i64>), InventaireImpossible> {
        Inventaire::garnir(self, arme, nombre, dans_l_arme)
    }

    fn malus(&self, competence: &str) -> i32 {
        Inventaire::malus(self, competence)
    }
}

/// Les munitions d'un PNJ : quelques chargeurs garnis et une boîte, sans inventaire à tenir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReservePnj {
    pub chargeurs_restants: Vec<i64>,
    pub cartouches: i64,
}

impl ReservePnj {
    /// `chargeurs` chargeurs garnis pour son arme (aucun pour une arme sans munitions), et une boîte.
    pub fn nouvelle(arme: Option<&Arme>, chargeurs: usize) -> Self {
        let capacite = arme
            .filter(|a| a.munitions.is_some())
            .and_then(Arme::chargeur)
            .map(|c| c.capacite);
        Self {
            chargeurs_restants: capacite.map_or_else(Vec::new, |c| vec![c; chargeurs]),
            cartouches: BOITE,
        }
    }
}

impl Reserve for ReservePnj {
    fn a_un_chargeur_garni(&self, _arme: &Arme) -> bool {
        !self.chargeurs_restants.is_empty()
    }

    fn changer_chargeur(&mut self, arme: &Arme, _restant: i64) -> Result<i64, InventaireImpossible> {
        self.chargeurs_restants
            .pop()
            .ok_or_else(|| impossible(format!("Plus de chargeur garni pour {}.", arme.nom)))
    }

    fn moyen_de_garnir(&self, _arme: &Arme) -> Moyen {
        Moyen::Main
    }

    fn garnir(
        &mut self,
        arme: &Arme,
        nombre: i64,
        dans_l_arme: Option<i64>,
    ) -> Result<(i64, Option<i64>), InventaireImpossible> {
        let contenu = dans_l_arme.unwrap_or(0);
        let capacite = arme.chargeur().map_or(0, |c| c.capacite);
        let garnies = nombre.min(self.cartouches).min(capacite - contenu);
        if garnies <= 0 {
            return Err(impossible(format!("Plus de cartouches pour {}.", arme.nom)));
        }
        self.cartouches -= garnies;
        Ok((garnies, Some(contenu + garnies)))
    }

    fn malus(&self, _competence: &str) -> i32 {
        0
    }
}

/// L'inventaire de départ (REGLES.md 13.4) : l'arme avec deux chargeurs garnis et une boîte de 20 (une arme qui se
/// garnit à la main : chargée, avec deux chargeurs rapides si c'est un revolver, et sa boîte), l'armure portée, les
/// objets du métier.
pub fn equipement_de_depart<'a>(
    perso: &'a mut Personnage,
    univers: &'a dyn Armurerie,
    arme: Option<&str>,
    armure: Option<&str>,
    objets: &[String],
) -> Result<Inventaire<'a>, InventaireImpossible> {
    Inventaire::creer(perso);
    let mut inventaire = Inventaire::new(perso, univers)?;
    if let Some(arme) = arme.filter(|a| !a.is_empty()) {
        let fiche = univers.arme(arme).ok_or_else(|| arme_introuvable(arme))?;
        let charge = if fiche.munitions.is_some() {
            capacite_de(fiche)?
        } else {
            0
        };
        let mut details = Dict::new();
        details.insert("charge".to_string(), Value::from(charge));
        inventaire.ajouter(arme, Famille::Arme, Some(true), details)?;
        if fiche.munitions.is_some() && !fiche.usage_unique {
            if a_chargeur(fiche) {
                inventaire.ajouter_chargeur(fiche, None, None)?; // le second : le premier est dans l'arme
            } else if fiche.categorie == "armes de poing" {
                inventaire.ajouter_chargeur(fiche, None, None)?;
                inventaire.ajouter_chargeur(fiche, None, None)?;
            }
            inventaire.ajouter_cartouches(fiche, BOITE)?;
        }
    }
    if let Some(armure) = armure.filter(|a| !a.is_empty()) {
        let mut details = Dict::new();
        details.insert("portee".to_string(), Value::Bool(true));
        inventaire.ajouter(armure, Famille::Armure, None, details)?;
    }
    for objet in objets {
        inventaire.ajouter(objet, Famille::Objet, None, Dict::new())?;
    }
    Ok(inventaire)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ressources;
    use serde_json::json;

    /// Les armes de l'univers cyberpunk étalon (celles que `charger_univers(CYBERPUNK)` connaît).
    fn cyberpunk() -> Vec<Arme> {
        let univers: Value = ressources::lire_univers("cyberpunk.json").unwrap();
        univers["armes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| Arme::depuis_json(a).unwrap())
            .collect()
    }

    fn arme<'u>(u: &'u [Arme], nom: &str) -> &'u Arme {
        u.arme(nom).unwrap()
    }

    /// Yuki, la Solo des tests Python : seuls son nom et sa Force comptent pour l'inventaire.
    fn yuki(force: i32) -> Personnage {
        let caracs = Caracteristique::TOUTES.into_iter().map(|c| (c, 50)).collect();
        let mut p = Personnage::nouveau("Yuki", "Solo", caracs, IndexMap::new(), "m", "l", "d");
        p.caracteristiques.insert(Caracteristique::Force, force);
        p
    }

    /// Les deux objets du métier que le brouillon des tests Python a tirés pour Yuki.
    fn objets_du_metier() -> Vec<String> {
        vec![
            "chargeurs de rechange".to_string(),
            "lunettes de vision nocturne".to_string(),
        ]
    }

    /// L'inventaire de départ de Yuki, comme `session(u, …)` dans les tests Python.
    fn depart<'a>(p: &'a mut Personnage, u: &'a dyn Armurerie, arme: &str) -> Inventaire<'a> {
        equipement_de_depart(p, u, Some(arme), Some("Gilet balistique"), &objets_du_metier()).unwrap()
    }

    fn details(valeur: Value) -> Dict {
        match valeur {
            Value::Object(d) => d,
            _ => Dict::new(),
        }
    }

    /// Le JSON dans l'ordre des clés : `Value` compare les objets sans tenir compte de l'ordre.
    fn texte(valeur: &Value) -> String {
        serde_json::to_string(valeur).unwrap()
    }

    fn inventaire_de(p: &Personnage) -> Value {
        Value::Object(p.inventaire.clone().unwrap())
    }

    fn cartouches(i: &Inventaire) -> Vec<i64> {
        i.chargeurs().iter().map(|c| c.cartouches).collect()
    }

    // Relevé sur la 0.3 : `Session(...).personnage.inventaire` pour `session(u)`.
    const DEPART: &str = r#"{"objets": [{"nom": "Pistolet lourd", "famille": "arme", "pret": true, "charge": 8},
        {"nom": "Gilet balistique", "famille": "armure", "pret": false, "portee": true},
        {"nom": "chargeurs de rechange", "famille": "objet", "pret": true},
        {"nom": "lunettes de vision nocturne", "famille": "objet", "pret": false}],
        "vrac": {"munitions de Pistolet lourd": 20},
        "chargeurs": [{"arme": "Pistolet lourd", "cartouches": 8, "capacite": 8, "pret": true, "rapide": false}]}"#;

    // --- L'équipement de départ -------------------------------------------------------------------------

    #[test]
    fn l_equipement_de_depart_entre_dans_l_inventaire() {
        let u = cyberpunk();
        let mut p = yuki(60);
        {
            let i = depart(&mut p, &u, "Pistolet lourd");
            assert_eq!(i.noms(Some(Famille::Arme)), ["Pistolet lourd"]);
            assert!(i.est_pret("Pistolet lourd").unwrap());
            let chargeurs: Vec<_> = i
                .chargeurs()
                .iter()
                .map(|c| (c.cartouches, c.capacite, c.rapide))
                .collect();
            assert_eq!(chargeurs, [(8, 8, false)]); // le second : le premier est dans l'arme
            assert_eq!(i.vrac().values().sum::<i64>(), 20);
            assert_eq!(
                i.trouver("Pistolet lourd", None).unwrap().details["charge"],
                json!(8)
            );
            assert!(i.trouver("Gilet balistique", None).unwrap().portee());
            assert_eq!(i.noms(Some(Famille::Objet)).len(), 2);
            assert_eq!(i.capacite(), 10); // 4 + Force 60 ÷ 10
            // l'arme 1, un chargeur 0,5, une boîte 0,5, deux objets 2 ; l'armure portée ne compte pas
            assert_eq!(i.utilises(), 4.0);
            assert!(!i.surcharge());
        }
        // la fiche, rendue par l'inventaire, porte le JSON de la 0.3 et le garde à la relecture
        let attendu: Value = serde_json::from_str(DEPART).unwrap();
        assert_eq!(texte(&inventaire_de(&p)), texte(&attendu));
        let relu = Personnage::depuis_json(&p.vers_json()).unwrap();
        assert_eq!(texte(&inventaire_de(&relu)), texte(&attendu));
    }

    #[test]
    fn un_revolver_part_avec_deux_chargeurs_rapides() {
        let u = cyberpunk();
        let mut p = yuki(60);
        let i = equipement_de_depart(&mut p, &u, Some("Revolver lourd"), None, &[]).unwrap();
        assert_eq!(i.vrac().values().sum::<i64>(), 20);
        assert_eq!(
            i.chargeurs().iter().map(|c| c.rapide).collect::<Vec<_>>(),
            [true, true]
        );
        assert!(!a_chargeur(arme(&u, "Revolver lourd")));
        drop(i);
        let attendu = json!({"objets": [{"nom": "Revolver lourd", "famille": "arme", "pret": true, "charge": 6}],
            "vrac": {"munitions de Revolver lourd": 20},
            "chargeurs": [{"arme": "Revolver lourd", "cartouches": 6, "capacite": 6, "pret": true, "rapide": true},
                {"arme": "Revolver lourd", "cartouches": 6, "capacite": 6, "pret": true, "rapide": true}]});
        assert_eq!(texte(&inventaire_de(&p)), texte(&attendu));
    }

    /// La partie inventaire de `test_un_personnage_sans_inventaire_joue_comme_avant` : sans inventaire, il n'y a
    /// rien à tenir (la session et le combat ne sont pas encore portés).
    #[test]
    fn un_personnage_sans_inventaire_n_en_a_pas() {
        let u = cyberpunk();
        let mut p = yuki(60);
        assert_eq!(
            Inventaire::new(&mut p, &u).err().unwrap().0,
            "Yuki n'a pas d'inventaire."
        );
        assert!(p.inventaire.is_none());
        Inventaire::creer(&mut p);
        assert_eq!(
            texte(&inventaire_de(&p)),
            r#"{"objets":[],"vrac":{},"chargeurs":[]}"#
        );
    }

    // --- Les emplacements, le portage, les sacs ---------------------------------------------------------

    #[test]
    fn les_emplacements_et_la_surcharge() {
        let u = cyberpunk();
        let mut p = yuki(35);
        let mut i = depart(&mut p, &u, "Pistolet lourd");
        assert_eq!(i.capacite(), 7);
        i.ajouter("Fusil d'assaut", Famille::Arme, None, Dict::new())
            .unwrap(); // 2 emplacements
        i.ajouter("Carabine", Famille::Arme, None, Dict::new()).unwrap(); // 2 de plus : 8 pour 7
        assert_eq!(i.utilises(), 8.0);
        assert!(i.surcharge());
        assert_eq!(
            (i.malus("Esquive"), i.malus("Discrétion"), i.malus("Persuasion")),
            (-20, -20, 0)
        );
        assert_eq!(i.resume().emplacements, "8 / 7 — surchargé");
        i.ajouter("Sac à dos de ville", Famille::Sac, None, Dict::new())
            .unwrap();
        assert_eq!(i.capacite(), 11);
        assert!(!i.surcharge());
        assert_eq!(i.malus("Esquive"), 0);
        let mut erreur = None;
        for _ in 0..12 {
            if let Err(e) = i.ajouter("Fusil à pompe", Famille::Arme, None, Dict::new()) {
                erreur = Some(e);
                break;
            }
        }
        // relevé sur la 0.3
        assert_eq!(
            erreur.unwrap().0,
            "Yuki ne peut pas porter autant : 24 emplacements, pour 11 (le double au plus)."
        );
        assert_eq!(i.noms(Some(Famille::Arme)).len(), 3 + 7); // le fusil de trop est reparti
        assert_eq!(i.resume().emplacements, "22 / 11 — surchargé");
    }

    #[test]
    fn trois_objets_sous_la_main_sans_equipement() {
        let u = cyberpunk();
        let mut p = yuki(60);
        let mut i = depart(&mut p, &u, "Pistolet lourd");
        // prêts : le pistolet (1), le chargeur (0,5) ; les deux objets du métier prennent les deux places restantes…
        // ou pas
        let prets: Vec<&str> = i
            .objets()
            .iter()
            .filter(|o| o.pret)
            .map(|o| o.nom.as_str())
            .collect();
        assert_eq!(prets.first(), Some(&"Pistolet lourd"));
        assert!(i.libre().objet >= 0.0);
        i.ajouter("Katana", Famille::Arme, None, Dict::new()).unwrap();
        assert!(!i.est_pret("Katana").unwrap()); // plus de place : il va dans le sac
        let e = i.preparer("Katana").unwrap_err();
        assert!(e.0.contains("Plus de place sous la main"), "{e}");
        i.ajouter("Holster", Famille::Portage, None, Dict::new()).unwrap(); // une place réservée à une arme à une main
        i.preparer("Katana").unwrap();
        assert!(i.est_pret("Katana").unwrap());
        let e = i
            .ajouter("Holster", Famille::Portage, None, Dict::new())
            .unwrap_err();
        assert!(e.0.contains("déjà un équipement de ce genre"), "{e}");
        // relevé sur la 0.3
        assert_eq!(
            i.libre(),
            Places {
                objet: 0.5,
                ..Places::default()
            }
        );
    }

    #[test]
    fn le_gilet_tactique_tient_les_chargeurs() {
        let u = cyberpunk();
        let mut p = yuki(60);
        let mut i = depart(&mut p, &u, "Pistolet lourd");
        let pistolet = arme(&u, "Pistolet lourd");
        for _ in 0..6 {
            i.ajouter_chargeur(pistolet, None, None).unwrap();
        }
        // sans gilet, tous ne tiennent pas sous la main (relevé sur la 0.3 : les deux premiers)
        let prets: Vec<bool> = i.chargeurs().iter().map(|c| c.pret).collect();
        assert_eq!(prets, [true, true, false, false, false, false, false]);
        i.ajouter("Gilet tactique moyen", Famille::Portage, None, Dict::new())
            .unwrap(); // + 4 places de petits objets
        for c in i.chargeurs_mut() {
            c.pret = true;
        }
        assert!(!i.prets_en_trop());
        i.retirer("Gilet tactique moyen", None).unwrap();
        // le surplus est retourné au sac
        assert!(!i.prets_en_trop());
        assert!(i.chargeurs().iter().filter(|c| c.pret).count() < 7);
        assert!(i.preparer("Gilet balistique").is_err()); // l'armure se porte
        assert_eq!(
            i.preparer("Gilet balistique").unwrap_err().0,
            "« Gilet balistique » se porte : il n'est ni prêt ni rangé."
        );
        drop(i);
        // relevé sur la 0.3 : les objets sont rangés d'abord (du dernier au premier), puis le dernier chargeur
        let inventaire = inventaire_de(&p);
        let objets_prets: Vec<bool> = inventaire["objets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["pret"].as_bool().unwrap())
            .collect();
        assert_eq!(objets_prets, [false, false, false, false]);
        let chargeurs_prets: Vec<bool> = inventaire["chargeurs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["pret"].as_bool().unwrap())
            .collect();
        assert_eq!(chargeurs_prets, [true, true, true, true, true, true, false]);
    }

    #[test]
    fn les_sacs() {
        let u = cyberpunk();
        let mut p = yuki(50);
        let mut i = depart(&mut p, &u, "Pistolet lourd");
        i.ajouter("Sac de randonnée", Famille::Sac, None, Dict::new())
            .unwrap();
        assert_eq!(i.capacite(), 9 + 10);
        assert_eq!(i.prets().objet, 3.0 + 2.0); // deux poches latérales
        assert_eq!(
            (i.malus("Esquive"), i.malus("Athlétisme"), i.malus("Discrétion")),
            (-10, -10, 0)
        );
        let e = i
            .ajouter("Sac à dos tactique", Famille::Sac, None, Dict::new())
            .unwrap_err();
        assert_eq!(e.0, "Yuki porte déjà un sac.");
        i.ajouter("Sacoche", Famille::Sac, None, Dict::new()).unwrap(); // en plus du sac à dos
        assert_eq!(i.capacite(), 9 + 10 + 2);
        i.ajouter("Gilet tactique lourd", Famille::Portage, None, Dict::new())
            .unwrap();
        assert_eq!(i.malus("Discrétion"), -10);
        // relevé sur la 0.3
        let resume = json!({"emplacements": "4 / 21", "prets": ["Pistolet lourd", "chargeurs de rechange"],
            "ranges": ["lunettes de vision nocturne"], "portes": ["Gilet balistique"],
            "portage": ["Gilet tactique lourd", "Sac de randonnée", "Sacoche"],
            "chargeurs": ["Pistolet lourd : 8/8"], "vrac": {"munitions de Pistolet lourd": 20}});
        assert_eq!(texte(&i.resume().vers_json()), texte(&resume));
        drop(i);
        let inventaire = inventaire_de(&p);
        let sacs = &inventaire["objets"];
        assert_eq!(
            texte(&sacs[4]),
            r#"{"nom":"Sac de randonnée","famille":"sac","pret":false,"porte":true}"#
        );
    }

    // --- Les munitions comptées -------------------------------------------------------------------------

    #[test]
    fn la_cadence_de_garnissage() {
        let main: Vec<i64> = [20, 49, 50, 74, 75, 99]
            .into_iter()
            .map(|v| cadence(v, Moyen::Main))
            .collect();
        assert_eq!(main, [3, 3, 5, 5, 7, 7]);
        let garnisseur: Vec<i64> = [40, 60, 80]
            .into_iter()
            .map(|v| cadence(v, Moyen::Garnisseur))
            .collect();
        assert_eq!(garnisseur, [6, 10, 14]);
        let lame: Vec<i64> = [40, 60, 80]
            .into_iter()
            .map(|v| cadence(v, Moyen::Lame))
            .collect();
        assert_eq!(lame, [10, 10, 15]);
    }

    /// La partie inventaire de `test_changer_de_chargeur_puis_garnir_a_la_main` (le budget d'actions du combat n'est
    /// pas encore porté) : `recharger` change de chargeur, `garnir` garnit à la main.
    #[test]
    fn changer_de_chargeur_puis_garnir_a_la_main() {
        let u = cyberpunk();
        let mut p = yuki(60);
        let mut i = depart(&mut p, &u, "Pistolet lourd");
        let pistolet = arme(&u, "Pistolet lourd");
        assert_eq!(i.changer_chargeur(pistolet, 3).unwrap(), 8); // le chargeur de rechange
        assert_eq!(cartouches(&i), [3]); // celui qu'on a retiré est gardé, entamé
        assert_eq!(i.changer_chargeur(pistolet, 0).unwrap(), 3); // le chargeur entamé : 3 cartouches
        assert_eq!(cartouches(&i), [0]);
        let e = i.changer_chargeur(pistolet, 0).unwrap_err();
        assert_eq!(
            e.0,
            "Plus de chargeur garni sous la main pour Pistolet lourd : il reste 20 cartouche(s) en vrac à garnir à la \
             main."
        );
        // Garnir à la main : 3 cartouches par action simple à moins de 50, + 2 avec l'action mineure
        let nombre = cadence(40, i.moyen_de_garnir(pistolet)) + BONUS_ACTION_MINEURE;
        assert_eq!(i.garnir(pistolet, nombre, None).unwrap(), (5, None));
        assert_eq!(cartouches(&i), [5]);
        assert_eq!(i.vrac().values().sum::<i64>(), 15);
        // un chargeur garni mais rangé : il faut d'abord le sortir (relevé sur la 0.3)
        i.chargeurs_mut()[0].pret = false;
        assert_eq!(
            i.changer_chargeur(pistolet, 0).unwrap_err().0,
            "Plus de chargeur garni sous la main pour Pistolet lourd (1 rangé(s) : il faut d'abord le sortir)."
        );
    }

    /// La partie inventaire de `test_un_tireur_expert_et_un_garnisseur`.
    #[test]
    fn un_tireur_expert_et_un_garnisseur() {
        let u = cyberpunk();
        let mut p = yuki(60);
        let mut i = depart(&mut p, &u, "Pistolet lourd");
        let pistolet = arme(&u, "Pistolet lourd");
        i.chargeurs_mut()[0].cartouches = 0;
        assert_eq!(i.moyen_de_garnir(pistolet), Moyen::Main);
        let nombre = cadence(80, i.moyen_de_garnir(pistolet));
        assert_eq!(i.garnir(pistolet, nombre, None).unwrap().0, 7); // 75 et plus : 7 à la main
        i.ajouter(GARNISSEUR, Famille::Outil, None, Dict::new()).unwrap();
        i.chargeurs_mut()[0].cartouches = 0;
        assert_eq!(i.moyen_de_garnir(pistolet), Moyen::Garnisseur);
        let nombre = cadence(80, i.moyen_de_garnir(pistolet));
        assert_eq!(nombre, 14);
        assert_eq!(i.garnir(pistolet, nombre, None).unwrap().0, 8); // le chargeur n'en tient que 8
    }

    /// La partie inventaire de `test_une_arme_sans_chargeur_se_garnit_directement`.
    #[test]
    fn une_arme_sans_chargeur_se_garnit_directement() {
        let u = cyberpunk();
        let mut p = yuki(60);
        let mut i = depart(&mut p, &u, "Fusil à pompe");
        let pompe = arme(&u, "Fusil à pompe");
        assert!(!a_chargeur(pompe));
        assert!(i.chargeurs().is_empty());
        // pas de chargeur : on garnit, 5 cartouches à 60
        let nombre = cadence(60, i.moyen_de_garnir(pompe));
        assert_eq!(i.garnir(pompe, nombre, Some(0)).unwrap(), (5, Some(5)));
        assert_eq!(i.garnir(pompe, nombre, Some(5)).unwrap(), (1, Some(6))); // l'arme est pleine
        assert_eq!(
            i.garnir(pompe, nombre, Some(6)).unwrap_err().0,
            "Fusil à pompe est déjà pleine."
        );
        i.vrac_mut().clear();
        assert_eq!(
            i.garnir(pompe, nombre, Some(0)).unwrap_err().0,
            "Plus de cartouches en vrac pour Fusil à pompe (munitions de Fusil à pompe)."
        );
    }

    #[test]
    fn la_lame_chargeur_se_consomme() {
        let u = cyberpunk();
        let mut p = yuki(60);
        let mut i = depart(&mut p, &u, "Fusil à pompe");
        i.ajouter(
            "Fusil d'assaut",
            Famille::Arme,
            None,
            details(json!({"charge": 0})),
        )
        .unwrap();
        let fusil = arme(&u, "Fusil d'assaut");
        i.ajouter_chargeur(fusil, Some(0), None).unwrap();
        i.ajouter_cartouches(fusil, 40).unwrap();
        i.ajouter(LAME, Famille::Outil, None, Dict::new()).unwrap();
        assert_eq!(i.moyen_de_garnir(fusil), Moyen::Lame);
        assert_eq!(
            i.garnir(fusil, cadence(40, Moyen::Lame), None).unwrap(),
            (10, None)
        );
        assert!(!i.a(LAME, None));
        assert_eq!(i.moyen_de_garnir(fusil), Moyen::Main);
        let garnies = i.regarnir_tout().unwrap();
        assert_eq!(
            garnies.into_iter().collect::<Vec<_>>(),
            [("Fusil d'assaut".to_string(), 20)]
        );
        assert_eq!(i.vrac()[&calibre(fusil)], 10);
        assert_eq!(
            i.garnir(fusil, 5, None).unwrap_err().0,
            "Aucun chargeur à garnir pour Fusil d'assaut : ils sont pleins."
        );
        // relevé sur la 0.3
        let resume = json!({"emplacements": "7.5 / 10", "prets": ["Fusil à pompe", "chargeurs de rechange"],
            "ranges": ["lunettes de vision nocturne", "Fusil d'assaut"], "portes": ["Gilet balistique"],
            "portage": [], "chargeurs": ["Fusil d'assaut : 30/30, rangé"],
            "vrac": {"munitions de Fusil à pompe": 20, "munitions de Fusil d'assaut": 10}});
        assert_eq!(texte(&i.resume().vers_json()), texte(&resume));
        drop(i);
        let attendu = json!({"objets": [
                {"nom": "Fusil à pompe", "famille": "arme", "pret": true, "charge": 6},
                {"nom": "Gilet balistique", "famille": "armure", "pret": false, "portee": true},
                {"nom": "chargeurs de rechange", "famille": "objet", "pret": true},
                {"nom": "lunettes de vision nocturne", "famille": "objet", "pret": false},
                {"nom": "Fusil d'assaut", "famille": "arme", "pret": false, "charge": 0}],
            "vrac": {"munitions de Fusil à pompe": 20, "munitions de Fusil d'assaut": 10},
            "chargeurs": [{"arme": "Fusil d'assaut", "cartouches": 30, "capacite": 30, "pret": false,
                "rapide": false}]});
        assert_eq!(texte(&inventaire_de(&p)), texte(&attendu));
    }

    /// Un chargeur rapide se vide dans le barillet : ce qui restait dans l'arme retourne au vrac (relevé sur la 0.3).
    #[test]
    fn un_chargeur_rapide_se_vide_dans_le_barillet() {
        let u = cyberpunk();
        let mut p = yuki(60);
        let mut i = equipement_de_depart(&mut p, &u, Some("Revolver lourd"), None, &[]).unwrap();
        let revolver = arme(&u, "Revolver lourd");
        assert_eq!(i.changer_chargeur(revolver, 2).unwrap(), 6);
        assert_eq!(cartouches(&i), [0, 6]);
        assert_eq!(i.vrac()["munitions de Revolver lourd"], 22);
        let resume = json!({"emplacements": "3 / 10", "prets": ["Revolver lourd"], "ranges": [], "portes": [],
            "portage": [], "chargeurs": ["Revolver lourd : 0/6 (rapide)", "Revolver lourd : 6/6 (rapide)"],
            "vrac": {"munitions de Revolver lourd": 22}});
        assert_eq!(texte(&i.resume().vers_json()), texte(&resume));
    }

    /// La partie réserve de `test_les_pnj_comptent_aussi_leurs_chargeurs` (la création de PNJ et le combat ne sont
    /// pas encore portés) : le ganger, armé d'un pistolet léger.
    #[test]
    fn les_pnj_comptent_aussi_leurs_chargeurs() {
        let u = cyberpunk();
        let pistolet = arme(&u, "Pistolet léger");
        let mut reserve = ReservePnj::nouvelle(Some(pistolet), CHARGEURS_DU_PNJ);
        assert_eq!(reserve.chargeurs_restants, [12, 12]);
        for attendu in [2, 1] {
            assert_eq!(reserve.chargeurs_restants.len(), attendu);
            assert!(reserve.a_un_chargeur_garni(pistolet));
            reserve.changer_chargeur(pistolet, 0).unwrap();
        }
        assert!(!reserve.a_un_chargeur_garni(pistolet));
        assert_eq!(
            reserve.changer_chargeur(pistolet, 0).unwrap_err().0,
            "Plus de chargeur garni pour Pistolet léger."
        );
        // garnir à la main, dans la boîte de 20
        assert_eq!(reserve.garnir(pistolet, 5, Some(10)).unwrap(), (2, Some(12)));
        assert_eq!(reserve.garnir(pistolet, 30, None).unwrap(), (12, Some(12)));
        assert_eq!(reserve.cartouches, 6);
        assert!(reserve.garnir(pistolet, 5, Some(12)).is_err());
        assert_eq!(
            (reserve.moyen_de_garnir(pistolet), reserve.malus("Esquive")),
            (Moyen::Main, 0)
        );
        assert!(
            ReservePnj::nouvelle(Some(arme(&u, "Katana")), 2)
                .chargeurs_restants
                .is_empty()
        );
        assert!(ReservePnj::nouvelle(None, 2).chargeurs_restants.is_empty());
    }

    // --- Les refus et les messages de la 0.3 ------------------------------------------------------------

    #[test]
    fn les_refus_ont_les_messages_de_la_0_3() {
        let u = cyberpunk();
        let mut p = yuki(35);
        let mut i = depart(&mut p, &u, "Pistolet lourd");
        assert_eq!(
            i.trouver("Rien", None).unwrap_err().0,
            "Yuki n'a pas « Rien ». Il porte : ['Pistolet lourd', 'Gilet balistique', 'chargeurs de rechange', \
             'lunettes de vision nocturne']."
        );
        i.ajouter("Sangle d'arme", Famille::Portage, None, Dict::new())
            .unwrap();
        assert!(
            i.trouver("Rien", None)
                .unwrap_err()
                .0
                .ends_with(r#""Sangle d'arme"]."#)
        );
        assert_eq!(
            Famille::lire("machin").unwrap_err().0,
            "Famille d'objet inconnue : « machin »."
        );
        assert_eq!(Famille::lire("sac").unwrap(), Famille::Sac);
        i.retirer("Sangle d'arme", Some(Famille::Portage)).unwrap();
        i.ajouter("Fusil d'assaut", Famille::Arme, None, Dict::new())
            .unwrap();
        i.ajouter("Carabine", Famille::Arme, None, Dict::new()).unwrap();
        assert_eq!(
            i.ajouter("Couteau", Famille::Arme, Some(true), Dict::new())
                .unwrap_err()
                .0,
            "Plus de place sous la main pour « Couteau » : range autre chose d'abord."
        );
        assert!(!i.a("Couteau", None));
        assert_eq!(
            i.ajouter("Arme inventée", Famille::Arme, None, Dict::new())
                .unwrap_err()
                .0,
            "Introuvable dans cet univers : arme « Arme inventée »."
        );
        // relevé sur la 0.3
        let resume = json!({"emplacements": "8 / 7 — surchargé", "prets": ["Pistolet lourd", "chargeurs de rechange"],
            "ranges": ["lunettes de vision nocturne", "Fusil d'assaut", "Carabine"], "portes": ["Gilet balistique"],
            "portage": [], "chargeurs": ["Pistolet lourd : 8/8"], "vrac": {"munitions de Pistolet lourd": 20}});
        assert_eq!(texte(&i.resume().vers_json()), texte(&resume));
    }

    /// Une sauvegarde de la 0.3 se relit et se réécrit à l'identique, détails libres compris, même sans rien changer.
    #[test]
    fn une_sauvegarde_de_la_0_3_se_reecrit_a_l_identique() {
        let u = cyberpunk();
        let mut p = yuki(60);
        let ecrit = json!({"objets": [
                {"nom": "Pistolet lourd", "famille": "arme", "pret": true, "charge": 2, "qualite": "usé",
                    "marque": true},
                {"nom": "Montre en or", "famille": "objet", "pret": false, "petit": true, "valeur": 300},
                {"nom": "Sacoche", "famille": "sac", "pret": false, "porte": false}],
            "vrac": {"munitions de Pistolet lourd": 0, ".45 ACP": 12},
            "chargeurs": [{"arme": "Pistolet lourd", "cartouches": 3, "capacite": 8, "pret": false,
                "rapide": false}]});
        p.inventaire = Some(details(ecrit.clone()));
        {
            let i = Inventaire::new(&mut p, &u).unwrap();
            assert_eq!(i.capacite(), 10); // la sacoche n'est pas portée
            assert_eq!(i.utilises(), 1.0 + 0.5 + 0.5 + 0.5);
            assert_eq!(i.resume().prets, ["Pistolet lourd (usé)"]);
            assert_eq!(i.resume().vrac.len(), 1);
        }
        assert_eq!(texte(&inventaire_de(&p)), texte(&ecrit));
        // une arme que l'univers ne connaît pas est refusée, comme la 0.3 qui plantait en la chargeant
        p.inventaire = Some(details(
            json!({"objets": [{"nom": "Fusil plasma", "famille": "arme", "pret": true}],
            "vrac": {}, "chargeurs": []}),
        ));
        assert!(Inventaire::new(&mut p, &u).is_err());
    }

    #[test]
    fn la_reserve_d_un_personnage_est_son_inventaire() {
        let u = cyberpunk();
        let mut p = yuki(60);
        let mut i = depart(&mut p, &u, "Pistolet lourd");
        let pistolet = arme(&u, "Pistolet lourd");
        let reserve: &mut dyn Reserve = &mut i;
        assert!(reserve.a_un_chargeur_garni(pistolet));
        assert_eq!(reserve.changer_chargeur(pistolet, 0).unwrap(), 8);
        assert!(!reserve.a_un_chargeur_garni(pistolet));
        assert_eq!(reserve.garnir(pistolet, 3, None).unwrap(), (3, None));
        assert_eq!(reserve.malus("Esquive"), 0);
    }
}
