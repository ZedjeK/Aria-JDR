//! Le monde qui vit (REGLES.md 14.3 à 14.7) : la carte, les factions, le contrôle des quartiers, les mêlées, la
//! réputation du joueur et les événements.
//!
//! L'état du monde est rangé tel quel dans la sauvegarde (le champ `monde`), sous la forme JSON de la 0.3. Le code
//! tire tout : la carte à la création de la campagne, puis les attaques et leur résultat au fil des jours. Le MJ ne
//! décide de rien ici ; il reçoit les nouvelles et les raconte.
//!
//! Une campagne d'avant ce module n'a pas de monde (`None`) : elle se joue comme avant, sans carte.
//!
//! Les dés sont tirés dans le même ordre que le moteur Python : avec la même graine, la même carte, les mêmes
//! mêlées et les mêmes événements. Les clés que d'autres modules rangent dans le monde (lieux, offres de mission,
//! trame…) sont gardées telles quelles.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::des::Des;
use crate::personnage::Dict;
use crate::ressources;

// --- Les constantes des règles --------------------------------------------------------------------------

/// La taille de la carte selon le cadre : nom, districts, quartiers (de… à…), factions.
pub const TAILLES: [(&str, usize, (usize, usize), usize); 3] = [
    ("bourg", 1, (3, 4), 3),
    ("ville", 3, (8, 10), 5),
    ("mégapole", 6, (18, 20), 8),
];

pub const GANG: &str = "gang";
pub const CORPORATION: &str = "corporation";
pub const AUTORITES: &str = "autorités";
pub const SYNDICAT: &str = "syndicat ou guilde";
pub const MILICE: &str = "milice ou culte";
/// Les types de faction.
pub const TYPES: [&str; 5] = [GANG, CORPORATION, AUTORITES, SYNDICAT, MILICE];
/// Les types hors la loi.
pub const HORS_LA_LOI: [&str; 2] = [GANG, MILICE];

pub const CONTROLE_MAX: i32 = 10;
/// Le contrôle d'un quartier qui vient de changer de mains.
pub const CONTROLE_PRISE: i32 = 5;
/// Le bonus maximal de chaque camp, dans une mêlée.
pub const BONUS_MAX: i32 = 3;
/// Un écart de dés de 5 ou plus déplace 2 points.
pub const ECART_DOUBLE: i32 = 5;
pub const ATTAQUE: &str = "attaque";
pub const DEFENSE: &str = "défense";

/// Les nouvelles données au MJ d'un coup.
pub const NOUVELLES_AU_MJ: usize = 3;
/// Les entrées du journal gardées dans la sauvegarde.
pub const JOURNAL_MAX: usize = 200;

/// Ce qu'un clan prépare sans le joueur, quand son dé de préparation tombe sur 5 ou 6.
pub const PREPARATIFS_ATTAQUE: [&str; 4] = [
    "un repérage des lieux",
    "un complice à l'intérieur",
    "un sabotage la veille",
    "un arrivage d'armes",
];
pub const PREPARATIFS_DEFENSE: [&str; 4] = [
    "des barricades",
    "des guetteurs sur les toits",
    "un piège dans la rue principale",
    "un brouillage des communications",
];

// Les effets d'un événement : une liste fermée, que le moteur sait appliquer (REGLES.md 14.7)
pub const PRIX_PLUS: &str = "prix+";
pub const PRIX_MOINS: &str = "prix-";
pub const FERME: &str = "boutiques fermées";
pub const CACHES_VIDEES: &str = "caches vidées";
pub const BARRAGE: &str = "barrage";
pub const PATROUILLES: &str = "patrouilles";
pub const PANNE: &str = "panne";
pub const TRAQUE: &str = "ils te cherchent";
pub const CONTROLE_PLUS: &str = "contrôle+";
pub const CONTROLE_MOINS: &str = "contrôle-";
pub const MELEE_ATTAQUE: &str = "mêlée attaque+";
pub const MELEE_DEFENSE: &str = "mêlée défense+";
/// Les effets qu'une table d'événements peut porter (« » : aucun effet chiffré).
pub const EFFETS: [&str; 12] = [
    "",
    PRIX_PLUS,
    PRIX_MOINS,
    FERME,
    CACHES_VIDEES,
    BARRAGE,
    PATROUILLES,
    PANNE,
    CONTROLE_PLUS,
    CONTROLE_MOINS,
    MELEE_ATTAQUE,
    MELEE_DEFENSE,
];
/// Les catégories de prix qu'un événement peut déplacer.
pub const CATEGORIES: [&str; 6] = ["armes", "armures", "munitions", "soins", "services", "tout"];
/// La durée maximale d'un événement, en jours.
pub const DUREE_MAX: i64 = 7;
/// Les paliers, dans un sens ou dans l'autre, quand plusieurs événements s'ajoutent.
pub const DECALAGE_MAX: i32 = 2;
/// 1 chance sur 3, dans un quartier dont le maître recherche le joueur.
pub const CHANCE_TRAQUE: u32 = 3;
pub const PERIODES: [&str; 3] = ["le matin", "l'après-midi", "la nuit"];
/// Les dernières nouvelles montrées par la commande « monde ».
pub const JOURNAL_DU_JOUEUR: usize = 15;

/// Les catégories comme les écrit Python (un tuple), dans le message de `verifier_tables`.
const CATEGORIES_EN_PYTHON: &str = "('armes', 'armures', 'munitions', 'soins', 'services', 'tout')";

/// Ce que le type du maître change dans son quartier (REGLES.md 14.5) : le commerce, la sécurité, et la place
/// forte du district qu'il domine.
pub fn couleurs(type_: &str) -> Option<(&'static str, &'static str, &'static str)> {
    match type_ {
        GANG => Some((
            "marché noir ouvert",
            "pas de police ; racket et bagarres",
            "un tripot",
        )),
        CORPORATION => Some((
            "le matériel courant un palier plus cher",
            "contrôles d'identité, armes visibles interdites",
            "une clinique privée",
        )),
        AUTORITES => Some((
            "pas de marché noir ni de receleur",
            "patrouilles ; une arme sortie attire la police",
            "un tribunal",
        )),
        SYNDICAT => Some((
            "réparations et services un palier moins cher",
            "calme tant qu'on paie sa part",
            "un atelier",
        )),
        MILICE => Some((
            "peu de boutiques, troc",
            "étrangers surveillés, couvre-feu",
            "une armurerie",
        )),
        _ => None,
    }
}

/// Ce que les règles du monde ne permettent pas : le message est renvoyé tel quel au MJ.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct MondeImpossible(pub String);

fn impossible(message: impl Into<String>) -> MondeImpossible {
    MondeImpossible(message.into())
}

fn quartier_inconnu(nom: &str) -> MondeImpossible {
    impossible(format!("Quartier inconnu : « {nom} »."))
}

// --- La réputation et les échelles -----------------------------------------------------------------------

/// Ce qu'une faction pense du joueur, du pire au meilleur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Reputation {
    #[serde(rename = "recherché")]
    Recherche,
    #[serde(rename = "hostile")]
    Hostile,
    #[serde(rename = "neutre")]
    Neutre,
    #[serde(rename = "ami")]
    Ami,
    #[serde(rename = "membre")]
    Membre,
}

impl Reputation {
    /// Les crans, du pire au meilleur.
    pub const TOUTES: [Reputation; 5] = [
        Reputation::Recherche,
        Reputation::Hostile,
        Reputation::Neutre,
        Reputation::Ami,
        Reputation::Membre,
    ];

    /// Le nom du cran, tel qu'il s'écrit dans les sauvegardes.
    pub fn valeur(self) -> &'static str {
        match self {
            Reputation::Recherche => "recherché",
            Reputation::Hostile => "hostile",
            Reputation::Neutre => "neutre",
            Reputation::Ami => "ami",
            Reputation::Membre => "membre",
        }
    }

    /// Le cran d'après son nom.
    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUTES.into_iter().find(|r| r.valeur() == valeur)
    }

    fn rang(self) -> usize {
        self as usize
    }
}

/// L'échelle d'une nouvelle ou d'un événement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Echelle {
    #[serde(rename = "quartier")]
    Quartier,
    #[serde(rename = "ville")]
    Ville,
    #[serde(rename = "monde")]
    Monde,
}

impl Echelle {
    /// Les échelles, de la plus petite à la plus grande.
    pub const TOUTES: [Echelle; 3] = [Echelle::Quartier, Echelle::Ville, Echelle::Monde];

    /// Le nom de l'échelle, tel qu'il s'écrit dans les sauvegardes.
    pub fn valeur(self) -> &'static str {
        match self {
            Echelle::Quartier => "quartier",
            Echelle::Ville => "ville",
            Echelle::Monde => "monde",
        }
    }

    /// L'échelle d'après son nom.
    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUTES.into_iter().find(|e| e.valeur() == valeur)
    }

    /// Le poids d'une nouvelle de cette échelle : les plus grandes passent d'abord.
    pub fn poids(self) -> i32 {
        match self {
            Echelle::Quartier => 1,
            Echelle::Ville => 2,
            Echelle::Monde => 3,
        }
    }
}

// --- L'état du monde -------------------------------------------------------------------------------------

/// Une faction : son type, son chef, sa rivale désignée (« » : aucune).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Faction {
    #[serde(rename = "type")]
    pub type_: String,
    #[serde(default)]
    pub chef: String,
    #[serde(default)]
    pub rivale: String,
    /// Les clés que d'autres modules y rangent.
    #[serde(flatten)]
    pub autres: Dict,
}

/// Ce que le joueur engage dans une mêlée annoncée : son camp, son préparatif, son combat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Joueur {
    pub camp: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preparatif: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combat: Option<i32>,
}

/// Un quartier de la carte.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Quartier {
    pub district: String,
    pub voisins: Vec<String>,
    pub maitre: String,
    pub controle: i32,
    /// Le jour de la prochaine attaque ; `None` : le quartier n'est pas disputé.
    #[serde(default)]
    pub attaque: Option<i64>,
    #[serde(default)]
    pub attaquant: Option<String>,
    /// La mêlée est annoncée au joueur (la clé n'est écrite que si c'est vrai, comme en Python).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub annoncee: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joueur: Option<Joueur>,
    /// Les clés que d'autres modules y rangent.
    #[serde(flatten)]
    pub autres: Dict,
}

/// Une entrée du journal du monde.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntreeJournal {
    pub jour: i64,
    pub echelle: Echelle,
    pub lieu: String,
    pub texte: String,
    #[serde(default)]
    pub factions: Vec<String>,
    /// La sorte de nouvelle : « mêlée », « annonce », l'effet d'un événement ou « événement ».
    #[serde(default)]
    pub genre: String,
}

/// Un événement qui dure encore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvenementEnCours {
    pub texte: String,
    pub effet: String,
    pub categorie: String,
    pub echelle: Echelle,
    pub lieu: String,
    /// Le jour où il s'efface.
    pub fin: i64,
}

/// L'état du monde, tel qu'il est rangé dans la sauvegarde.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Monde {
    pub districts: IndexMap<String, Vec<String>>,
    pub quartiers: IndexMap<String, Quartier>,
    pub factions: IndexMap<String, Faction>,
    pub reputation: IndexMap<String, Reputation>,
    /// Le quartier où se trouve le joueur.
    pub ici: String,
    #[serde(default)]
    pub journal: Vec<EntreeJournal>,
    /// Les entrées du journal déjà données au MJ.
    #[serde(default)]
    pub lu: usize,
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub en_cours: Vec<EvenementEnCours>,
    /// Les numéros des événements déjà tombés, par échelle.
    #[serde(default)]
    pub vus: IndexMap<Echelle, Vec<usize>>,
    /// Le jour du prochain événement, par échelle.
    #[serde(default)]
    pub evenements: IndexMap<Echelle, i64>,
    /// Les clés que d'autres modules rangent dans le monde (lieux, offres, trame…).
    #[serde(flatten)]
    pub autres: Dict,
}

impl Monde {
    /// Relit un monde écrit en JSON (par ce moteur ou par la 0.3).
    pub fn depuis_json(valeur: &Value) -> Result<Self, serde_json::Error> {
        Monde::deserialize(valeur)
    }

    /// Le monde en JSON, comme le dict de la 0.3.
    pub fn vers_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

// --- La bibliothèque -------------------------------------------------------------------------------------

/// Les noms d'un genre : districts, quartiers, factions (par type) et chefs, et la taille de sa carte.
#[derive(Debug, Clone, Deserialize)]
pub struct NomsDuGenre {
    pub taille: String,
    pub districts: Vec<String>,
    pub quartiers: Vec<String>,
    pub factions: IndexMap<String, Vec<String>>,
    pub chefs: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct BibliothequeMonde {
    generique: NomsDuGenre,
    genres: IndexMap<String, NomsDuGenre>,
}

fn bibliotheque() -> Result<&'static BibliothequeMonde, MondeImpossible> {
    static CACHE: OnceLock<Result<BibliothequeMonde, String>> = OnceLock::new();
    CACHE
        .get_or_init(|| ressources::lire_bibliotheque("monde.json").map_err(|e| e.to_string()))
        .as_ref()
        .map_err(|e| impossible(e.clone()))
}

/// Les noms de districts, de quartiers, de factions et de chefs du genre ; ceux du jeu générique sinon.
pub fn noms_du_genre(genre: &str) -> Result<&'static NomsDuGenre, MondeImpossible> {
    let b = bibliotheque()?;
    Ok(b.genres.get(genre).unwrap_or(&b.generique))
}

const CONTRACTIONS: [(&str, &str); 8] = [
    ("à le ", "au "),
    ("à les ", "aux "),
    ("de le ", "du "),
    ("de les ", "des "),
    ("À le ", "Au "),
    ("À les ", "Aux "),
    ("De le ", "Du "),
    ("De les ", "Des "),
];

/// Un caractère de mot, comme `\w` des expressions régulières de Python.
fn de_mot(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Remplace `motif` là où il commence un mot (`\bmotif` en Python).
fn remplacer_en_debut_de_mot(texte: &str, motif: &str, remplacement: &str) -> String {
    let mut sortie = String::with_capacity(texte.len());
    let mut precedent: Option<char> = None;
    let mut reste = texte;
    while let Some(c) = reste.chars().next() {
        match reste.strip_prefix(motif) {
            Some(suite) if !precedent.is_some_and(de_mot) => {
                sortie.push_str(remplacement);
                precedent = motif.chars().last();
                reste = suite;
            }
            _ => {
                sortie.push(c);
                precedent = Some(c);
                reste = &reste[c.len_utf8()..];
            }
        }
    }
    sortie
}

/// « à le Canal noir » → « au Canal noir », « de les Chromés » → « des Chromés » : les noms de la carte portent
/// leur article.
pub fn contracter(texte: &str) -> String {
    CONTRACTIONS
        .iter()
        .fold(texte.to_string(), |t, (motif, remplacement)| {
            remplacer_en_debut_de_mot(&t, motif, remplacement)
        })
}

/// « à » devant un nom de la carte, contracté.
pub fn a(nom: &str) -> String {
    contracter(&format!("à {nom}"))
}

/// « de » devant un nom de la carte, contracté.
pub fn de(nom: &str) -> String {
    contracter(&format!("de {nom}"))
}

fn faces(nombre: usize) -> u32 {
    u32::try_from(nombre).unwrap_or(u32::MAX)
}

/// L'indice tiré par un dé à `longueur` faces (`longueur` > 0).
fn indice(des: &mut Des, longueur: usize) -> usize {
    let tirage = des.lancer(faces(longueur)) as usize;
    tirage.saturating_sub(1).min(longueur.saturating_sub(1))
}

/// Un élément d'une liste, tiré avec un dé à autant de faces ; `None` (sans lancer) si la liste est vide.
pub fn choisir<'a, T>(des: &mut Des, liste: &'a [T]) -> Option<&'a T> {
    if liste.is_empty() {
        return None;
    }
    let i = indice(des, liste.len());
    liste.get(i)
}

/// La liste mélangée aux dés : un dé à n faces pour le premier, à n − 1 pour le suivant…
pub fn melanger<T: Clone>(des: &mut Des, liste: &[T]) -> Vec<T> {
    let mut reste = liste.to_vec();
    let mut tire = Vec::with_capacity(reste.len());
    while !reste.is_empty() {
        let i = indice(des, reste.len());
        tire.push(reste.remove(i));
    }
    tire
}

fn tries<'a>(noms: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut liste: Vec<String> = noms.cloned().collect();
    liste.sort();
    liste
}

// --- La création de la carte -----------------------------------------------------------------------------

/// Les nombres de la carte d'un cadre : districts, quartiers (de… à…), factions.
pub fn taille(nom: &str) -> Option<(usize, (usize, usize), usize)> {
    TAILLES
        .iter()
        .find(|(n, ..)| *n == nom)
        .map(|(_, d, q, f)| (*d, *q, *f))
}

fn relier(voisins: &mut IndexMap<String, BTreeSet<String>>, a: &str, b: &str) {
    if a != b {
        if let Some(v) = voisins.get_mut(a) {
            v.insert(b.to_string());
        }
        if let Some(v) = voisins.get_mut(b) {
            v.insert(a.to_string());
        }
    }
}

/// Tire la carte d'une campagne : ses districts, ses quartiers et leurs voisins, ses factions, leurs rivales et
/// leurs territoires, d'un seul tenant. Le joueur commence neutre partout. `taille` : celle du genre si `None`.
pub fn creer(des: &mut Des, genre: &str, taille_voulue: Option<&str>) -> Result<Monde, MondeImpossible> {
    let noms = noms_du_genre(genre)?;
    let nom_taille = taille_voulue.filter(|t| !t.is_empty()).unwrap_or(&noms.taille);
    let (nb_districts, (mini, maxi), nb_factions) = taille(nom_taille)
        .ok_or_else(|| impossible(format!("Taille de carte inconnue : « {nom_taille} ».")))?;
    let nb_quartiers = mini + des.lancer(faces(maxi - mini + 1)) as usize - 1;
    let districts: Vec<String> = melanger(des, &noms.districts)
        .into_iter()
        .take(nb_districts)
        .collect();
    let quartiers: Vec<String> = melanger(des, &noms.quartiers)
        .into_iter()
        .take(nb_quartiers)
        .collect();

    // Les quartiers répartis entre les districts, à parts presque égales
    let mut carte: IndexMap<String, Vec<String>> = IndexMap::new();
    let mut debut = 0;
    for (i, district) in districts.iter().enumerate() {
        let nombre = nb_quartiers / nb_districts + usize::from(i < nb_quartiers % nb_districts);
        let bornes = debut.min(quartiers.len())..(debut + nombre).min(quartiers.len());
        carte.insert(
            district.clone(),
            quartiers.get(bornes).unwrap_or_default().to_vec(),
        );
        debut += nombre;
    }

    // Les voisins : une boucle dans chaque district, et un passage d'un district au suivant
    let mut voisins: IndexMap<String, BTreeSet<String>> =
        quartiers.iter().map(|q| (q.clone(), BTreeSet::new())).collect();
    for membres in carte.values() {
        for paire in membres.windows(2) {
            if let [a, b] = paire {
                relier(&mut voisins, a, b);
            }
        }
        if membres.len() > 2
            && let (Some(dernier), Some(premier)) = (membres.last(), membres.first())
        {
            relier(&mut voisins, dernier, premier);
        }
    }
    for (i, district) in districts.iter().enumerate() {
        if nb_districts > 1 && (i + 1 < nb_districts || nb_districts > 2) {
            let dernier = carte.get(district).and_then(|m| m.last());
            let suivant = districts.get((i + 1) % nb_districts);
            let premier = suivant.and_then(|d| carte.get(d)).and_then(|m| m.first());
            if let (Some(dernier), Some(premier)) = (dernier, premier) {
                let (dernier, premier) = (dernier.clone(), premier.clone());
                relier(&mut voisins, &dernier, &premier);
            }
        }
    }

    // Les factions : toujours des autorités si le genre en a, puis des types tirés
    let mut reserve: IndexMap<String, Vec<String>> = IndexMap::new();
    for (type_, liste) in &noms.factions {
        if !liste.is_empty() {
            reserve.insert(type_.clone(), melanger(des, liste));
        }
    }
    let mut chefs = melanger(des, &noms.chefs);
    let mut factions: IndexMap<String, Faction> = IndexMap::new();
    if reserve.get(AUTORITES).is_some_and(|n| !n.is_empty()) {
        ajouter_faction(&mut factions, &mut reserve, &mut chefs, AUTORITES);
    }
    while factions.len() < nb_factions {
        let types = tries(reserve.iter().filter(|(_, n)| !n.is_empty()).map(|(t, _)| t));
        let Some(type_) = choisir(des, &types).cloned() else {
            break;
        };
        ajouter_faction(&mut factions, &mut reserve, &mut chefs, &type_);
    }
    let ordre = melanger(des, &tries(factions.keys()));
    for paire in ordre.chunks(2) {
        if let [a, b] = paire {
            if let Some(f) = factions.get_mut(a) {
                f.rivale = b.clone();
            }
            if let Some(f) = factions.get_mut(b) {
                f.rivale = a.clone();
            }
        }
    }
    if ordre.len() % 2 == 1
        && let Some((dernier, autres)) = ordre.split_last()
        && let Some(rivale) = choisir(des, autres)
        && let Some(f) = factions.get_mut(dernier)
    {
        f.rivale = rivale.clone();
    }

    // Les territoires : chaque faction part d'un quartier et s'étend de proche en proche
    let mut maitres: IndexMap<String, String> = melanger(des, &quartiers)
        .into_iter()
        .zip(ordre.iter().cloned())
        .collect();
    while maitres.len() < quartiers.len() {
        let avant = maitres.len();
        for faction in &ordre {
            let libres: BTreeSet<&String> = maitres
                .iter()
                .filter(|(_, m)| *m == faction)
                .filter_map(|(q, _)| voisins.get(q))
                .flatten()
                .filter(|v| !maitres.contains_key(*v))
                .collect();
            let libres: Vec<String> = libres.into_iter().cloned().collect();
            if let Some(choix) = choisir(des, &libres) {
                maitres.insert(choix.clone(), faction.clone());
            }
        }
        if maitres.len() == avant {
            break; // sûreté : une carte qui ne tient pas d'un seul tenant (Python tournerait sans fin)
        }
    }

    let mut table_quartiers = IndexMap::new();
    for nom in &quartiers {
        let district = carte
            .iter()
            .find(|(_, m)| m.contains(nom))
            .map(|(d, _)| d.clone());
        let quartier = Quartier {
            district: district.unwrap_or_default(),
            voisins: voisins
                .get(nom)
                .map(|v| v.iter().cloned().collect())
                .unwrap_or_default(),
            maitre: maitres.get(nom).cloned().unwrap_or_default(),
            controle: 3 + des.lancer(5) as i32,
            attaque: None,
            attaquant: None,
            annoncee: false,
            joueur: None,
            autres: Dict::new(),
        };
        table_quartiers.insert(nom.clone(), quartier);
    }
    let reputation = factions.keys().map(|f| (f.clone(), Reputation::Neutre)).collect();
    let ici = choisir(des, &quartiers).cloned().unwrap_or_default();
    let mut etat = Monde {
        districts: carte,
        quartiers: table_quartiers,
        factions,
        reputation,
        ici,
        journal: Vec::new(),
        lu: 0,
        genre: genre.to_string(),
        en_cours: Vec::new(),
        vus: IndexMap::new(),
        evenements: IndexMap::new(),
        autres: Dict::new(),
    };
    planifier(&mut etat, des, 1);
    for echelle in Echelle::TOUTES {
        let jours = delai(&etat, des, echelle);
        etat.evenements.insert(echelle, 1 + jours);
    }
    Ok(etat)
}

/// Ajoute une faction du type, tirée de la réserve, avec un chef s'il en reste.
fn ajouter_faction(
    factions: &mut IndexMap<String, Faction>,
    reserve: &mut IndexMap<String, Vec<String>>,
    chefs: &mut Vec<String>,
    type_: &str,
) {
    let chef = chefs.pop().unwrap_or_default();
    if let Some(nom) = reserve.get_mut(type_).and_then(Vec::pop) {
        let faction = Faction {
            type_: type_.to_string(),
            chef,
            rivale: String::new(),
            autres: Dict::new(),
        };
        factions.insert(nom, faction);
    }
}

// --- Qui est hostile à qui, qui domine quoi --------------------------------------------------------------

/// Deux factions se battent si l'une est la rivale désignée de l'autre, si ce sont deux bandes hors la loi, ou si
/// l'une est hors la loi et l'autre représente les autorités.
pub fn hostiles(etat: &Monde, a: &str, b: &str) -> bool {
    if a == b {
        return false;
    }
    let (Some(fa), Some(fb)) = (etat.factions.get(a), etat.factions.get(b)) else {
        return false;
    };
    if fa.rivale == b || fb.rivale == a {
        return true;
    }
    let hors_la_loi = |t: &str| HORS_LA_LOI.contains(&t);
    let (ta, tb) = (fa.type_.as_str(), fb.type_.as_str());
    (hors_la_loi(ta) && hors_la_loi(tb))
        || ((ta == AUTORITES || tb == AUTORITES) && (hors_la_loi(ta) || hors_la_loi(tb)))
}

/// Les factions hostiles qui tiennent un quartier voisin : celles qui peuvent l'attaquer (triées).
pub fn attaquants(etat: &Monde, quartier: &str) -> Vec<String> {
    let Some(q) = etat.quartiers.get(quartier) else {
        return Vec::new();
    };
    let possibles: BTreeSet<&String> = q
        .voisins
        .iter()
        .filter_map(|v| etat.quartiers.get(v))
        .map(|v| &v.maitre)
        .filter(|m| hostiles(etat, &q.maitre, m))
        .collect();
    possibles.into_iter().cloned().collect()
}

/// Le quartier peut-il être attaqué ?
pub fn dispute(etat: &Monde, quartier: &str) -> bool {
    !attaquants(etat, quartier).is_empty()
}

/// La faction qui tient plus de la moitié des quartiers du district ; `None` : la guerre y est ouverte.
pub fn domine(etat: &Monde, district: &str) -> Option<String> {
    let membres = etat.districts.get(district)?;
    let mut compte: IndexMap<&str, usize> = IndexMap::new();
    for q in membres.iter().filter_map(|q| etat.quartiers.get(q)) {
        *compte.entry(q.maitre.as_str()).or_default() += 1;
    }
    let (faction, nombre) = compte.into_iter().max_by(|x, y| (x.1, x.0).cmp(&(y.1, y.0)))?;
    (nombre * 2 > membres.len()).then(|| faction.to_string())
}

/// Chaque quartier disputé a sa prochaine attaque, 1d3 jours plus tard, et son attaquant ; un quartier qui n'est
/// plus disputé n'en a plus.
pub fn planifier(etat: &mut Monde, des: &mut Des, jour: i64) {
    for nom in tries(etat.quartiers.keys()) {
        let possibles = attaquants(etat, &nom);
        let Some(q) = etat.quartiers.get_mut(&nom) else {
            continue;
        };
        if possibles.is_empty() {
            q.attaque = None;
            q.attaquant = None;
            q.annoncee = false;
        } else if q.attaque.is_none() {
            q.attaque = Some(jour + i64::from(des.lancer(3)));
            q.attaquant = choisir(des, &possibles).cloned();
        } else if !q.attaquant.as_ref().is_some_and(|a| possibles.contains(a)) {
            q.attaquant = choisir(des, &possibles).cloned();
        }
    }
}

// --- La réputation ---------------------------------------------------------------------------------------

/// Ce que la faction pense du joueur (neutre si elle ne le connaît pas).
pub fn reputation(etat: &Monde, faction: &str) -> Reputation {
    etat.reputation
        .get(faction)
        .copied()
        .unwrap_or(Reputation::Neutre)
}

/// Monte (`sens` > 0) ou baisse d'un cran. On ne devient pas membre en montant : cela se demande (voir
/// [`entrer`]). Aider une faction baisse d'un cran sa rivale désignée (si `rivale`). Renvoie les changements, en
/// clair.
pub fn bouger_reputation(etat: &mut Monde, faction: &str, sens: i32, rivale: bool) -> Vec<String> {
    let avant = reputation(etat, faction);
    let rang = avant.rang();
    let rang = if sens > 0 {
        if avant == Reputation::Membre {
            rang
        } else {
            (rang + 1).min(Reputation::Ami.rang())
        }
    } else {
        rang.saturating_sub(1)
    };
    let apres = Reputation::TOUTES.get(rang).copied().unwrap_or(avant);
    etat.reputation.insert(faction.to_string(), apres);
    let mut changements = Vec::new();
    if apres != avant {
        changements.push(format!("{faction} : {} → {}", avant.valeur(), apres.valeur()));
    }
    let autre = etat
        .factions
        .get(faction)
        .map(|f| f.rivale.clone())
        .unwrap_or_default();
    if sens > 0 && rivale && !autre.is_empty() {
        changements.extend(bouger_reputation(etat, &autre, -1, false));
    }
    changements
}

/// Le joueur devient membre : il faut être ami, et avoir réussi la mission d'entrée.
pub fn entrer(etat: &mut Monde, faction: &str) -> Result<String, MondeImpossible> {
    if reputation(etat, faction) != Reputation::Ami {
        return Err(impossible(format!(
            "Pour entrer chez {faction}, il faut d'abord y être ami."
        )));
    }
    etat.reputation.insert(faction.to_string(), Reputation::Membre);
    Ok(format!("{faction} : ami → membre"))
}

// --- Le journal du monde ---------------------------------------------------------------------------------

/// Note une nouvelle au journal (qui garde les [`JOURNAL_MAX`] dernières) et la renvoie.
pub fn noter(
    etat: &mut Monde,
    jour: i64,
    echelle: Echelle,
    lieu: &str,
    texte: &str,
    factions: &[String],
    genre: &str,
) -> EntreeJournal {
    let entree = EntreeJournal {
        jour,
        echelle,
        lieu: lieu.to_string(),
        texte: texte.to_string(),
        factions: factions.to_vec(),
        genre: genre.to_string(),
    };
    etat.journal.push(entree.clone());
    let en_trop = etat.journal.len().saturating_sub(JOURNAL_MAX);
    if en_trop > 0 {
        etat.journal.drain(..en_trop);
        etat.lu = etat.lu.saturating_sub(en_trop);
    }
    entree
}

fn touche_le_joueur(etat: &Monde, entree: &EntreeJournal) -> bool {
    let district = etat.quartiers.get(&etat.ici).map(|q| q.district.as_str());
    entree.lieu == etat.ici
        || Some(entree.lieu.as_str()) == district
        || entree
            .factions
            .iter()
            .any(|f| reputation(etat, f) != Reputation::Neutre)
}

/// Les nouvelles que le MJ n'a pas encore reçues, les plus importantes d'abord : la plus grande échelle, puis ce
/// qui touche le joueur, puis le plus récent. Les autres restent dans le journal.
pub fn nouvelles(etat: &mut Monde, maximum: usize) -> Vec<String> {
    let mut fraiches: Vec<EntreeJournal> = etat.journal.get(etat.lu..).map(<[_]>::to_vec).unwrap_or_default();
    etat.lu = etat.journal.len();
    fraiches.sort_by_key(|e| {
        (
            std::cmp::Reverse(e.echelle.poids()),
            !touche_le_joueur(etat, e),
            std::cmp::Reverse(e.jour),
        )
    });
    fraiches
        .iter()
        .take(maximum)
        .map(|e| format!("Jour {} — {}", e.jour, e.texte))
        .collect()
}

// --- Les mêlées ------------------------------------------------------------------------------------------

/// Une mêlée jouée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Melee {
    pub quartier: String,
    pub attaquant: String,
    pub defenseur: String,
    pub de_attaque: i32,
    pub de_defense: i32,
    pub bonus_attaque: i32,
    pub bonus_defense: i32,
    /// Ce que le quartier a gagné (défense victorieuse) ou perdu (attaque victorieuse).
    pub points: i32,
    pub pris: bool,
    pub controle: i32,
    /// Ce que chaque camp avait préparé.
    #[serde(default)]
    pub raisons: Vec<String>,
    #[serde(default)]
    pub reputation: Vec<String>,
}

impl Melee {
    /// Le camp qui l'a emporté ; `None` : sans vainqueur.
    pub fn vainqueur(&self) -> Option<&str> {
        if self.points < 0 || self.pris {
            Some(&self.attaquant)
        } else if self.points > 0 {
            Some(&self.defenseur)
        } else {
            None
        }
    }
}

/// Les préparatifs qu'un clan peut faire dans ce camp.
pub fn preparatifs(camp: &str) -> &'static [&'static str] {
    if camp == ATTAQUE {
        &PREPARATIFS_ATTAQUE
    } else {
        &PREPARATIFS_DEFENSE
    }
}

fn bonus_du_clan(des: &mut Des, camp: &str, raisons: &mut Vec<String>) -> i32 {
    let jet = des.lancer(6) as i32;
    if jet < 5 {
        return 0;
    }
    if let Some(preparatif) = choisir(des, preparatifs(camp)) {
        raisons.push(format!("{camp} : {preparatif}"));
    }
    jet - 4
}

/// La mêlée d'un quartier attaqué : 1d10 contre 1d10, avec les bonus de chaque camp (plafonnés à +3). Le vainqueur
/// déplace 1 point de contrôle, 2 si l'écart est de 5 ou plus ; à 0, le quartier change de mains et repart à 5. Ce
/// que le joueur a préparé ou gagné l'arme au poing compte pour son camp. `jour` : celui de l'attaque si `None`.
pub fn resoudre(
    etat: &mut Monde,
    des: &mut Des,
    quartier: &str,
    jour: Option<i64>,
) -> Result<Melee, MondeImpossible> {
    let q = etat
        .quartiers
        .get_mut(quartier)
        .ok_or_else(|| quartier_inconnu(quartier))?;
    let Some(attaquant) = q.attaquant.clone() else {
        return Err(impossible(format!("{quartier} n'est pas attaqué.")));
    };
    let defenseur = q.maitre.clone();
    let district = q.district.clone();
    let jour = jour.or(q.attaque).unwrap_or(0);
    let joueur = q.joueur.take();

    let mut raisons = Vec::new();
    let dominant = domine(etat, &district);
    let mut bonus_attaque =
        i32::from(dominant.as_deref() == Some(&attaquant)) + bonus_du_clan(des, ATTAQUE, &mut raisons);
    let mut bonus_defense =
        i32::from(dominant.as_deref() == Some(&defenseur)) + bonus_du_clan(des, DEFENSE, &mut raisons);
    for (effet, camp) in [(MELEE_ATTAQUE, ATTAQUE), (MELEE_DEFENSE, DEFENSE)] {
        for e in en_cours(etat, Some(quartier), Some(effet)) {
            if camp == ATTAQUE {
                bonus_attaque += 1;
            } else {
                bonus_defense += 1;
            }
            raisons.push(format!("{camp} : {}", e.texte));
        }
    }
    if let Some(j) = &joueur {
        let apport = j.preparatif.unwrap_or(0) + j.combat.unwrap_or(0);
        if j.camp == ATTAQUE {
            bonus_attaque += apport;
        } else if j.camp == DEFENSE {
            bonus_defense += apport;
        }
    }
    let bonus_attaque = bonus_attaque.min(BONUS_MAX);
    let bonus_defense = bonus_defense.min(BONUS_MAX);
    let de_attaque = des.lancer(10) as i32;
    let de_defense = des.lancer(10) as i32;
    let ecart = (de_attaque + bonus_attaque) - (de_defense + bonus_defense);
    let points = if ecart == 0 {
        0
    } else {
        (if ecart.abs() >= ECART_DOUBLE { 2 } else { 1 }) * (if ecart > 0 { -1 } else { 1 })
    };

    let q = etat
        .quartiers
        .get_mut(quartier)
        .ok_or_else(|| quartier_inconnu(quartier))?;
    let mut pris = false;
    let texte = if points < 0 {
        q.controle += points;
        if q.controle <= 0 {
            q.maitre = attaquant.clone();
            q.controle = CONTROLE_PRISE;
            pris = true;
            format!(
                "Mêlée {} : le quartier change de mains, victoire {} sur {defenseur}.",
                a(quartier),
                de(&attaquant)
            )
        } else {
            format!(
                "Mêlée {} : avantage {} ; le quartier reste {}.",
                a(quartier),
                a(&attaquant),
                a(&defenseur)
            )
        }
    } else if points > 0 {
        q.controle = CONTROLE_MAX.min(q.controle + points);
        format!(
            "Mêlée {} : l'attaque {} est repoussée par {defenseur}.",
            a(quartier),
            de(&attaquant)
        )
    } else {
        format!(
            "Mêlée {} entre {attaquant} et {defenseur} : sans vainqueur.",
            a(quartier)
        )
    };
    let mut melee = Melee {
        quartier: quartier.to_string(),
        attaquant: attaquant.clone(),
        defenseur: defenseur.clone(),
        de_attaque,
        de_defense,
        bonus_attaque,
        bonus_defense,
        points,
        pris,
        controle: q.controle,
        raisons,
        reputation: Vec::new(),
    };
    if let Some(j) = joueur {
        // S'en mêler se paie : le camp d'en face s'en souvient, le sien aussi s'il a gagné
        let (sien, autre) = if j.camp == ATTAQUE {
            (&attaquant, &defenseur)
        } else {
            (&defenseur, &attaquant)
        };
        if melee.vainqueur() == Some(sien.as_str()) {
            melee.reputation.extend(bouger_reputation(etat, sien, 1, false));
        }
        melee.reputation.extend(bouger_reputation(etat, autre, -1, true));
    }
    noter(
        etat,
        jour,
        Echelle::Quartier,
        quartier,
        &texte,
        &[attaquant, defenseur],
        "mêlée",
    );
    if let Some(q) = etat.quartiers.get_mut(quartier) {
        q.attaque = None;
        q.attaquant = None;
        q.annoncee = false;
    }
    planifier(etat, des, jour);
    Ok(melee)
}

/// Le joueur sait-il qu'on va se battre ici ? La veille s'il est membre d'un des deux camps ; le jour même s'il y
/// est ami, ou s'il se trouve dans le quartier.
fn prevenu(etat: &Monde, quartier: &str, jour: i64) -> bool {
    let Some(q) = etat.quartiers.get(quartier) else {
        return false;
    };
    let Some(attaque) = q.attaque else {
        return false;
    };
    let delai = attaque - jour;
    let crans = [
        reputation(etat, &q.maitre),
        q.attaquant
            .as_deref()
            .map_or(Reputation::Neutre, |f| reputation(etat, f)),
    ];
    (crans.contains(&Reputation::Membre) && delai <= 1)
        || ((crans.contains(&Reputation::Ami) || quartier == etat.ici) && delai <= 0)
}

/// Les quartiers où une mêlée est annoncée au joueur, et pas encore jouée (triés).
pub fn melees_annoncees(etat: &Monde) -> Vec<String> {
    tries(
        etat.quartiers
            .iter()
            .filter(|(_, q)| q.annoncee)
            .map(|(nom, _)| nom),
    )
}

/// Fait vivre la carte jusqu'à ce jour : les attaques dont la date est passée sont jouées, dans l'ordre. Une
/// mêlée dont le joueur est prévenu est d'abord annoncée, et attend la fin de sa journée : il peut s'y préparer ou
/// s'y battre. Renvoie les mêlées jouées.
pub fn avancer(etat: &mut Monde, des: &mut Des, jour: i64) -> Vec<Melee> {
    let mut jouees = Vec::new();
    let debut = etat.journal.len();
    for _ in 0..2000 {
        // borne de sûreté : chaque mêlée repousse la suivante d'un jour au moins
        let due = etat
            .quartiers
            .iter()
            .filter_map(|(nom, q)| {
                let attaque = q.attaque?;
                (attaque < jour || (attaque == jour && !prevenu(etat, nom, jour)))
                    .then(|| (attaque, nom.clone()))
            })
            .min();
        let Some((_, nom)) = due else {
            break;
        };
        match resoudre(etat, des, &nom, None) {
            Ok(melee) => jouees.push(melee),
            Err(_) => break, // une attaque sans attaquant : un état incohérent, que Python refuserait aussi
        }
    }
    for nom in tries(etat.quartiers.keys()) {
        let annonce = etat.quartiers.get(&nom).and_then(|q| {
            let attaque = q.attaque?;
            (!q.annoncee && prevenu(etat, &nom, jour))
                .then(|| (attaque, q.attaquant.clone(), q.maitre.clone()))
        });
        let Some((attaque, attaquant, maitre)) = annonce else {
            continue;
        };
        if let Some(q) = etat.quartiers.get_mut(&nom) {
            q.annoncee = true;
        }
        let quand = if attaque <= jour { "aujourd'hui" } else { "demain" };
        let attaquant = attaquant.unwrap_or_default();
        let texte = format!(
            "Une attaque {} se prépare contre {nom}, quartier {} : c'est pour {quand}.",
            de(&attaquant),
            de(&maitre)
        );
        noter(
            etat,
            jour,
            Echelle::Quartier,
            &nom,
            &texte,
            &[attaquant, maitre],
            "annonce",
        );
    }
    vivre_les_evenements(etat, des, jour);
    let debut = debut.min(etat.journal.len()); // le journal a pu être raccourci entre-temps
    if let Some(recentes) = etat.journal.get_mut(debut..) {
        recentes.sort_by_key(|e| e.jour);
    }
    jouees
}

// --- Les événements (REGLES.md 14.7) ---------------------------------------------------------------------

/// Un événement d'une table : son texte (`{lieu}`, `{maitre}`), son effet, sa catégorie de prix, sa durée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeleEvenement {
    pub t: String,
    #[serde(default)]
    pub e: Option<String>,
    #[serde(default)]
    pub c: Option<String>,
    #[serde(default)]
    pub d: Option<i64>,
}

/// Les tables d'un genre, par échelle (« quartier », « ville », « monde »).
type Tables = IndexMap<String, Vec<ModeleEvenement>>;

#[derive(Debug, Deserialize)]
struct TablesEvenements {
    generique: Tables,
    genres: IndexMap<String, Tables>,
}

fn tables_evenements() -> Result<&'static TablesEvenements, String> {
    static CACHE: OnceLock<Result<TablesEvenements, String>> = OnceLock::new();
    CACHE
        .get_or_init(|| ressources::lire_bibliotheque("evenements.json").map_err(|e| e.to_string()))
        .as_ref()
        .map_err(Clone::clone)
}

/// Les événements du genre à cette échelle ; ceux du jeu générique si le genre n'a pas encore les siens.
pub fn table(genre: &str, echelle: Echelle) -> &'static [ModeleEvenement] {
    let Ok(b) = tables_evenements() else {
        return &[];
    };
    let tables = b.genres.get(genre).unwrap_or(&b.generique);
    tables.get(echelle.valeur()).map_or(&[], Vec::as_slice)
}

/// Les tables d'événements sont-elles jouables ? (vide si oui)
pub fn verifier_tables() -> Vec<String> {
    let b = match tables_evenements() {
        Ok(b) => b,
        Err(e) => return vec![e],
    };
    let mut erreurs = Vec::new();
    let toutes =
        std::iter::once(("générique", &b.generique)).chain(b.genres.iter().map(|(n, t)| (n.as_str(), t)));
    for (nom, tables) in toutes {
        for echelle in Echelle::TOUTES {
            for (i, e) in tables.get(echelle.valeur()).into_iter().flatten().enumerate() {
                let ou = format!("{nom}, {} n° {}", echelle.valeur(), i + 1);
                let effet = e.e.as_deref();
                if !effet.is_some_and(|x| EFFETS.contains(&x)) {
                    erreurs.push(format!("{ou} : effet inconnu « {} ».", effet.unwrap_or("None")));
                }
                if matches!(effet, Some(PRIX_PLUS | PRIX_MOINS))
                    && !e.c.as_deref().is_some_and(|c| CATEGORIES.contains(&c))
                {
                    erreurs.push(format!(
                        "{ou} : un effet de prix porte sur une catégorie de {CATEGORIES_EN_PYTHON}."
                    ));
                }
                if !(1..=DUREE_MAX).contains(&e.d.unwrap_or(0)) {
                    erreurs.push(format!("{ou} : une durée de 1 à {DUREE_MAX} jours."));
                }
                if echelle == Echelle::Monde && (e.t.contains("{lieu}") || e.t.contains("{maitre}")) {
                    erreurs.push(format!("{ou} : un événement du monde n'a ni lieu ni maître."));
                }
            }
        }
    }
    erreurs
}

/// Dans combien de jours tombera le prochain événement : 1d5 pour le quartier (deux fois plus vite si son district
/// est en guerre ouverte), 1d20 pour la ville, 2d20 pour le monde.
pub fn delai(etat: &Monde, des: &mut Des, echelle: Echelle) -> i64 {
    match echelle {
        Echelle::Quartier => {
            let jours = i64::from(des.lancer(5));
            let district = etat
                .quartiers
                .get(&etat.ici)
                .map(|q| q.district.as_str())
                .unwrap_or_default();
            let guerre = domine(etat, district).is_none();
            if guerre { (jours + 1).div_euclid(2) } else { jours }
        }
        Echelle::Ville => i64::from(des.lancer(20)),
        Echelle::Monde => i64::from(des.lancer(20)) + i64::from(des.lancer(20)),
    }
}

fn quartiers_de(etat: &Monde, echelle: Echelle, lieu: &str) -> Vec<String> {
    match echelle {
        Echelle::Quartier => vec![lieu.to_string()],
        Echelle::Ville => etat.districts.get(lieu).cloned().unwrap_or_default(),
        Echelle::Monde => tries(etat.quartiers.keys()),
    }
}

/// « le matin » → « Le matin » (`str.capitalize` de Python).
fn capitaliser(texte: &str) -> String {
    let mut lettres = texte.chars();
    match lettres.next() {
        Some(premiere) => premiere
            .to_uppercase()
            .chain(lettres.as_str().to_lowercase().chars())
            .collect(),
        None => String::new(),
    }
}

fn minuscule_initiale(texte: &str) -> String {
    let mut lettres = texte.chars();
    match lettres.next() {
        Some(premiere) => premiere.to_lowercase().chain(lettres).collect(),
        None => String::new(),
    }
}

/// Tire un événement qui n'est pas encore tombé à cette échelle, l'applique, et le note au journal. Dans un
/// quartier dont le maître recherche le joueur, une fois sur trois, ce sont ses hommes qui arrivent. `None` : la
/// table est vide (jamais avec la bibliothèque du jeu).
pub fn tirer_evenement(
    etat: &mut Monde,
    des: &mut Des,
    echelle: Echelle,
    jour: i64,
) -> Option<EntreeJournal> {
    let ici = etat.ici.clone();
    let lieu = match echelle {
        Echelle::Quartier => ici.clone(),
        Echelle::Ville => choisir(des, &tries(etat.districts.keys()))?.clone(),
        Echelle::Monde => String::new(),
    };
    let maitre = match echelle {
        Echelle::Quartier => etat.quartiers.get(&ici).map(|q| q.maitre.clone()),
        Echelle::Ville => domine(etat, &lieu),
        Echelle::Monde => None,
    };
    let maitre = maitre.filter(|m| !m.is_empty());
    let periode = *choisir(des, &PERIODES)?;
    let traque = echelle == Echelle::Quartier
        && maitre
            .as_deref()
            .is_some_and(|m| reputation(etat, m) == Reputation::Recherche)
        && des.lancer(CHANCE_TRAQUE) == 1;
    let modele = if traque {
        ModeleEvenement {
            t: "Les hommes de {maitre} ont retrouvé sa trace : ils le cherchent à {lieu}.".to_string(),
            e: Some(TRAQUE.to_string()),
            c: None,
            d: Some(1),
        }
    } else {
        let lignes = table(&etat.genre, echelle);
        let vus = etat.vus.entry(echelle).or_default();
        let mut restants: Vec<usize> = (0..lignes.len()).filter(|i| !vus.contains(i)).collect();
        if restants.is_empty() {
            // toute la table est tombée : on la reprend
            vus.clear();
            restants = (0..lignes.len()).collect();
        }
        let numero = *choisir(des, &restants)?;
        vus.push(numero);
        lignes.get(numero)?.clone()
    };
    let texte = contracter(&modele.t.replace("{lieu}", &lieu).replace(
        "{maitre}",
        maitre.as_deref().unwrap_or("ceux qui tiennent la rue"),
    ));
    let effet = modele.e.clone().unwrap_or_default();
    let duree = modele.d.unwrap_or(0);
    if effet == CONTROLE_PLUS || effet == CONTROLE_MOINS {
        // un coup porté au maître, sans jamais lui prendre le quartier
        let pas = if effet == CONTROLE_PLUS { 1 } else { -1 };
        for nom in quartiers_de(etat, echelle, &lieu) {
            if let Some(q) = etat.quartiers.get_mut(&nom) {
                q.controle = (q.controle + pas).clamp(1, CONTROLE_MAX);
            }
        }
    } else if !effet.is_empty() {
        etat.en_cours.push(EvenementEnCours {
            texte: texte.clone(),
            effet: effet.clone(),
            categorie: modele.c.clone().unwrap_or_default(),
            echelle,
            lieu: lieu.clone(),
            fin: jour + duree,
        });
    } else if duree > 1 {
        // sans effet chiffré, mais il dure : le MJ doit savoir qu'il est encore là
        etat.en_cours.push(EvenementEnCours {
            texte: texte.clone(),
            effet: String::new(),
            categorie: String::new(),
            echelle,
            lieu: lieu.clone(),
            fin: jour + duree,
        });
    }
    let phrase = format!("{}, {}", capitaliser(periode), minuscule_initiale(&texte));
    let factions: Vec<String> = maitre.into_iter().collect();
    let genre = if effet.is_empty() {
        "événement"
    } else {
        effet.as_str()
    };
    Some(noter(etat, jour, echelle, &lieu, &phrase, &factions, genre))
}

/// Fait tomber les événements dont la date est arrivée, tire la date des suivants, et oublie ceux qui sont finis.
pub fn vivre_les_evenements(etat: &mut Monde, des: &mut Des, jour: i64) {
    for echelle in Echelle::TOUTES {
        if !etat.evenements.contains_key(&echelle) {
            let jours = delai(etat, des, echelle);
            etat.evenements.insert(echelle, jour + jours);
        }
        while let Some(prochain) = etat.evenements.get(&echelle).copied().filter(|p| *p <= jour) {
            tirer_evenement(etat, des, echelle, prochain);
            let jours = delai(etat, des, echelle);
            etat.evenements.insert(echelle, prochain + jours);
        }
    }
    etat.en_cours.retain(|e| e.fin > jour);
}

/// Les événements qui pèsent en ce moment sur un quartier (celui du joueur si `None`) : les siens, ceux de son
/// district, ceux du monde ; seulement ceux qui ont cet effet, si `effet` est donné.
pub fn en_cours<'a>(
    etat: &'a Monde,
    quartier: Option<&str>,
    effet: Option<&str>,
) -> Vec<&'a EvenementEnCours> {
    let nom = quartier.filter(|q| !q.is_empty()).unwrap_or(&etat.ici);
    let district = etat.quartiers.get(nom).map(|q| q.district.as_str());
    etat.en_cours
        .iter()
        .filter(|e| {
            (e.echelle == Echelle::Monde || e.lieu == nom || Some(e.lieu.as_str()) == district)
                && effet.is_none_or(|x| e.effet == x)
        })
        .collect()
}

/// De combien de paliers les événements en cours déplacent les prix de cette catégorie, là où est le joueur.
pub fn decalage(etat: &Monde, categorie: &str) -> i32 {
    let total: i32 = en_cours(etat, None, None)
        .into_iter()
        .filter(|e| {
            (e.effet == PRIX_PLUS || e.effet == PRIX_MOINS)
                && (e.categorie == categorie || e.categorie == "tout")
        })
        .map(|e| if e.effet == PRIX_PLUS { 1 } else { -1 })
        .sum();
    total.clamp(-DECALAGE_MAX, DECALAGE_MAX)
}

/// Le premier événement en cours qui a cet effet là où est le joueur : son texte, ou `None`.
pub fn raison(etat: &Monde, effet: &str) -> Option<String> {
    en_cours(etat, None, Some(effet)).first().map(|e| e.texte.clone())
}

// --- Ce que le maître du quartier change (REGLES.md 14.5 et 14.6) ----------------------------------------

/// Les règles du commerce là où est le joueur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commerce {
    /// Pourquoi on ne le sert pas ; `None` : on le sert.
    pub refus: Option<String>,
    pub sans_receleur: bool,
    /// Les paliers de plus sur le neuf.
    pub neuf: i32,
    /// Les paliers de plus (ou de moins) sur les services.
    pub services: i32,
    /// Le marchandage se fait en « amical ».
    pub amical: bool,
}

fn maitre_d_ici(etat: &Monde) -> &str {
    etat.quartiers
        .get(&etat.ici)
        .map(|q| q.maitre.as_str())
        .unwrap_or_default()
}

fn type_de<'a>(etat: &'a Monde, faction: &str) -> &'a str {
    etat.factions
        .get(faction)
        .map(|f| f.type_.as_str())
        .unwrap_or_default()
}

fn district_d_ici(etat: &Monde) -> &str {
    etat.quartiers
        .get(&etat.ici)
        .map(|q| q.district.as_str())
        .unwrap_or_default()
}

/// Les règles du commerce là où est le joueur : un refus (boutiques fermées, vendeurs hostiles), pas de receleur
/// chez les autorités, le neuf plus cher chez une corporation, les services moins chers chez un syndicat, et un
/// marchandage en « amical » chez une faction amie.
pub fn commerce(etat: &Monde) -> Commerce {
    let maitre = maitre_d_ici(etat);
    let (type_, cran) = (type_de(etat, maitre), reputation(etat, maitre));
    let mut refus = raison(etat, FERME);
    if refus.is_none() && matches!(cran, Reputation::Hostile | Reputation::Recherche) {
        refus = Some(format!(
            "Le quartier est {}, où il passe pour un ennemi : les vendeurs ne le servent pas.",
            a(maitre)
        ));
    }
    Commerce {
        refus,
        sans_receleur: type_ == AUTORITES,
        neuf: i32::from(type_ == CORPORATION),
        services: if type_ == SYNDICAT { -1 } else { 0 },
        amical: matches!(cran, Reputation::Ami | Reputation::Membre),
    }
}

/// Le joueur est-il logé sans payer ? Oui s'il est membre de la faction qui domine le district où il vit.
pub fn loge(etat: &Monde) -> bool {
    domine(etat, district_d_ici(etat)).is_some_and(|d| reputation(etat, &d) == Reputation::Membre)
}

/// Ce qui barre le passage au joueur là où il est : un événement, ou la faction dominante qui lui est hostile.
/// `None` : il circule librement.
pub fn barrage(etat: &Monde) -> Option<String> {
    if let Some(evenement) = raison(etat, BARRAGE).filter(|t| !t.is_empty()) {
        return Some(evenement);
    }
    let dominant = domine(etat, district_d_ici(etat))?;
    matches!(
        reputation(etat, &dominant),
        Reputation::Hostile | Reputation::Recherche
    )
    .then(|| {
        format!(
            "Les barrages du district sont {}, où il passe pour un ennemi : un test ou un pot-de-vin.",
            a(&dominant)
        )
    })
}

/// Les dernières nouvelles, pour le joueur, et ce qui dure encore là où il est.
pub fn journal(etat: &Monde, maximum: usize) -> Vec<String> {
    // Comme journal[-maximum:] en Python : 0 donne tout le journal.
    let debut = if maximum == 0 {
        0
    } else {
        etat.journal.len().saturating_sub(maximum)
    };
    let mut lignes: Vec<String> = etat
        .journal
        .get(debut..)
        .unwrap_or_default()
        .iter()
        .map(|e| format!("Jour {} — {}", e.jour, e.texte))
        .collect();
    if lignes.is_empty() {
        lignes.push("Rien à signaler.".to_string());
    }
    let actuels = en_cours(etat, None, None);
    if !actuels.is_empty() {
        lignes.push(format!("En ce moment {} :", a(&etat.ici)));
        lignes.extend(actuels.iter().map(|e| format!("  {}", e.texte)));
    }
    lignes
}

// --- Le joueur dans une mêlée ----------------------------------------------------------------------------

/// Un texte comme l'écrit `repr` de Python (« 'B' », ou « "l'Arche" » s'il contient une apostrophe).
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
            c => sortie.push(c),
        }
    }
    sortie.push(guillemet);
    sortie
}

/// La part du joueur dans la mêlée annoncée de ce quartier, créée à son premier choix de camp ; refusée si aucune
/// mêlée n'y est annoncée, ou s'il a déjà choisi l'autre camp (`_melee_du_joueur`, que l'outil melee appelle avant
/// tout test).
pub fn melee_du_joueur<'a>(
    etat: &'a mut Monde,
    quartier: &str,
    camp: &str,
) -> Result<&'a mut Joueur, MondeImpossible> {
    if !etat.quartiers.get(quartier).is_some_and(|q| q.annoncee) {
        let annoncees = melees_annoncees(etat);
        let liste = if annoncees.is_empty() {
            "aucune".to_string()
        } else {
            format!(
                "[{}]",
                annoncees
                    .iter()
                    .map(|q| repr_texte(q))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        return Err(impossible(format!(
            "Aucune mêlée n'est annoncée à {quartier}. Annoncées : {liste}."
        )));
    }
    if camp != ATTAQUE && camp != DEFENSE {
        return Err(impossible(format!("Le camp : « {ATTAQUE} » ou « {DEFENSE} ».")));
    }
    let q = etat
        .quartiers
        .get_mut(quartier)
        .ok_or_else(|| quartier_inconnu(quartier))?;
    let joueur = q.joueur.get_or_insert_with(|| Joueur {
        camp: camp.to_string(),
        preparatif: None,
        combat: None,
    });
    if joueur.camp != camp {
        return Err(impossible(format!(
            "Il a déjà choisi son camp dans cette mêlée : {}.",
            joueur.camp
        )));
    }
    Ok(joueur)
}

/// Le préparatif du joueur, un seul par mêlée : +1, +2 ou +3 au dé de son camp (0 s'il a raté son test).
pub fn preparer(etat: &mut Monde, quartier: &str, camp: &str, bonus: i32) -> Result<(), MondeImpossible> {
    let joueur = melee_du_joueur(etat, quartier, camp)?;
    if joueur.preparatif.is_some() {
        return Err(impossible(
            "Un seul préparatif par mêlée : il a déjà préparé celle-ci.",
        ));
    }
    joueur.preparatif = Some(bonus);
    Ok(())
}

/// Le joueur s'est battu dans la mêlée : +2 au dé de son camp s'il a gagné, −2 s'il a perdu ou fui.
pub fn se_battre(
    etat: &mut Monde,
    quartier: &str,
    camp: &str,
    victoire: bool,
) -> Result<(), MondeImpossible> {
    melee_du_joueur(etat, quartier, camp)?.combat = Some(if victoire { 2 } else { -2 });
    Ok(())
}

/// Les deux camps d'une mêlée : l'attaquant et le maître du quartier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Camps {
    #[serde(rename = "attaque")]
    pub attaque: Option<String>,
    #[serde(rename = "défense")]
    pub defense: String,
}

/// Qui attaque le quartier, et qui le défend ; `None` : quartier inconnu.
pub fn camps(etat: &Monde, quartier: &str) -> Option<Camps> {
    let q = etat.quartiers.get(quartier)?;
    Some(Camps {
        attaque: q.attaquant.clone(),
        defense: q.maitre.clone(),
    })
}

// --- Ce que le joueur et le MJ lisent --------------------------------------------------------------------

/// Ce qu'il faut savoir d'un quartier (celui du joueur si `None`) : qui le tient, qui domine le district, ce que
/// son maître y change, ce qui s'y passe.
pub fn situation(etat: &Monde, quartier: Option<&str>) -> Result<Dict, MondeImpossible> {
    let nom = quartier.filter(|q| !q.is_empty()).unwrap_or(&etat.ici);
    let q = etat.quartiers.get(nom).ok_or_else(|| quartier_inconnu(nom))?;
    let maitre = q.maitre.as_str();
    let type_ = type_de(etat, maitre);
    let dominant = domine(etat, &q.district);
    let mut resultat = Dict::new();
    resultat.insert("quartier".into(), nom.into());
    resultat.insert("district".into(), q.district.as_str().into());
    resultat.insert("maitre".into(), maitre.into());
    resultat.insert("type".into(), type_.into());
    resultat.insert("controle".into(), q.controle.into());
    resultat.insert("dispute".into(), dispute(etat, nom).into());
    resultat.insert(
        "district_domine_par".into(),
        dominant.as_deref().unwrap_or("personne : guerre ouverte").into(),
    );
    let connues: Dict = etat
        .reputation
        .iter()
        .filter(|(_, r)| **r != Reputation::Neutre)
        .map(|(f, r)| (f.clone(), Value::from(r.valeur())))
        .collect();
    resultat.insert("reputation".into(), Value::Object(connues));
    if q.annoncee {
        let mut melee = Dict::new();
        melee.insert(
            "attaquant".into(),
            q.attaquant.clone().map_or(Value::Null, Value::from),
        );
        melee.insert("defenseur".into(), maitre.into());
        resultat.insert("melee".into(), Value::Object(melee));
    }
    let (couleur_commerce, securite, _) =
        couleurs(type_).ok_or_else(|| impossible(format!("Type de faction inconnu : « {type_} ».")))?;
    resultat.insert("commerce".into(), couleur_commerce.into());
    resultat.insert("securite".into(), securite.into());
    if let Some(dominant) = &dominant {
        let ouverte = matches!(reputation(etat, dominant), Reputation::Ami | Reputation::Membre);
        let place_forte = couleurs(type_de(etat, dominant)).map_or("", |c| c.2);
        let accueil = if ouverte {
            "où le joueur est reçu"
        } else {
            "où le joueur n'entre pas"
        };
        resultat.insert(
            "place_forte".into(),
            format!("{place_forte} {}, {accueil}", de(dominant)).into(),
        );
    }
    let actuels = en_cours(etat, Some(nom), None);
    if !actuels.is_empty() {
        let textes: Vec<Value> = actuels.iter().map(|e| Value::from(e.texte.as_str())).collect();
        resultat.insert("en_ce_moment".into(), Value::Array(textes));
    }
    if nom == etat.ici {
        if let Some(obstacle) = barrage(etat).filter(|o| !o.is_empty()) {
            resultat.insert("barrage".into(), obstacle.into());
        }
        if raison(etat, TRAQUE).is_some_and(|t| !t.is_empty()) {
            resultat.insert(
                "traque".into(),
                "Ses hommes le cherchent ici : joue une embuscade (embuscade).".into(),
            );
        }
    }
    Ok(resultat)
}

/// La carte, pour le joueur : qui tient quoi, où l'on se bat, et ce que chaque faction pense de lui.
pub fn carte(etat: &Monde) -> Vec<String> {
    let mut lignes = Vec::new();
    for (district, membres) in &etat.districts {
        let etat_du_district = match domine(etat, district) {
            Some(dominant) => format!("dominé par {dominant}"),
            None => "guerre ouverte".to_string(),
        };
        lignes.push(format!("{district} — {etat_du_district}"));
        for nom in membres {
            let Some(q) = etat.quartiers.get(nom) else {
                continue;
            };
            let mut details = vec![format!("contrôle {}", q.controle)];
            if dispute(etat, nom) {
                details.push("disputé".to_string());
            }
            let ici = if *nom == etat.ici { "  ← tu es ici" } else { "" };
            lignes.push(format!("  {nom} : {} ({}){ici}", q.maitre, details.join(", ")));
        }
    }
    lignes.push("Les factions :".to_string());
    for nom in tries(etat.factions.keys()) {
        let Some(f) = etat.factions.get(&nom) else {
            continue;
        };
        let tenus = etat.quartiers.values().filter(|q| q.maitre == nom).count();
        let pluriel = if tenus > 1 { "s" } else { "" };
        let rivale = if f.rivale.is_empty() {
            "aucune"
        } else {
            f.rivale.as_str()
        };
        lignes.push(format!(
            "  {nom} ({}, {tenus} quartier{pluriel}) — {} ; rivale : {rivale} ; toi : {}",
            f.type_,
            f.chef,
            reputation(etat, &nom).valeur()
        ));
    }
    lignes
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Les dés imposés d'un test Python (`Imposes(...)`), écrits tels qu'ils sont vraiment tirés : ramenés au nombre
    /// de faces, suivis des 1 que Python renvoie une fois la liste épuisée (relevés avec le vrai Python).
    fn imposes(valeurs: &[u32]) -> Des {
        Des::truques(valeurs)
    }

    /// Quatre quartiers en ligne : A (Lames) — B (Rats) — C (Rats) — D (Helix). Les Rats dominent le Nord.
    fn petit() -> Monde {
        let q = |district: &str, voisins: &[&str], maitre: &str, controle: i32| {
            json!({"district": district, "voisins": voisins, "maitre": maitre, "controle": controle,
                   "attaque": null, "attaquant": null})
        };
        Monde::depuis_json(&json!({
            "districts": {"Nord": ["A", "B", "C"], "Sud": ["D"]},
            "quartiers": {"A": q("Nord", &["B"], "Lames", 6), "B": q("Nord", &["A", "C"], "Rats", 3),
                          "C": q("Nord", &["B", "D"], "Rats", 8), "D": q("Sud", &["C"], "Helix", 7)},
            "factions": {"Lames": {"type": "gang", "chef": "Rin", "rivale": "Rats"},
                         "Rats": {"type": "gang", "chef": "Nour", "rivale": "Lames"},
                         "Helix": {"type": "corporation", "chef": "Vera", "rivale": ""}},
            "reputation": {"Lames": "neutre", "Rats": "neutre", "Helix": "neutre"}, "ici": "D", "journal": [],
            "lu": 0, "genre": "Cyberpunk", "en_cours": [], "vus": {},
            "evenements": {"quartier": 999, "ville": 999, "monde": 999},
            "offres": [], "prochaines_offres": 999
        }))
        .unwrap()
    }

    fn attaque(mut etat: Monde, quartier: &str, jour: i64) -> Monde {
        let attaquant = attaquants(&etat, quartier)[0].clone();
        let q = etat.quartiers.get_mut(quartier).unwrap();
        q.attaque = Some(jour);
        q.attaquant = Some(attaquant);
        etat
    }

    fn q<'a>(etat: &'a Monde, nom: &str) -> &'a Quartier {
        &etat.quartiers[nom]
    }

    fn qm<'a>(etat: &'a mut Monde, nom: &str) -> &'a mut Quartier {
        etat.quartiers.get_mut(nom).unwrap()
    }

    fn rep(etat: &mut Monde, faction: &str, cran: Reputation) {
        etat.reputation.insert(faction.to_string(), cran);
    }

    fn dernier_texte(etat: &Monde) -> &str {
        &etat.journal.last().unwrap().texte
    }

    // --- La carte ---------------------------------------------------------------------------------------

    #[test]
    fn la_carte_a_la_taille_du_cadre() {
        for (genre, districts, (mini, maxi), nb_factions) in
            [("Cyberpunk", 6, (18, 20), 8), ("Fantasy", 3, (8, 10), 5)]
        {
            for graine in 1..6 {
                let e = creer(&mut Des::avec_graine(graine), genre, None).unwrap();
                assert_eq!(e.districts.len(), districts);
                assert!((mini..=maxi).contains(&e.quartiers.len()));
                assert_eq!(e.factions.len(), nb_factions);
                assert!(e.reputation.values().all(|r| *r == Reputation::Neutre));
                assert_eq!(e.factions.values().filter(|f| f.type_ == AUTORITES).count(), 1);
                assert!(
                    e.factions
                        .iter()
                        .all(|(nom, f)| e.factions.contains_key(&f.rivale) && f.rivale != *nom)
                );
                assert!(
                    e.quartiers
                        .values()
                        .all(|q| (4..=8).contains(&q.controle) && e.factions.contains_key(&q.maitre))
                );
                assert!(e.quartiers.contains_key(&e.ici));
                // La carte tient d'un seul bloc, et les voisins le sont dans les deux sens
                let (mut vus, mut a_voir) = (BTreeSet::new(), vec![e.ici.clone()]);
                while let Some(nom) = a_voir.pop() {
                    if vus.insert(nom.clone()) {
                        a_voir.extend(e.quartiers[&nom].voisins.iter().cloned());
                    }
                }
                assert_eq!(vus, e.quartiers.keys().cloned().collect::<BTreeSet<_>>());
                assert!(
                    e.quartiers
                        .iter()
                        .all(|(a, q)| q.voisins.iter().all(|b| e.quartiers[b].voisins.contains(a)))
                );
                // Un quartier disputé a sa prochaine attaque, les autres non
                for (nom, q) in &e.quartiers {
                    assert_eq!(q.attaque.is_some(), dispute(&e, nom));
                }
            }
        }
    }

    #[test]
    fn un_bourg_tient_dans_un_district() {
        let e = creer(&mut Des::avec_graine(1), "Fantasy", Some("bourg")).unwrap();
        assert!(e.districts.len() == 1 && (3..=4).contains(&e.quartiers.len()) && e.factions.len() == 3);
        assert!(creer(&mut Des::avec_graine(1), "Fantasy", Some("continent")).is_err());
    }

    /// La carte tirée est exactement celle du moteur Python (même graine, même JSON, clé pour clé).
    #[test]
    fn la_carte_est_celle_de_python() {
        for (attendu, genre, taille_voulue, graine) in [
            (
                include_str!("../tests/donnees/monde/creer-cyberpunk-1.json"),
                "Cyberpunk",
                None,
                1,
            ),
            (
                include_str!("../tests/donnees/monde/creer-fantasy-2.json"),
                "Fantasy",
                None,
                2,
            ),
            (
                include_str!("../tests/donnees/monde/creer-fantasy-bourg-3.json"),
                "Fantasy",
                Some("bourg"),
                3,
            ),
            (
                include_str!("../tests/donnees/monde/creer-horreur-4.json"),
                "Horreur",
                None,
                4,
            ),
        ] {
            let e = creer(&mut Des::avec_graine(graine), genre, taille_voulue).unwrap();
            assert_eq!(
                serde_json::to_string(&e).unwrap(),
                attendu.trim_end(),
                "{genre}, graine {graine}"
            );
            assert_eq!(Monde::depuis_json(&e.vers_json()).unwrap(), e);
        }
    }

    /// Le monde qui vit des semaines (mêlées, annonces, événements) reste celui du moteur Python.
    #[test]
    fn le_monde_vit_comme_en_python() {
        for (attendu, genre, graine, jours, joueur) in [
            (
                include_str!("../tests/donnees/monde/vivant-cyberpunk-5-20.json"),
                "Cyberpunk",
                5,
                20,
                false,
            ),
            (
                include_str!("../tests/donnees/monde/vivant-fantasy-6-15-joueur.json"),
                "Fantasy",
                6,
                15,
                true,
            ),
        ] {
            let attendu: Value = serde_json::from_str(attendu).unwrap();
            let mut des = Des::avec_graine(graine);
            let mut e = creer(&mut des, genre, None).unwrap();
            if joueur {
                // Le joueur connu de trois factions : membre, recherché, ami
                let crans = [Reputation::Membre, Reputation::Recherche, Reputation::Ami];
                for (faction, cran) in tries(e.factions.keys()).into_iter().zip(crans) {
                    rep(&mut e, &faction, cran);
                }
            }
            let mut melees = Vec::new();
            for jour in 2..=jours {
                for m in avancer(&mut e, &mut des, jour) {
                    melees.push(json!([
                        m.quartier,
                        m.attaquant,
                        m.defenseur,
                        m.de_attaque,
                        m.de_defense,
                        m.points,
                        m.pris
                    ]));
                }
            }
            let nouvelles = nouvelles(&mut e, NOUVELLES_AU_MJ);
            assert_eq!(
                serde_json::to_string(&e).unwrap(),
                serde_json::to_string(&attendu["monde"]).unwrap()
            );
            assert_eq!(Value::Array(melees), attendu["melees"]);
            assert_eq!(json!(nouvelles), attendu["nouvelles"]);
        }
    }

    #[test]
    fn le_monde_se_relit_tel_quel() {
        let mut e = attaque(petit(), "B", 1);
        qm(&mut e, "B").annoncee = true;
        preparer(&mut e, "B", DEFENSE, 2).unwrap();
        let donnees = e.vers_json();
        assert_eq!(donnees["offres"], json!([]));
        assert_eq!(donnees["prochaines_offres"], json!(999));
        assert_eq!(
            donnees["quartiers"]["B"]["joueur"],
            json!({"camp": "défense", "preparatif": 2})
        );
        assert_eq!(donnees["quartiers"]["B"]["annoncee"], json!(true));
        assert!(
            donnees["quartiers"]["A"].get("annoncee").is_none()
                && donnees["quartiers"]["A"].get("joueur").is_none()
        );
        assert_eq!(Monde::depuis_json(&donnees).unwrap(), e);
        assert_eq!(Monde::depuis_json(&donnees).unwrap().vers_json(), donnees);
    }

    #[test]
    fn qui_est_hostile_a_qui() {
        let mut e = petit();
        for (nom, type_, rivale) in [
            ("Police", "autorités", ""),
            ("Guilde", "syndicat ou guilde", "Helix"),
        ] {
            let faction = Faction {
                type_: type_.into(),
                chef: String::new(),
                rivale: rivale.into(),
                autres: Dict::new(),
            };
            e.factions.insert(nom.into(), faction);
        }
        assert!(hostiles(&e, "Lames", "Rats") && hostiles(&e, "Lames", "Police"));
        assert!(!hostiles(&e, "Lames", "Helix") && !hostiles(&e, "Helix", "Police"));
        assert!(hostiles(&e, "Helix", "Guilde") && !hostiles(&e, "Rats", "Rats"));
        assert!(attaquants(&e, "B") == ["Lames"] && !dispute(&e, "C") && !dispute(&e, "D"));
        assert!(
            domine(&e, "Nord").as_deref() == Some("Rats") && domine(&e, "Sud").as_deref() == Some("Helix")
        );
        e.districts.get_mut("Nord").unwrap().push("D".into());
        assert_eq!(domine(&e, "Nord"), None); // deux sur quatre : pas de majorité, la guerre est ouverte
    }

    #[test]
    fn planifier_les_attaques() {
        let mut e = petit();
        let mut des = imposes(&[2, 1, 3, 1]);
        planifier(&mut e, &mut des, 1);
        assert_eq!(
            (
                q(&e, "A").attaque,
                q(&e, "A").attaquant.as_deref(),
                q(&e, "B").attaque,
                q(&e, "B").attaquant.as_deref()
            ),
            (Some(3), Some("Rats"), Some(4), Some("Lames"))
        );
        assert!(q(&e, "C").attaque.is_none() && q(&e, "D").attaque.is_none());
        assert_eq!(des.restantes(), 0);
    }

    // --- La mêlée ---------------------------------------------------------------------------------------

    #[test]
    fn l_attaquant_gagne_deux_points_sur_un_ecart_de_cinq() {
        let mut e = attaque(petit(), "B", 1);
        // 9 contre 3 + 1 (les Rats dominent le district)
        let m = resoudre(&mut e, &mut imposes(&[1, 1, 9, 3, 1, 1, 1, 1]), "B", None).unwrap();
        assert_eq!(
            (m.bonus_attaque, m.bonus_defense, m.points, m.pris, m.controle),
            (0, 1, -2, false, 1)
        );
        assert!(m.vainqueur() == Some("Lames") && q(&e, "B").maitre == "Rats");
        assert_eq!(q(&e, "B").attaque, Some(2)); // la prochaine attaque est déjà tirée : 1d3 jours plus tard
        assert!(dernier_texte(&e).contains("avantage à Lames"));
    }

    #[test]
    fn a_zero_le_quartier_change_de_mains() {
        let mut e = attaque(petit(), "B", 1);
        qm(&mut e, "B").controle = 1;
        // un clan préparé (+2) : 6 + 2 contre 5 + 1
        let m = resoudre(&mut e, &mut imposes(&[6, 1, 1, 6, 5, 1, 1, 1, 1]), "B", None).unwrap();
        assert!(m.pris && m.bonus_attaque == 2 && m.raisons == ["attaque : un repérage des lieux"]);
        assert_eq!((q(&e, "B").maitre.as_str(), q(&e, "B").controle), ("Lames", 5));
        assert_eq!(domine(&e, "Nord").as_deref(), Some("Lames"));
        assert!(dernier_texte(&e).contains("change de mains, victoire de Lames"));
        assert!(!dispute(&e, "A") && dispute(&e, "C")); // le front s'est déplacé
    }

    #[test]
    fn le_defenseur_reprend_du_terrain_et_l_egalite_ne_change_rien() {
        let mut e = attaque(petit(), "B", 1);
        let m = resoudre(&mut e, &mut imposes(&[1, 1, 2, 9, 1, 1, 1, 1]), "B", None).unwrap();
        assert_eq!((m.points, m.controle, m.vainqueur()), (2, 5, Some("Rats")));
        qm(&mut e, "B").controle = 10;
        let mut e = attaque(e, "B", 1);
        let m = resoudre(&mut e, &mut imposes(&[1, 1, 1, 5, 1, 1]), "B", None).unwrap();
        assert_eq!(m.controle, 10); // jamais plus de 10
        let mut e = attaque(e, "B", 1);
        let m = resoudre(&mut e, &mut imposes(&[1, 1, 5, 4, 1, 1]), "B", None).unwrap(); // 5 contre 4 + 1
        assert_eq!((m.points, m.vainqueur()), (0, None));
        assert!(dernier_texte(&e).contains("sans vainqueur"));
        let erreur = resoudre(&mut e, &mut imposes(&[]), "D", None).unwrap_err();
        assert_eq!(erreur.to_string(), "D n'est pas attaqué.");
    }

    #[test]
    fn les_bonus_sont_plafonnes_a_trois() {
        let mut e = attaque(petit(), "B", 1);
        qm(&mut e, "B").annoncee = true;
        preparer(&mut e, "B", DEFENSE, 3).unwrap();
        se_battre(&mut e, "B", DEFENSE, true).unwrap();
        // +1 (domine) +2 (clan) +3 (préparé) +2 (combat gagné)
        let m = resoudre(&mut e, &mut imposes(&[1, 6, 1, 5, 5, 1, 1, 1, 1]), "B", None).unwrap();
        assert!(m.bonus_defense == 3 && m.points == 1);
    }

    // --- Le joueur dans une mêlée -----------------------------------------------------------------------

    #[test]
    fn le_joueur_est_prevenu_selon_sa_reputation() {
        let mut e = attaque(petit(), "B", 5);
        assert!(avancer(&mut e, &mut imposes(&[]), 4).is_empty() && melees_annoncees(&e).is_empty()); // neutre, ailleurs
        rep(&mut e, "Rats", Reputation::Membre);
        avancer(&mut e, &mut imposes(&[]), 4);
        assert!(melees_annoncees(&e) == ["B"] && dernier_texte(&e).contains("pour demain"));
        assert!(avancer(&mut e, &mut imposes(&[]), 5).is_empty()); // le jour même : elle attend la fin de sa journée
        let jouees = avancer(&mut e, &mut imposes(&[1, 1, 5, 5, 1, 1, 1, 1]), 6);
        assert_eq!(
            jouees.iter().map(|m| m.quartier.as_str()).collect::<Vec<_>>(),
            ["B"]
        );
        assert!(melees_annoncees(&e).contains(&"B".to_string())); // un membre est prévenu de la suivante aussi

        let mut e = attaque(petit(), "B", 5);
        rep(&mut e, "Lames", Reputation::Ami);
        avancer(&mut e, &mut imposes(&[]), 4);
        assert!(melees_annoncees(&e).is_empty()); // un ami ne l'apprend que le jour même
        avancer(&mut e, &mut imposes(&[]), 5);
        assert!(melees_annoncees(&e) == ["B"] && dernier_texte(&e).contains("aujourd'hui"));

        let mut e = attaque(petit(), "B", 5);
        e.ici = "B".into();
        avancer(&mut e, &mut imposes(&[]), 5);
        assert_eq!(melees_annoncees(&e), ["B"]); // il est sur place
    }

    #[test]
    fn sans_le_joueur_les_melees_se_jouent_toutes_seules() {
        let mut e = attaque(petit(), "B", 2);
        let jouees = avancer(&mut e, &mut Des::avec_graine(4), 30);
        assert!(
            jouees.len() > 5
                && jouees
                    .iter()
                    .all(|m| ["A", "B", "C"].contains(&m.quartier.as_str()))
        );
        assert!(e.journal.windows(2).all(|p| p[0].jour <= p[1].jour)); // dans l'ordre des jours
        assert!(e.quartiers.values().all(|q| q.attaque.is_none_or(|a| a >= 30)));
    }

    #[test]
    fn un_seul_preparatif_et_un_seul_camp() {
        let mut e = attaque(petit(), "B", 1);
        let erreur = preparer(&mut e, "B", DEFENSE, 1).unwrap_err().to_string();
        assert_eq!(erreur, "Aucune mêlée n'est annoncée à B. Annoncées : aucune.");
        qm(&mut e, "B").annoncee = true;
        preparer(&mut e, "B", DEFENSE, 2).unwrap();
        assert!(
            preparer(&mut e, "B", DEFENSE, 1)
                .unwrap_err()
                .to_string()
                .contains("Un seul préparatif")
        );
        assert!(
            se_battre(&mut e, "B", ATTAQUE, true)
                .unwrap_err()
                .to_string()
                .contains("déjà choisi son camp")
        );
        let attendu = Camps {
            attaque: Some("Lames".into()),
            defense: "Rats".into(),
        };
        assert_eq!(camps(&e, "B"), Some(attendu));
        assert_eq!(
            serde_json::to_value(camps(&e, "B")).unwrap(),
            json!({"attaque": "Lames", "défense": "Rats"})
        );
        // Les messages que le MJ reçoit, comme en Python
        let erreur = preparer(&mut e, "C", DEFENSE, 1).unwrap_err().to_string();
        assert_eq!(erreur, "Aucune mêlée n'est annoncée à C. Annoncées : ['B'].");
        assert_eq!(
            se_battre(&mut e, "B", "fuite", true).unwrap_err().to_string(),
            "Le camp : « attaque » ou « défense »."
        );
    }

    #[test]
    fn se_meler_d_une_melee_change_la_reputation() {
        let mut e = attaque(petit(), "B", 1);
        qm(&mut e, "B").annoncee = true;
        se_battre(&mut e, "B", ATTAQUE, true).unwrap();
        // 8 + 2 contre 2 + 1 : son camp gagne
        let m = resoudre(&mut e, &mut imposes(&[1, 1, 8, 2, 1, 1, 1, 1]), "B", None).unwrap();
        let crans = |e: &Monde| e.reputation.values().copied().collect::<Vec<_>>();
        assert_eq!(
            crans(&e),
            [Reputation::Ami, Reputation::Hostile, Reputation::Neutre]
        );
        assert_eq!(m.reputation, ["Lames : neutre → ami", "Rats : neutre → hostile"]);
        let mut e = attaque(e, "B", 1);
        qm(&mut e, "B").annoncee = true;
        se_battre(&mut e, "B", ATTAQUE, false).unwrap();
        // son camp perd : rien de gagné, mais l'autre s'en souvient
        resoudre(&mut e, &mut imposes(&[1, 1, 2, 9, 1, 1]), "B", None).unwrap();
        assert_eq!(
            crans(&e),
            [Reputation::Ami, Reputation::Recherche, Reputation::Neutre]
        );
    }

    // --- La réputation ----------------------------------------------------------------------------------

    #[test]
    fn la_reputation_monte_et_baisse_d_un_cran() {
        let mut e = petit();
        assert_eq!(
            bouger_reputation(&mut e, "Lames", 1, true),
            ["Lames : neutre → ami", "Rats : neutre → hostile"]
        );
        // ami : on ne monte pas plus
        assert_eq!(
            bouger_reputation(&mut e, "Lames", 1, true),
            ["Rats : hostile → recherché"]
        );
        assert!(bouger_reputation(&mut e, "Rats", -1, true).is_empty()); // recherché : on ne tombe pas plus bas
        assert_eq!(
            bouger_reputation(&mut e, "Helix", -1, true),
            ["Helix : neutre → hostile"]
        );
        assert_eq!(entrer(&mut e, "Lames").unwrap(), "Lames : ami → membre");
        assert_eq!(reputation(&e, "Lames"), Reputation::Membre);
        assert!(bouger_reputation(&mut e, "Lames", 1, false).is_empty()); // un membre le reste
        assert!(entrer(&mut e, "Helix").unwrap_err().to_string().contains("ami"));
    }

    // --- Le journal et la carte -------------------------------------------------------------------------

    #[test]
    fn les_trois_nouvelles_les_plus_importantes() {
        let mut e = petit();
        noter(&mut e, 1, Echelle::Quartier, "A", "Une bagarre à A.", &[], "");
        noter(&mut e, 2, Echelle::Quartier, "D", "Une coupure à D.", &[], "");
        noter(
            &mut e,
            2,
            Echelle::Ville,
            "Nord",
            "Une grève dans le Nord.",
            &[],
            "",
        );
        noter(&mut e, 3, Echelle::Monde, "", "Un krach.", &[], "");
        assert_eq!(
            nouvelles(&mut e, NOUVELLES_AU_MJ),
            [
                "Jour 3 — Un krach.",
                "Jour 2 — Une grève dans le Nord.",
                "Jour 2 — Une coupure à D."
            ]
        );
        assert!(nouvelles(&mut e, NOUVELLES_AU_MJ).is_empty()); // déjà données au MJ ; le reste est dans le journal
        for jour in 0..300 {
            noter(&mut e, jour, Echelle::Quartier, "A", "…", &[], "");
        }
        assert!(e.journal.len() == JOURNAL_MAX && e.lu == 0);
    }

    #[test]
    fn la_carte_pour_le_joueur() {
        let mut e = attaque(petit(), "B", 1);
        rep(&mut e, "Rats", Reputation::Ami);
        let texte = carte(&e).join("\n");
        assert!(texte.contains("Nord — dominé par Rats") && texte.contains("B : Rats (contrôle 3, disputé)"));
        assert!(
            texte.contains("D : Helix (contrôle 7)  ← tu es ici")
                && texte.contains("Rats (gang, 2 quartiers) — Nour")
        );
        assert!(texte.contains("toi : ami"));
        let s = situation(&e, Some("B")).unwrap();
        assert!(s["maitre"] == "Rats" && s["dispute"] == true && s["reputation"] == json!({"Rats": "ami"}));
        assert!(!s.contains_key("melee"));
        assert!(situation(&e, Some("Z")).is_err());
    }

    // --- Les événements (tests de test_evenements.py qui ne touchent que le monde) ----------------------

    // Les numéros (à partir de 1) de quelques événements de quartier du Cyberpunk
    const MARCHE_DE_NUIT: usize = 3;
    const REGLEMENT_DE_COMPTES: usize = 4;
    const PLUIE_ACIDE: usize = 5;
    const GUETTEURS: usize = 20;
    const ARMURERIE_BRAQUEE: usize = 31;

    /// Fait tomber cet événement de quartier (le matin), là où est le joueur.
    fn tombe(etat: &mut Monde, numero: usize, jour: i64) -> EntreeJournal {
        let vus = etat.vus.get(&Echelle::Quartier).cloned().unwrap_or_default();
        let restants: Vec<usize> = (0..table(&etat.genre, Echelle::Quartier).len())
            .filter(|i| !vus.contains(i))
            .collect();
        let rang = restants.iter().position(|i| *i == numero - 1).unwrap() + 1;
        let mut des = imposes(&[1, rang as u32]);
        let entree = tirer_evenement(etat, &mut des, Echelle::Quartier, jour).unwrap();
        assert_eq!(des.restantes(), 0);
        entree
    }

    #[test]
    fn les_tables_sont_jouables() {
        assert_eq!(verifier_tables(), Vec::<String>::new());
        for genre in ["Cyberpunk", "Fantasy", "Horreur"] {
            assert_eq!(Echelle::TOUTES.map(|e| table(genre, e).len()), [50, 25, 15]);
        }
        // le jeu générique
        assert!(std::ptr::eq(
            table("Fantasy", Echelle::Quartier),
            table("Horreur", Echelle::Quartier)
        ));
        assert!(!std::ptr::eq(
            table("Cyberpunk", Echelle::Quartier),
            table("Fantasy", Echelle::Quartier)
        ));
    }

    #[test]
    fn au_et_du() {
        assert!(a("le Canal noir") == "au Canal noir" && a("les Docks") == "aux Docks");
        assert!(de("les Chromés") == "des Chromés" && de("le Syndicat") == "du Syndicat");
        assert!(a("la Ruche") == "à la Ruche" && de("l'Arcade") == "de l'Arcade");
        assert_eq!(contracter("De le pont à les quais"), "Du pont aux quais");
        assert_eq!(
            contracter("Voilà le pont, cède le passage"),
            "Voilà le pont, cède le passage"
        ); // pas en milieu de mot
    }

    #[test]
    fn le_delai_du_prochain_evenement() {
        let mut e = petit();
        assert_eq!(delai(&e, &mut imposes(&[5]), Echelle::Quartier), 5);
        assert_eq!(delai(&e, &mut imposes(&[20]), Echelle::Ville), 20);
        assert_eq!(delai(&e, &mut imposes(&[20, 20]), Echelle::Monde), 40);
        // le district du joueur n'a plus de majorité : la guerre y est ouverte
        e.districts.get_mut("Sud").unwrap().push("C".into());
        qm(&mut e, "C").district = "Sud".into();
        assert_eq!(domine(&e, "Sud"), None);
        assert_eq!(delai(&e, &mut imposes(&[5]), Echelle::Quartier), 3);
        assert_eq!(delai(&e, &mut imposes(&[1]), Echelle::Quartier), 1);
    }

    #[test]
    fn un_evenement_de_prix_dure_puis_s_efface() {
        let mut e = petit();
        let entree = tombe(&mut e, MARCHE_DE_NUIT, 4);
        assert_eq!(
            entree.texte,
            "Le matin, un marché de nuit s'installe à D : tout s'y vend moins cher."
        );
        assert_eq!(entree.lieu, "D");
        assert_eq!(
            serde_json::to_value(&e.vus).unwrap(),
            json!({"quartier": [MARCHE_DE_NUIT - 1]})
        );
        assert!(decalage(&e, "armes") == -1 && decalage(&e, "soins") == -1); // « tout »
        e.ici = "A".into();
        assert_eq!(decalage(&e, "armes"), 0); // ailleurs, rien
        e.ici = "D".into();
        tombe(&mut e, ARMURERIE_BRAQUEE, 4);
        assert!(decalage(&e, "armes") == 0 && decalage(&e, "munitions") == -1); // +1 et −1 sur les armes
        e.evenements = Echelle::TOUTES.into_iter().map(|x| (x, 99)).collect();
        // le marché de nuit (2 jours) est fini, pas le braquage (4 jours)
        vivre_les_evenements(&mut e, &mut imposes(&[]), 6);
        assert_eq!(
            e.en_cours.iter().map(|x| x.effet.as_str()).collect::<Vec<_>>(),
            [PRIX_PLUS]
        );
        assert_eq!(decalage(&e, "armes"), 1);
        vivre_les_evenements(&mut e, &mut imposes(&[]), 8);
        assert!(e.en_cours.is_empty());
    }

    #[test]
    fn un_coup_porte_au_maitre_ne_lui_prend_jamais_le_quartier() {
        let mut e = petit();
        tombe(&mut e, REGLEMENT_DE_COMPTES, 1);
        assert!(q(&e, "D").controle == 6 && e.en_cours.is_empty());
        assert!(dernier_texte(&e).contains("les hommes de Helix y laissent des plumes"));
        qm(&mut e, "D").controle = 1;
        e.vus.clear();
        tombe(&mut e, REGLEMENT_DE_COMPTES, 1);
        assert!(q(&e, "D").controle == 1 && q(&e, "D").maitre == "Helix");
    }

    #[test]
    fn un_evenement_de_ville_touche_tout_un_district() {
        let mut e = petit();
        // le Nord, le matin, la guerre des gangs
        tirer_evenement(&mut e, &mut imposes(&[1, 1, 3]), Echelle::Ville, 2).unwrap();
        assert_eq!(["A", "B", "C", "D"].map(|n| q(&e, n).controle), [5, 2, 7, 7]);
        // le Sud : grève des transports
        tirer_evenement(&mut e, &mut imposes(&[2, 1, 1]), Echelle::Ville, 2).unwrap();
        assert!(
            raison(&e, BARRAGE).is_some()
                && barrage(&e).unwrap().starts_with("Grève des transports dans Sud")
        );
        e.ici = "A".into();
        assert_eq!(barrage(&e), None);
        tirer_evenement(&mut e, &mut imposes(&[1, 1]), Echelle::Monde, 2).unwrap(); // le krach : partout
        assert_eq!(decalage(&e, "armures"), 1);
    }

    #[test]
    fn un_evenement_ne_revient_pas_avant_la_fin_de_la_table() {
        let (mut e, mut des) = (petit(), Des::avec_graine(3));
        for jour in 0..50 {
            tirer_evenement(&mut e, &mut des, Echelle::Quartier, jour).unwrap();
        }
        let mut vus = e.vus[&Echelle::Quartier].clone();
        vus.sort_unstable();
        assert_eq!(vus, (0..50).collect::<Vec<_>>());
        tirer_evenement(&mut e, &mut des, Echelle::Quartier, 51).unwrap();
        assert_eq!(e.vus[&Echelle::Quartier].len(), 1); // la table est reprise
    }

    #[test]
    fn ils_te_cherchent() {
        let mut e = petit();
        rep(&mut e, "Helix", Reputation::Recherche);
        let entree = tirer_evenement(&mut e, &mut imposes(&[1, 1]), Echelle::Quartier, 3).unwrap(); // 1 sur 3
        assert!(!entree.texte.contains("Les hommes de Helix ont retrouvé sa trace")); // elle commence par le moment
        assert!(
            entree
                .texte
                .contains("les hommes de Helix ont retrouvé sa trace : ils le cherchent à D")
        );
        assert!(
            situation(&e, None).unwrap()["traque"]
                .as_str()
                .unwrap()
                .contains("embuscade")
        );
        assert!(e.vus.is_empty());
        // 2 sur 3 : un événement ordinaire
        let entree = tirer_evenement(&mut e, &mut imposes(&[1, 2, 3]), Echelle::Quartier, 3).unwrap();
        assert!(entree.texte.contains("marché de nuit"));
    }

    #[test]
    fn le_monde_qui_vit_fait_tomber_les_evenements() {
        let mut e = petit();
        e.evenements = [(Echelle::Quartier, 3), (Echelle::Ville, 99), (Echelle::Monde, 99)]
            .into_iter()
            .collect();
        assert!(avancer(&mut e, &mut imposes(&[]), 2).is_empty() && e.journal.is_empty());
        // il tombe le jour 3 ; le suivant, 4 jours plus tard
        avancer(&mut e, &mut imposes(&[1, PLUIE_ACIDE as u32, 4]), 3);
        assert!(dernier_texte(&e).contains("pluie acide sur D") && e.evenements[&Echelle::Quartier] == 7);
        assert!(commerce(&e).refus.unwrap().starts_with("Pluie acide"));
        let mut d = Des::avec_graine(5);
        let mut e = creer(&mut d, "Cyberpunk", None).unwrap();
        for jour in 2..61 {
            avancer(&mut e, &mut d, jour);
        }
        let evenements = e
            .journal
            .iter()
            .filter(|x| x.genre != "mêlée" && x.genre != "annonce")
            .count();
        assert!(evenements > 15 && e.journal.windows(2).all(|p| p[0].jour <= p[1].jour));
        assert!(e.en_cours.iter().all(|x| x.fin > 60));
    }

    #[test]
    fn un_evenement_pese_sur_une_melee() {
        let mut e = attaque(petit(), "B", 1);
        e.ici = "B".into();
        tombe(&mut e, GUETTEURS, 1); // les hommes des Rats fortifient B
        // 5 contre 4 + 1 (domine) + 1 (guetteurs)
        let m = resoudre(&mut e, &mut imposes(&[1, 1, 5, 4, 1, 1, 1, 1]), "B", None).unwrap();
        assert!(m.bonus_defense == 2 && m.points == 1);
        assert!(m.raisons[0].contains("guetteurs") && m.raisons[0].starts_with(DEFENSE));
    }

    #[test]
    fn les_regles_du_commerce_selon_le_maitre() {
        let mut e = petit();
        let attendu = Commerce {
            refus: None,
            sans_receleur: false,
            neuf: 1,
            services: 0,
            amical: false,
        };
        assert_eq!(commerce(&e), attendu);
        assert_eq!(
            serde_json::to_value(commerce(&e)).unwrap(),
            json!({"refus": null, "sans_receleur": false, "neuf": 1, "services": 0, "amical": false})
        );
        e.factions.get_mut("Helix").unwrap().type_ = SYNDICAT.into();
        rep(&mut e, "Helix", Reputation::Ami);
        let attendu = Commerce {
            refus: None,
            sans_receleur: false,
            neuf: 0,
            services: -1,
            amical: true,
        };
        assert_eq!(commerce(&e), attendu);
        e.factions.get_mut("Helix").unwrap().type_ = AUTORITES.into();
        rep(&mut e, "Helix", Reputation::Hostile);
        let regles = commerce(&e);
        assert!(regles.sans_receleur && regles.refus.unwrap().contains("les vendeurs ne le servent pas"));
        let s = situation(&e, None).unwrap();
        assert_eq!(s["commerce"], "pas de marché noir ni de receleur");
        let place_forte = s["place_forte"].as_str().unwrap();
        assert!(place_forte.contains("un tribunal de Helix") && place_forte.contains("n'entre pas"));
        assert!(
            s["barrage"]
                .as_str()
                .unwrap()
                .contains("Les barrages du district sont à Helix")
        );
    }

    /// La partie « monde » du test Python (le coût de la semaine relève du module economie, pas encore porté).
    #[test]
    fn un_membre_est_loge_par_son_clan() {
        let mut e = petit();
        assert!(!loge(&e));
        rep(&mut e, "Helix", Reputation::Membre);
        assert!(loge(&e));
    }

    #[test]
    fn le_journal_pour_le_joueur() {
        let mut e = petit();
        assert_eq!(journal(&e, JOURNAL_DU_JOUEUR), ["Rien à signaler."]);
        tombe(&mut e, MARCHE_DE_NUIT, 2);
        let lignes = journal(&e, JOURNAL_DU_JOUEUR);
        assert!(
            lignes[0].starts_with("Jour 2 — Le matin, un marché de nuit")
                && lignes[1] == "En ce moment à D :"
        );
        assert_eq!(
            situation(&e, None).unwrap()["en_ce_moment"],
            json!(["Un marché de nuit s'installe à D : tout s'y vend moins cher."])
        );
    }
}
