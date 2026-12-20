//! Les outils du MJ : le moteur exposé au LLM sous forme d'appels de fonctions.
//!
//! Le LLM ne lance jamais un dé lui-même : il appelle un outil, le moteur applique les règles et renvoie le
//! résultat, que le LLM raconte. Chaque outil a un schéma JSON au format « function calling » compatible OpenAI
//! (celui que comprend llama.cpp). Les listes fermées (difficultés, chocs, défenses…) y sont des énumérations : le
//! LLM ne peut pas inventer une valeur, et le moteur vérifie de toute façon chaque argument.
//!
//! Une erreur ne fait jamais planter la partie : elle est renvoyée au LLM sous la forme `{"erreur": "…"}` pour
//! qu'il corrige son appel.
//!
//! Porté de `aria/outils.py` (0.3). La [`Session`] possède ses dés, qu'elle prête au combat le temps qu'il dure ;
//! la fiche du joueur est partagée entre la session et le combat ([`Partage`]) ; les combattants (le joueur et les
//! PNJ créés par le MJ) vivent dans la session hors combat, et dans le combat ([`Combat::combattants`]) pendant
//! qu'ils y participent : la session les y range à l'ouverture et les reprend à la fin.

mod argent;
mod combat;
mod magie;
mod memoire;
mod monde;
mod socle;
mod vehicules;

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::rc::Rc;

use indexmap::IndexMap;
use serde::Serialize;
use serde_json::{Map, Value, json};
use thiserror::Error;

use crate::campagne::Campagne;
use crate::carte_combat::CarteImpossible;
use crate::combat::{
    ActionImpossible, BonusMajeure, Combat, Combattant, Couvert, Defense, Fiche, NATURE_IEM, OptionsCombat,
    Partage, RapportBlessure, ReserveCombattant, blesser, partager,
};
use crate::combat_auto::ModeCombat;
use crate::commerce::CommerceImpossible;
use crate::compte_rendu::{self, Contexte};
use crate::des::Des;
use crate::equipement::Arme;
use crate::familles;
use crate::gains::GainImpossible;
use crate::implants::ImplantImpossible;
use crate::inventaire::{Famille, Inventaire, InventaireImpossible};
use crate::lieux::LieuImpossible;
use crate::magie::{Sort, SortImpossible};
use crate::memoire::{Memoire, MemoireRefusee};
use crate::monde::{self as monde_, Monde, MondeImpossible};
use crate::noms::NomImpossible;
use crate::personnage::{CompetenceInconnue, Dict, Etat, Personnage};
use crate::pnj::PnjImpossible;
use crate::poursuite::{Poursuite, PoursuiteImpossible};
use crate::progression::ProgressionImpossible;
use crate::reglages::Jalon;
use crate::reprise::{self, CombatGarde, CombatIllisible, Photo};
use crate::resolution::{Difficulte, ForcerImpossible, Resultat};
use crate::sante_mentale::SauvetageImpossible;
use crate::soins::{Repos, SoinImpossible};
use crate::temps::{Moment, Periode};
use crate::trame::TrameImpossible;
use crate::univers::{Introuvable, Univers};
use crate::vehicules::{Engin, VehiculeImpossible};
use crate::{meteo, missions};

/// L'identifiant du personnage joueur dans les outils.
pub const JOUEUR: &str = "joueur";
pub const DIFFICULTES: [(&str, Difficulte); 4] = [
    ("facile", Difficulte::Facile),
    ("normale", Difficulte::Normale),
    ("difficile", Difficulte::Difficile),
    ("extrême", Difficulte::Extreme),
];
pub const DEFENSES: [(&str, Option<Defense>); 3] = [
    ("esquive", Some(Defense::Esquive)),
    ("riposte", Some(Defense::Riposte)),
    ("aucune", None),
];
pub const COUVERTS: [(&str, Couvert); 3] = [
    ("aucun", Couvert::Aucun),
    ("partiel", Couvert::Partiel),
    ("lourd", Couvert::Lourd),
];
pub const BONUS_MAJEURE: [(&str, BonusMajeure); 3] = [
    ("dé de dégâts", BonusMajeure::DeSupplementaire),
    ("désarmer", BonusMajeure::Desarmer),
    ("repousser", BonusMajeure::Repousser),
];
pub const JALONS: [(&str, Jalon); 4] = [
    ("objectif", Jalon::Objectif),
    ("arc", Jalon::Arc),
    ("motivation", Jalon::Motivation),
    ("session", Jalon::Session),
];
pub const REPOS: [(&str, Repos); 3] = [
    ("court", Repos::Court),
    ("moyen", Repos::Moyen),
    ("long", Repos::Long),
];
/// Bornes d'un PNJ créé par le MJ : il choisit sa force, dans des limites raisonnables.
pub const PNJ_COMBAT: (i64, i64) = (5, 85);
pub const PNJ_PV: (i64, i64) = (1, 40);
pub const PNJ_COMPETENCE: (i64, i64) = (0, 90);
pub const PNJ_PM: (i64, i64) = (0, 30);
pub const RAPPEL_REUSSITE: &str =
    "Test réussi : raconte-le. Il ne se relance pas pour faire mieux, même si le joueur le demande.";
/// En caractères : trois phrases, pas un roman.
pub const MOMENTS_FORTS_MAX: usize = 600;
pub const AUCUNE_VALEUR: &str = "Aucune valeur possible pour l'instant.";
/// Pendant un combat à pied, le code mène les actions et les dés : le MJ n'a que des jets de base, de quoi faire
/// entrer quelqu'un, et fin_combat. Ni attaque, ni dégâts, ni tour de parole (REGLES.md 7.8).
pub const OUTILS_A_PIED: [&str; 11] = [
    "etat",
    "test_competence",
    "test_caracteristique",
    "forcer_jet",
    "choc",
    "point_de_destin",
    "creer_pnj",
    "noter_pnj",
    "inventaire",
    "rejoindre_combat",
    "fin_combat",
];

/// La difficulté d'un nom de la liste fermée.
pub fn difficulte(nom: &str) -> Option<Difficulte> {
    DIFFICULTES.iter().find(|(n, _)| *n == nom).map(|(_, d)| *d)
}

fn valeur_de<T: Copy>(table: &[(&str, T)], nom: &str) -> Result<T, ErreurOutil> {
    table
        .iter()
        .find(|(n, _)| *n == nom)
        .map(|(_, v)| *v)
        .ok_or_else(|| ErreurOutil(format!("'{nom}'")))
}

// --- L'erreur d'un outil -------------------------------------------------------------------------------------

/// Un appel d'outil invalide. Le message est renvoyé tel quel au LLM.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct ErreurOutil(pub String);

impl ErreurOutil {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// Les refus des modules du moteur : comme en Python, ils arrivent au MJ sous la forme `{"erreur": "…"}`.
macro_rules! refus_rendus_au_mj {
    ($($type:ty),* $(,)?) => {
        $(impl From<$type> for ErreurOutil {
            fn from(erreur: $type) -> Self {
                ErreurOutil(erreur.to_string())
            }
        })*
    };
}

refus_rendus_au_mj!(
    ActionImpossible,
    MondeImpossible,
    LieuImpossible,
    PnjImpossible,
    TrameImpossible,
    SoinImpossible,
    ProgressionImpossible,
    ImplantImpossible,
    VehiculeImpossible,
    PoursuiteImpossible,
    InventaireImpossible,
    CommerceImpossible,
    GainImpossible,
    SortImpossible,
    MemoireRefusee,
    NomImpossible,
    SauvetageImpossible,
    Introuvable,
    CompetenceInconnue,
    CarteImpossible,
    ForcerImpossible,
);

/// Un résultat d'outil : un objet JSON, dans l'ordre des clés de la 0.3.
pub type Resultat_ = Result<Dict, ErreurOutil>;

// --- Écrire comme Python -------------------------------------------------------------------------------------

/// Une représentation de texte comme `repr()` en Python.
pub(crate) fn repr_texte(texte: &str) -> String {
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

/// Une valeur JSON comme la montre `repr()` en Python.
pub(crate) fn repr(valeur: &Value) -> String {
    match valeur {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => repr_texte(s),
        Value::Array(liste) => {
            let elements: Vec<String> = liste.iter().map(repr).collect();
            format!("[{}]", elements.join(", "))
        }
        Value::Object(d) => {
            let elements: Vec<String> = d
                .iter()
                .map(|(cle, v)| format!("{}: {}", repr_texte(cle), repr(v)))
                .collect();
            format!("{{{}}}", elements.join(", "))
        }
    }
}

/// Une liste de textes comme la montre `repr()` en Python.
pub(crate) fn repr_liste<S: AsRef<str>>(textes: &[S]) -> String {
    let elements: Vec<String> = textes.iter().map(|t| repr_texte(t.as_ref())).collect();
    format!("[{}]", elements.join(", "))
}

/// `str.strip("'\"")` de Python.
fn sans_guillemets(texte: &str) -> &str {
    texte.trim_matches(|c| c == '\'' || c == '"')
}

/// Un entier signé comme `f"{n:+d}"`.
pub(crate) fn signe(n: i32) -> String {
    format!("{n:+}")
}

// --- Vérification des arguments (un petit sous-ensemble de JSON Schema) --------------------------------------

fn de_type(valeur: &Value, attendu: &str) -> bool {
    match attendu {
        "string" => valeur.is_string(),
        "integer" => valeur.as_i64().is_some() || valeur.as_u64().is_some(),
        "boolean" => valeur.is_boolean(),
        "array" => valeur.is_array(),
        "object" => valeur.is_object(),
        _ => true,
    }
}

/// L'égalité de Python : les nombres se comparent par leur valeur (`1 == 1.0`).
fn egal_python(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

fn plus_petit(a: &Value, b: &Value) -> bool {
    matches!((a.as_f64(), b.as_f64()), (Some(x), Some(y)) if x < y)
}

fn verifier(valeur: &Value, schema: &Value, chemin: &str) -> Result<(), ErreurOutil> {
    let attendu = schema.get("type").and_then(Value::as_str);
    if let Some(attendu) = attendu
        && !de_type(valeur, attendu)
    {
        return Err(ErreurOutil(format!("« {chemin} » doit être de type {attendu}.")));
    }
    if let Some(liste) = schema.get("enum") {
        let possibles = liste.as_array().map(Vec::as_slice).unwrap_or_default();
        if !possibles.iter().any(|p| egal_python(p, valeur)) {
            return Err(ErreurOutil(format!(
                "« {chemin} » vaut {}, mais doit être l'une de ces valeurs : {}.",
                repr(valeur),
                repr(liste)
            )));
        }
    }
    if let Some(minimum) = schema.get("minimum")
        && plus_petit(valeur, minimum)
    {
        return Err(ErreurOutil(format!(
            "« {chemin} » doit valoir au moins {minimum}."
        )));
    }
    if let Some(maximum) = schema.get("maximum")
        && plus_petit(maximum, valeur)
    {
        return Err(ErreurOutil(format!(
            "« {chemin} » doit valoir au plus {maximum}."
        )));
    }
    if attendu == Some("array") {
        let vide = json!({});
        let items = schema.get("items").unwrap_or(&vide);
        for (i, element) in valeur.as_array().into_iter().flatten().enumerate() {
            verifier(element, items, &format!("{chemin}[{i}]"))?;
        }
    }
    if attendu == Some("object")
        && let Some(objet) = valeur.as_object()
    {
        verifier_objet(objet, schema, chemin)?;
    }
    Ok(())
}

/// Vérifie les arguments d'un appel contre le schéma de l'outil (`_verifier_objet`).
pub fn verifier_objet(arguments: &Dict, schema: &Value, chemin: &str) -> Result<(), ErreurOutil> {
    let vide = Map::new();
    let proprietes = schema
        .get("properties")
        .and_then(Value::as_object)
        .unwrap_or(&vide);
    let libres = schema.get("additionalProperties") == Some(&Value::Bool(true));
    for cle in arguments.keys() {
        if !proprietes.contains_key(cle) && !libres {
            let mut possibles: Vec<&str> = proprietes.keys().map(String::as_str).collect();
            possibles.sort_unstable();
            return Err(ErreurOutil(format!(
                "Paramètre inconnu : « {cle} ». Paramètres possibles : {}.",
                repr_liste(&possibles)
            )));
        }
    }
    for cle in schema
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let cle = cle.as_str().unwrap_or_default();
        if !arguments.contains_key(cle) {
            return Err(ErreurOutil(format!(
                "Paramètre obligatoire manquant : « {cle} »."
            )));
        }
    }
    let _ = chemin;
    for (cle, valeur) in arguments {
        if let Some(schema) = proprietes.get(cle) {
            verifier(valeur, schema, cle)?;
        }
    }
    Ok(())
}

/// Le schéma tel qu'il part au serveur : une liste fermée vide (aucun PNJ dans la scène, par exemple) est invalide
/// en JSON Schema, et llama-server refuse alors toute la requête. On la retire et on le dit dans la description ;
/// la vérification des arguments, elle, garde le schéma complet.
pub fn sans_liste_vide(schema: &Value) -> Value {
    match schema {
        Value::Array(liste) => Value::Array(liste.iter().map(sans_liste_vide).collect()),
        Value::Object(d) => {
            let mut propre = Map::new();
            for (cle, valeur) in d {
                if cle != "enum" || commerce_vrai(valeur) {
                    propre.insert(cle.clone(), sans_liste_vide(valeur));
                }
            }
            if d.get("enum")
                .is_some_and(|e| e.as_array().is_some_and(Vec::is_empty))
            {
                let description = d
                    .get("description")
                    .and_then(Value::as_str)
                    .filter(|t| !t.is_empty());
                let texte = match description {
                    Some(t) => format!("{t} {AUCUNE_VALEUR}"),
                    None => AUCUNE_VALEUR.to_string(),
                };
                propre.insert("description".to_string(), Value::from(texte));
            }
            Value::Object(propre)
        }
        autre => autre.clone(),
    }
}

/// La vérité d'une valeur JSON en Python : `null`, `false`, `0`, `""`, `[]` et `{}` sont faux.
pub(crate) fn commerce_vrai(valeur: &Value) -> bool {
    crate::commerce::vrai(Some(valeur))
}

// --- Les schémas ---------------------------------------------------------------------------------------------

/// `_objet` : un objet aux propriétés données, sans autre propriété.
pub(crate) fn objet(proprietes: Dict, requis: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": proprietes,
        "required": requis,
        "additionalProperties": false,
    })
}

/// `_enum` : une liste fermée de textes, avec sa description si elle n'est pas vide.
pub(crate) fn enum_<S: AsRef<str>>(valeurs: impl IntoIterator<Item = S>, description: &str) -> Value {
    let valeurs: Vec<Value> = valeurs.into_iter().map(|v| Value::from(v.as_ref())).collect();
    let mut schema = Map::new();
    schema.insert("type".into(), Value::from("string"));
    schema.insert("enum".into(), Value::Array(valeurs));
    if !description.is_empty() {
        schema.insert("description".into(), Value::from(description));
    }
    Value::Object(schema)
}

/// Un texte libre, avec sa description.
pub(crate) fn texte_libre(description: &str) -> Value {
    json!({"type": "string", "description": description})
}

/// Un booléen, avec sa description.
pub(crate) fn booleen(description: &str) -> Value {
    json!({"type": "boolean", "description": description})
}

/// Des propriétés, dans l'ordre donné.
pub(crate) fn proprietes(paires: Vec<(&str, Value)>) -> Dict {
    paires.into_iter().map(|(cle, v)| (cle.to_string(), v)).collect()
}

/// `a | b` de Python : les clés de `b` remplacent celles de `a` (à leur place) ou s'ajoutent à la fin.
pub(crate) fn fusion(mut a: Dict, b: Dict) -> Dict {
    for (cle, v) in b {
        a.insert(cle, v);
    }
    a
}

fn ids_schema(session: &Session, description: &str) -> Value {
    enum_(session.ids(), description)
}

fn liste_ids(session: &Session, description: &str) -> Value {
    json!({"type": "array", "items": enum_(session.ids(), ""), "description": description})
}

fn difficulte_schema() -> Value {
    enum_(
        DIFFICULTES.map(|(n, _)| n),
        "Facile +20, normale 0, difficile −20, extrême −40.",
    )
}

/// Le champ « dehors » d'un outil, dans une campagne qui a sa météo (REGLES.md 15.3).
fn dehors(s: &Session, quoi: &str) -> Dict {
    if !meteo::actif(s.monde.as_ref()) {
        return Dict::new();
    }
    proprietes(vec![(
        "dehors",
        booleen(&format!(
            "Vrai si {quoi} dehors : le moteur applique le temps qu'il fait. Faux à l'abri."
        )),
    )])
}

/// `_resume` : le résumé d'un jet.
pub(crate) fn resume(resultat: &Resultat) -> Dict {
    proprietes(vec![
        ("jet", Value::from(resultat.jet)),
        ("valeur", Value::from(resultat.valeur)),
        ("degre", Value::from(resultat.degre.libelle())),
        ("reussi", Value::from(resultat.reussi())),
    ])
}

/// `_test` : le résumé d'un test du joueur, avec le rappel au moment où le MJ en a besoin.
pub(crate) fn test(resultat: &Resultat) -> Dict {
    let mut d = resume(resultat);
    if resultat.reussi() {
        d.insert("consigne".into(), Value::from(RAPPEL_REUSSITE));
    }
    d
}

/// Un texte JSON, ou `null`.
pub(crate) fn texte_ou_null(texte: Option<&str>) -> Value {
    texte.map_or(Value::Null, Value::from)
}

/// Une valeur sérialisable en JSON.
pub(crate) fn en_json<T: Serialize>(valeur: &T) -> Value {
    serde_json::to_value(valeur).unwrap_or(Value::Null)
}

// --- Les outils ----------------------------------------------------------------------------------------------

/// Un outil du MJ : son nom, sa description, son schéma (qui dépend de la session : PNJ présents, univers…), sa
/// fonction et sa disponibilité (sans magie dans l'univers, pas de lancer_sort).
#[derive(Clone, Copy)]
pub struct Outil {
    pub nom: &'static str,
    pub description: &'static str,
    pub parametres: fn(&Session) -> Value,
    pub fonction: fn(&mut Session, &Arguments) -> Resultat_,
    pub disponible: fn(&Session) -> bool,
}

impl std::fmt::Debug for Outil {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.nom)
    }
}

/// Toujours disponible.
fn toujours(_: &Session) -> bool {
    true
}

/// Les outils, dans l'ordre de la 0.3 (celui des schémas envoyés au LLM).
static OUTILS: [Outil; 55] = [
    socle::OUTILS,
    socle::ETAT,
    socle::AVANCER_TEMPS,
    socle::TEST_COMPETENCE,
    socle::TEST_CARACTERISTIQUE,
    socle::FORCER_JET,
    socle::CHOC,
    socle::SOIGNER,
    socle::REPOS,
    socle::RECUPERER_SANTE_MENTALE,
    socle::JALON,
    socle::POINT_DE_DESTIN,
    combat::CREER_PNJ,
    combat::EMBUSCADE,
    combat::DEBUT_COMBAT,
    combat::REJOINDRE_COMBAT,
    combat::ACTION_COMBAT,
    combat::INVENTAIRE,
    combat::ATTAQUER,
    combat::ATTAQUER_ZONE,
    vehicules::PILOTER,
    vehicules::REPARER,
    vehicules::DEBUT_POURSUITE,
    vehicules::TIRER_SUR_VEHICULE,
    vehicules::EPERONNER,
    vehicules::TIRER_ARME_MONTEE,
    vehicules::LANCE_FUMIGENES,
    vehicules::LANCER_DRONE,
    vehicules::ROUND_POURSUITE,
    vehicules::FIN_POURSUITE,
    magie::LANCER_SORT,
    magie::POSER_IMPLANT,
    combat::STABILISER,
    argent::VOIR_BOUTIQUE,
    argent::ACHETER,
    argent::VENDRE,
    argent::PAYER,
    argent::COMMANDER,
    argent::NIVEAU_DE_VIE,
    argent::OUVRIR_MISSION,
    argent::FOUILLER,
    argent::PRENDRE,
    argent::SEMAINE_DE_TRAVAIL,
    argent::EMPRUNTER,
    monde::MONDE,
    monde::ACCEPTER_MISSION,
    monde::MELEE,
    monde::REPUTATION,
    monde::INDICE,
    combat::FIN_DE_TOUR,
    combat::FIN_COMBAT,
    memoire::FIN_SCENE,
    memoire::NOTER_PNJ,
    memoire::OUVRIR_FIL,
    memoire::CLORE_FIL,
];

/// Tous les outils, dans l'ordre de la 0.3.
pub fn outils() -> &'static [Outil] {
    &OUTILS
}

/// L'outil de ce nom.
pub fn outil(nom: &str) -> Option<&'static Outil> {
    OUTILS.iter().find(|o| o.nom == nom)
}

// --- Les arguments d'un appel --------------------------------------------------------------------------------

/// Les arguments d'un appel, déjà vérifiés contre le schéma de l'outil ; un argument absent prend la valeur par
/// défaut de la fonction Python.
#[derive(Debug, Clone, Default)]
pub struct Arguments(pub Dict);

impl Arguments {
    fn get(&self, cle: &str) -> Option<&Value> {
        self.0.get(cle).filter(|v| !v.is_null())
    }

    /// Un texte obligatoire.
    pub fn texte(&self, cle: &str) -> Result<&str, ErreurOutil> {
        self.get(cle)
            .and_then(Value::as_str)
            .ok_or_else(|| ErreurOutil(format!("Paramètre obligatoire manquant : « {cle} ».")))
    }

    /// Un texte facultatif (`None` s'il manque).
    pub fn texte_opt(&self, cle: &str) -> Option<&str> {
        self.get(cle).and_then(Value::as_str)
    }

    /// Un texte, ou sa valeur par défaut.
    pub fn texte_ou<'a>(&'a self, cle: &str, defaut: &'a str) -> &'a str {
        self.texte_opt(cle).unwrap_or(defaut)
    }

    /// Un booléen (faux par défaut).
    pub fn oui(&self, cle: &str) -> bool {
        self.get(cle).and_then(Value::as_bool).unwrap_or(false)
    }

    /// Un booléen facultatif.
    pub fn oui_opt(&self, cle: &str) -> Option<bool> {
        self.get(cle).and_then(Value::as_bool)
    }

    /// Un entier facultatif.
    pub fn entier_opt(&self, cle: &str) -> Option<i64> {
        self.get(cle).and_then(Value::as_i64)
    }

    /// Une liste de textes (vide par défaut).
    pub fn textes(&self, cle: &str) -> Vec<String> {
        self.get(cle)
            .and_then(Value::as_array)
            .map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default()
    }

    /// Un objet facultatif.
    pub fn objet(&self, cle: &str) -> Option<&Dict> {
        self.get(cle).and_then(Value::as_object)
    }

    /// La valeur brute.
    pub fn valeur(&self, cle: &str) -> Option<&Value> {
        self.get(cle)
    }
}

// --- La session de jeu ---------------------------------------------------------------------------------------

/// Où vit un combattant : dans la session, ou dans le combat en cours (son indice).
#[derive(Debug, Clone)]
enum Place {
    Ici(Box<Combattant>),
    EnCombat(usize),
}

/// Le véhicule de départ du joueur : un nom de l'univers, sa sauvegarde, ou un engin tout prêt.
#[derive(Debug, Clone)]
pub enum VehiculeDeDepart {
    Nom(String),
    Sauvegarde(Value),
    Engin(Box<Engin>),
}

/// Ce qu'une session reçoit à sa création, en plus de l'univers, du personnage et des dés (les arguments nommés
/// de la dataclass de la 0.3).
#[derive(Debug, Clone)]
pub struct OptionsSession {
    pub moment: Moment,
    pub arme: Option<String>,
    pub armure: Option<String>,
    pub vehicule: Option<VehiculeDeDepart>,
    /// `None` : rien n'est écrit sur le disque (le banc d'essai).
    pub campagne: Option<Campagne>,
    /// La carte et les factions (voir `monde`) ; `None` : une campagne d'avant.
    pub monde: Option<Monde>,
    /// Vrai : le MJ n'a d'office que le socle, et ouvre les familles d'outils (`familles`).
    pub familles: bool,
}

impl Default for OptionsSession {
    fn default() -> Self {
        Self {
            moment: Moment::new(1, Periode::Matin),
            arme: None,
            armure: None,
            vehicule: None,
            campagne: None,
            monde: None,
            familles: false,
        }
    }
}

/// Le dernier test du joueur, que `forcer_jet` peut retenter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DernierTest {
    pub valeur: i32,
    pub difficulte: String,
    pub resultat: Resultat,
    pub nom: String,
}

/// La mêlée où le joueur se bat en ce moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeleeEnCours {
    pub quartier: String,
    pub camp: String,
    pub adversaires: Vec<String>,
}

/// Un appel gardé dans le journal : l'outil, ses arguments, son résultat.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EntreeJournal {
    pub outil: String,
    pub arguments: Value,
    pub resultat: Value,
}

/// Tout ce que le MJ manipule pendant une partie : l'univers, le perso, les PNJ, le combat, le temps.
#[derive(Debug)]
pub struct Session {
    pub univers: Univers,
    /// La fiche du joueur, partagée avec son combattant (et le combat).
    pub personnage: Partage<Personnage>,
    /// Les dés de la session ; pendant un combat, ils sont prêtés au combat (voir [`Session::des`]).
    des: Des,
    pub moment: Moment,
    pub arme: Option<String>,
    pub armure: Option<String>,
    pub vehicule: Option<Engin>,
    joueur: Place,
    pnj: IndexMap<String, Place>,
    /// Les véhicules des PNJ.
    pub engins: IndexMap<String, Engin>,
    pub poursuite: Option<Poursuite>,
    pub combat: Option<Combat>,
    /// Qui mène le combat en cours, choisi à son ouverture (REGLES.md 7.8).
    pub mode_combat: Option<ModeCombat>,
    /// La partie sait mener un combat à pied (`combat_partie`) : sinon, le MJ le mène.
    pub combat_par_le_code: bool,
    /// Pendant un combat à pied, ce que le MJ a sous la main (par défaut : [`OUTILS_A_PIED`]).
    pub main_du_mj: Option<BTreeSet<String>>,
    /// Les dés qui dessinent les cartes de combat : à part de ceux du jeu, pour ne jamais décaler un jet.
    pub des_des_cartes: Des,
    pub dernier_test: Option<DernierTest>,
    pub journal: Vec<EntreeJournal>,
    /// Le combat en cours, round par round.
    pub rounds: Vec<(i32, Vec<String>)>,
    /// Ce que les fouilles ont trouvé, pas encore pris.
    pub trouvailles: IndexMap<String, Vec<Dict>>,
    /// Les PNJ déjà fouillés.
    pub fouilles: BTreeSet<String>,
    /// L'indice, dans le journal, du premier appel du round en cours.
    pub debut_round: usize,
    /// La carte et les factions ; `None` : une campagne d'avant.
    pub monde: Option<Monde>,
    /// La mêlée où le joueur se bat en ce moment.
    pub melee: Option<MeleeEnCours>,
    /// Vrai : le MJ n'a d'office que le socle, et ouvre les familles d'outils.
    pub familles: bool,
    /// Les familles que le MJ a ouvertes, la plus ancienne en tête.
    pub ouvertes: Vec<String>,
    /// Le LLM parle avec les noms de l'univers (« Piratage ») ; le moteur, avec ceux du socle.
    pub noms_competences: IndexMap<String, String>,
    pub memoire: Memoire,
    /// Le dernier jour jusqu'où le monde a vécu.
    pub jour_du_monde: i64,
    /// Le personnage avait un inventaire à la création de la session : les munitions sont comptées, et seules les
    /// armes possédées se dégainent.
    avec_inventaire: bool,
    /// L'armurerie de l'univers, pour la réserve du joueur.
    armurerie: Rc<Vec<Arme>>,
    /// L'opérateur de chaque drone télépiloté (identifiant du drone → celui qui le pilote).
    operateurs: IndexMap<String, String>,
    /// Le combat à pied en cours et la fiche du joueur, pris au début de son dernier tour : ce que la sauvegarde
    /// garde si la partie s'arrête pendant le combat (REGLES.md 7.8).
    pub photo_du_combat: Option<Photo>,
}

/// Les dés du moment : ceux du combat s'il y en a un, sinon ceux de la session.
fn des_de<'a>(combat: &'a mut Option<Combat>, des: &'a mut Des) -> &'a mut Des {
    match combat {
        Some(c) => &mut c.des,
        None => des,
    }
}

fn sur_place<'a>(place: &'a Place, combat: &'a Option<Combat>) -> Option<&'a Combattant> {
    match place {
        Place::Ici(c) => Some(c),
        Place::EnCombat(i) => combat.as_ref()?.combattant(*i),
    }
}

fn sur_place_mut<'a>(place: &'a mut Place, combat: &'a mut Option<Combat>) -> Option<&'a mut Combattant> {
    match place {
        Place::Ici(c) => Some(c),
        Place::EnCombat(i) => combat.as_mut()?.combattant_mut(*i),
    }
}

fn introuvable(identifiant: &str) -> ErreurOutil {
    ErreurOutil(format!("« {identifiant} » est introuvable."))
}

impl Session {
    /// Une session : l'univers, le perso et ses dés, et ce que la 0.3 recevait en arguments nommés. Ce que la
    /// session met en main ou sur le dos entre dans l'inventaire, s'il n'y est pas déjà.
    pub fn nouvelle(
        univers: Univers,
        personnage: Personnage,
        des: Des,
        options: OptionsSession,
    ) -> Result<Self, ErreurOutil> {
        let armure = match &options.armure {
            Some(nom) => Some(univers.armure(nom)?.clone()),
            None => None,
        };
        let noms_competences = personnage
            .competences
            .keys()
            .map(|nom| (univers.nom_affiche(nom).to_string(), nom.clone()))
            .collect();
        let avec_inventaire = personnage.inventaire.is_some();
        let personnage = partager(personnage);
        let joueur = Combattant::nouveau(Fiche::Personnage(Rc::clone(&personnage)), "joueur", None, armure);
        let memoire = Memoire::new(options.campagne.clone())
            .map_err(|e| ErreurOutil(format!("La mémoire de la campagne est illisible ({e}).")))?;
        let armurerie = Rc::new(univers.armes.clone());
        let mut session = Self {
            univers,
            personnage,
            des,
            moment: options.moment,
            arme: options.arme,
            armure: options.armure,
            vehicule: None,
            joueur: Place::Ici(Box::new(joueur)),
            pnj: IndexMap::new(),
            engins: IndexMap::new(),
            poursuite: None,
            combat: None,
            mode_combat: None,
            combat_par_le_code: false,
            main_du_mj: None,
            des_des_cartes: Des::nouveaux(),
            dernier_test: None,
            journal: Vec::new(),
            rounds: Vec::new(),
            trouvailles: IndexMap::new(),
            fouilles: BTreeSet::new(),
            debut_round: 0,
            monde: options.monde,
            melee: None,
            familles: options.familles,
            ouvertes: Vec::new(),
            noms_competences,
            memoire,
            jour_du_monde: options.moment.jour,
            avec_inventaire,
            armurerie,
            operateurs: IndexMap::new(),
            photo_du_combat: None,
        };
        if session.avec_inventaire {
            let reserve = ReserveCombattant::Inventaire(Rc::clone(&session.armurerie));
            session.joueur_mut()?.reserve = Some(reserve);
            session.ranger_l_equipement_de_depart()?;
            session.charger_les_armes()?;
        }
        if let Some(nom) = session.arme.clone() {
            let arme = session.arme_par_nom(&nom)?;
            let joueur = session.joueur_mut()?;
            if !joueur.munitions.contains_key(&arme.nom) {
                charger(joueur, &arme);
            }
            joueur.arme = Some(arme);
        }
        session.equiper_implants()?;
        session.vehicule = match options.vehicule {
            None => None,
            Some(VehiculeDeDepart::Nom(nom)) => Some(Engin::nouveau(session.univers.vehicule(&nom)?.clone())),
            Some(VehiculeDeDepart::Sauvegarde(d)) => {
                let catalogue: IndexMap<String, _> = session
                    .univers
                    .vehicules
                    .iter()
                    .map(|v| (v.nom.clone(), v.clone()))
                    .collect();
                Some(
                    Engin::depuis_json(&d, &catalogue)
                        .map_err(|e| ErreurOutil(format!("Véhicule illisible : {e}.")))?,
                )
            }
            Some(VehiculeDeDepart::Engin(engin)) => Some(*engin),
        };
        Ok(session)
    }

    fn ranger_l_equipement_de_depart(&mut self) -> Result<(), ErreurOutil> {
        let (arme, armure) = (self.arme.clone(), self.armure.clone());
        let univers = &self.univers;
        let mut perso = self.personnage.borrow_mut();
        let mut inv = Inventaire::new(&mut perso, univers)?;
        if let Some(nom) = arme
            && !inv.a(&nom, Some(Famille::Arme))
        {
            let fiche = univers.arme(&nom)?;
            let charge = if fiche.munitions.is_some() {
                fiche.chargeur().map_or(0, |c| c.capacite)
            } else {
                0
            };
            inv.ajouter(
                &nom,
                Famille::Arme,
                None,
                proprietes(vec![("charge", Value::from(charge))]),
            )?;
            if fiche.munitions.is_some() && !fiche.usage_unique {
                inv.ajouter_chargeur(fiche, None, None)?;
            }
        }
        if let Some(nom) = armure
            && !inv.a(&nom, Some(Famille::Armure))
        {
            inv.ajouter(
                &nom,
                Famille::Armure,
                None,
                proprietes(vec![("portee", Value::Bool(true))]),
            )?;
        }
        Ok(())
    }

    // --- Les dés ---

    /// Les dés du moment : ceux que la session a prêtés au combat s'il y en a un.
    pub fn des(&mut self) -> &mut Des {
        des_de(&mut self.combat, &mut self.des)
    }

    /// Change les dés de la session (ceux du combat en cours, s'il y en a un).
    pub fn remplacer_des(&mut self, des: Des) {
        *self.des() = des;
    }

    // --- Les combattants ---

    /// Le combattant du joueur.
    pub fn joueur(&self) -> Result<&Combattant, ErreurOutil> {
        sur_place(&self.joueur, &self.combat).ok_or_else(|| introuvable(JOUEUR))
    }

    /// Le combattant du joueur, pour le changer.
    pub fn joueur_mut(&mut self) -> Result<&mut Combattant, ErreurOutil> {
        sur_place_mut(&mut self.joueur, &mut self.combat).ok_or_else(|| introuvable(JOUEUR))
    }

    /// Les identifiants des PNJ, dans l'ordre de leur création.
    pub fn pnj(&self) -> Vec<String> {
        self.pnj.keys().cloned().collect()
    }

    /// Vrai si ce PNJ existe.
    pub fn a_le_pnj(&self, identifiant: &str) -> bool {
        self.pnj.contains_key(identifiant)
    }

    /// Les identifiants des PNJ, triés.
    pub fn pnj_tries(&self) -> Vec<String> {
        let mut ids = self.pnj();
        ids.sort();
        ids
    }

    /// Oublie tous les PNJ (`session.pnj.clear()`).
    pub fn oublier_les_pnj(&mut self) {
        self.pnj.clear();
    }

    fn pnj_inconnu(&self, identifiant: &str) -> ErreurOutil {
        ErreurOutil(format!(
            "PNJ inconnu : « {identifiant} ». PNJ présents : {}.",
            repr_liste(&self.pnj_tries())
        ))
    }

    /// Le joueur ou un PNJ, par son identifiant.
    pub fn combattant(&self, identifiant: &str) -> Result<&Combattant, ErreurOutil> {
        if identifiant == JOUEUR {
            return self.joueur();
        }
        let place = self
            .pnj
            .get(identifiant)
            .ok_or_else(|| self.pnj_inconnu(identifiant))?;
        sur_place(place, &self.combat).ok_or_else(|| introuvable(identifiant))
    }

    /// Le joueur ou un PNJ, pour le changer.
    pub fn combattant_mut(&mut self, identifiant: &str) -> Result<&mut Combattant, ErreurOutil> {
        if identifiant == JOUEUR {
            return self.joueur_mut();
        }
        if !self.pnj.contains_key(identifiant) {
            return Err(self.pnj_inconnu(identifiant));
        }
        let place = self
            .pnj
            .get_mut(identifiant)
            .ok_or_else(|| introuvable(identifiant))?;
        sur_place_mut(place, &mut self.combat).ok_or_else(|| introuvable(identifiant))
    }

    /// Range un nouveau PNJ (ou le remplace), hors combat.
    fn ranger_pnj(&mut self, identifiant: &str, combattant: Combattant) {
        self.pnj
            .insert(identifiant.to_string(), Place::Ici(Box::new(combattant)));
    }

    /// L'indice d'un combattant dans le combat en cours ; `None` s'il n'y est pas.
    pub fn indice(&self, identifiant: &str) -> Option<usize> {
        let place = if identifiant == JOUEUR {
            &self.joueur
        } else {
            self.pnj.get(identifiant)?
        };
        match place {
            Place::EnCombat(i) if self.combat.is_some() => Some(*i),
            _ => None,
        }
    }

    /// L'identifiant du combattant de cet indice dans le combat en cours.
    pub fn identifiant(&self, indice: usize) -> Option<String> {
        if matches!(self.joueur, Place::EnCombat(i) if i == indice) {
            return Some(JOUEUR.to_string());
        }
        self.pnj
            .iter()
            .find(|(_, p)| matches!(p, Place::EnCombat(i) if *i == indice))
            .map(|(id, _)| id.clone())
    }

    /// Le combat en cours.
    pub fn combat_en_cours(&self) -> Result<&Combat, ErreurOutil> {
        self.combat
            .as_ref()
            .ok_or_else(|| ErreurOutil::new("Aucun combat en cours : appelle d'abord debut_combat."))
    }

    /// Le combat en cours, pour le changer.
    pub fn combat_en_cours_mut(&mut self) -> Result<&mut Combat, ErreurOutil> {
        self.combat
            .as_mut()
            .ok_or_else(|| ErreurOutil::new("Aucun combat en cours : appelle d'abord debut_combat."))
    }

    /// Un combattant du combat en cours (son indice) ; refuse celui qui n'y est pas (créé mais jamais entré).
    pub fn participant(&self, identifiant: &str) -> Result<usize, ErreurOutil> {
        let nom = self.combattant(identifiant)?.nom().to_string();
        self.combat_en_cours()?;
        self.indice(identifiant).ok_or_else(|| {
            ErreurOutil(format!(
                "{nom} ({identifiant}) ne fait pas partie du combat : fais-le entrer avec rejoindre_combat."
            ))
        })
    }

    /// Le joueur, puis les PNJ triés.
    pub fn ids(&self) -> Vec<String> {
        let mut ids = vec![JOUEUR.to_string()];
        ids.extend(self.pnj_tries());
        ids
    }

    /// Ouvre un combat : le joueur et ces PNJ y entrent (dans cet ordre), avec les dés de la session.
    fn ouvrir_combat(
        &mut self,
        pnj: &[String],
        mut options: OptionsCombat,
        surpris: &str,
    ) -> Result<(), ErreurOutil> {
        for id in pnj {
            self.combattant(id)?;
        }
        let mut ids = vec![JOUEUR.to_string()];
        for id in pnj {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        let mut combattants = Vec::with_capacity(ids.len());
        for (k, id) in ids.iter().enumerate() {
            let place = if id == JOUEUR {
                &mut self.joueur
            } else {
                self.pnj.get_mut(id).ok_or_else(|| introuvable(id))?
            };
            let Place::Ici(c) = std::mem::replace(place, Place::EnCombat(k)) else {
                return Err(ErreurOutil::new("Un combat est déjà en cours."));
            };
            combattants.push(*c);
        }
        // Les drones télépilotés agissent avec leur opérateur, s'il est du combat
        for (k, id) in ids.iter().enumerate() {
            if let Some(op) = self.operateurs.get(id)
                && let Some(i) = ids.iter().position(|x| x == op)
                && let Some(c) = combattants.get_mut(k)
            {
                c.operateur = Some(i);
            }
        }
        options.surpris = match surpris {
            "joueur" => vec![0],
            "ennemis" => (0..combattants.len())
                .filter(|&i| combattants.get(i).is_some_and(|c| c.camp == "ennemis"))
                .collect(),
            _ => Vec::new(),
        };
        let des = std::mem::take(&mut self.des);
        self.combat = Some(Combat::nouveau(des, combattants, options));
        Ok(())
    }

    /// Fait entrer un combattant de la session dans le combat en cours ; rend son indice.
    fn faire_entrer(&mut self, identifiant: &str) -> Result<usize, ErreurOutil> {
        let nom = self.combattant(identifiant)?.nom().to_string();
        if self.indice(identifiant).is_some() {
            return Err(ErreurOutil(format!("{nom} est déjà dans le combat.")));
        }
        let operateur = self.operateurs.get(identifiant).and_then(|op| self.indice(op));
        let combat = self
            .combat
            .as_mut()
            .ok_or_else(|| ErreurOutil::new("Aucun combat en cours : appelle d'abord debut_combat."))?;
        let indice = combat.combattants.len();
        let place = if identifiant == JOUEUR {
            &mut self.joueur
        } else {
            self.pnj
                .get_mut(identifiant)
                .ok_or_else(|| introuvable(identifiant))?
        };
        let Place::Ici(mut c) = std::mem::replace(place, Place::EnCombat(indice)) else {
            return Err(ErreurOutil(format!("{nom} est déjà dans le combat.")));
        };
        if operateur.is_some() {
            c.operateur = operateur;
        }
        match combat.rejoindre(*c) {
            Ok(i) => {
                *place = Place::EnCombat(i);
                Ok(i)
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Ferme le combat en cours : chacun retourne dans la session, avec ce que le combat lui a fait, et les dés
    /// reviennent à la session. Rend le combat vidé de ses combattants.
    pub fn fermer_combat(&mut self) -> Option<Combat> {
        self.photo_du_combat = None;
        let mut combat = self.combat.take()?;
        self.des = std::mem::take(&mut combat.des);
        let mut sortants: Vec<Option<Combattant>> = std::mem::take(&mut combat.combattants)
            .into_iter()
            .map(Some)
            .collect();
        let places = std::iter::once(&mut self.joueur).chain(self.pnj.values_mut());
        for place in places {
            if let Place::EnCombat(i) = place
                && let Some(mut c) = sortants.get_mut(*i).and_then(Option::take)
            {
                c.operateur = None;
                *place = Place::Ici(Box::new(c));
            }
        }
        Some(combat)
    }

    /// Prend la photo du combat à pied en cours, avec la fiche du joueur au même moment (`combat` : celui que la
    /// boucle a pris à la session). Sans photo possible (un drone, un opérateur), l'ancienne s'efface : la partie
    /// reprendrait alors sans le combat, comme avant.
    pub fn photographier_le_combat(&mut self, combat: &Combat) {
        let identifiants: Vec<Option<String>> = (0..combat.combattants.len())
            .map(|i| self.identifiant(i))
            .collect();
        self.photo_du_combat = reprise::garder(combat, &identifiants).map(|garde| Photo {
            combat: garde,
            personnage: self.personnage.borrow().clone(),
        });
    }

    /// Rouvre un combat à pied gardé par la sauvegarde : le joueur et les PNJ y rentrent à leur place, avec les dés
    /// de la session ; c'est le code qui le mène.
    ///
    /// # Errors
    ///
    /// [`CombatIllisible`] si un combat est déjà ouvert ou si le combat gardé ne se tient pas ; la session ne
    /// change pas.
    pub fn reprendre_le_combat(&mut self, garde: &CombatGarde) -> Result<(), CombatIllisible> {
        if self.combat.is_some() {
            return Err(CombatIllisible("un combat est déjà en cours".to_string()));
        }
        reprise::verifier(garde)?;
        let des = std::mem::take(&mut self.des);
        let (combat, identifiants) = reprise::rouvrir(garde, &self.personnage, &self.armurerie, des)?;
        for (i, identifiant) in identifiants.into_iter().enumerate() {
            if identifiant == JOUEUR {
                self.joueur = Place::EnCombat(i);
            } else {
                self.pnj.insert(identifiant, Place::EnCombat(i));
            }
        }
        self.combat = Some(combat);
        self.mode_combat = Some(ModeCombat::APied);
        self.combat_par_le_code = true;
        self.photo_du_combat = Some(Photo {
            combat: garde.clone(),
            personnage: self.personnage.borrow().clone(),
        });
        Ok(())
    }

    // --- Outils : catalogue et appel ---

    /// Un combat à pied est en cours, et c'est le code qui le mène.
    pub fn a_pied(&self) -> bool {
        self.combat_par_le_code && self.combat.is_some() && self.mode_combat == Some(ModeCombat::APied)
    }

    /// La liste des outils au format OpenAI, à envoyer au LLM à chaque tour.
    pub fn schemas(&self) -> Vec<Value> {
        OUTILS
            .iter()
            .filter(|o| self.visible(o))
            .map(|o| {
                json!({"type": "function", "function": {
                    "name": o.nom,
                    "description": o.description,
                    "parameters": sans_liste_vide(&(o.parametres)(self)),
                }})
            })
            .collect()
    }

    // --- Les familles d'outils (familles) ---

    fn en_poursuite(&self) -> bool {
        self.poursuite.as_ref().is_some_and(|p| p.issue.is_none())
    }

    /// Les familles que l'état du jeu ouvre tout seul.
    pub fn familles_imposees(&self) -> BTreeSet<&'static str> {
        let mut imposees = BTreeSet::new();
        if self.combat.is_some() {
            imposees.insert(familles::COMBAT);
        }
        if self.en_poursuite() {
            imposees.insert(familles::POURSUITE);
        }
        let perso = self.personnage.borrow();
        let offres = self.monde.as_ref().is_some_and(|m| {
            m.autres.get("offres").is_some_and(commerce_vrai) || !monde_::melees_annoncees(m).is_empty()
        });
        if !perso.missions.is_empty() || offres {
            imposees.insert(familles::MISSIONS);
        }
        let a_soigner =
            |etat: Etat, pv: i32, pv_max: i32| etat != Etat::Mort && (etat != Etat::Actif || pv < pv_max);
        let blesse = a_soigner(perso.etat, perso.pv, perso.pv_max())
            || self
                .pnj
                .values()
                .filter_map(|p| sur_place(p, &self.combat))
                .any(|c| c.camp == "allies" && a_soigner(c.fiche.etat(), c.fiche.pv(), c.fiche.pv_max()));
        if perso.folie || blesse {
            imposees.insert(familles::SOINS);
        }
        drop(perso);
        if self.a_la_magie() {
            imposees.insert(familles::MAGIE);
        }
        imposees
    }

    /// Le commerce ne s'ouvre ni en combat ni en poursuite, quel que soit l'outil.
    pub fn famille_interdite(&self, famille: Option<&str>) -> bool {
        famille == Some(familles::COMMERCE) && (self.combat.is_some() || self.en_poursuite())
    }

    /// L'outil est-il sous la main du MJ ? Sans les familles : dès qu'il est disponible.
    pub fn visible(&self, outil: &Outil) -> bool {
        if !(outil.disponible)(self) {
            return false;
        }
        if self.a_pied() {
            return match &self.main_du_mj {
                Some(main) => main.contains(outil.nom),
                None => OUTILS_A_PIED.contains(&outil.nom),
            };
        }
        if !self.familles {
            return true;
        }
        let famille = familles::famille_de(outil.nom);
        if self.famille_interdite(famille) {
            return false;
        }
        match famille {
            None => true,
            Some(f) => self.ouvertes.iter().any(|o| o == f) || self.familles_imposees().contains(f),
        }
    }

    /// Les familles que le MJ peut ouvrir : fermées, avec au moins un outil qui servirait maintenant.
    pub fn familles_fermees(&self) -> Vec<String> {
        if !self.familles {
            return Vec::new();
        }
        familles::FAMILLES
            .iter()
            .filter(|f| !self.famille_interdite(Some(f.nom)))
            .filter(|f| {
                f.outils
                    .iter()
                    .filter_map(|nom| outil(nom))
                    .any(|o| (o.disponible)(self) && !self.visible(o))
            })
            .map(|f| f.nom.to_string())
            .collect()
    }

    /// Les familles sous la main : celles que l'état impose, puis celles que le MJ a ouvertes.
    pub fn familles_ouvertes(&self) -> Vec<String> {
        let imposees = self.familles_imposees();
        let mut ouvertes: Vec<String> = familles::FAMILLES
            .iter()
            .filter(|f| imposees.contains(f.nom))
            .map(|f| f.nom.to_string())
            .collect();
        ouvertes.extend(
            self.ouvertes
                .iter()
                .filter(|f| !imposees.contains(f.as_str()))
                .cloned(),
        );
        ouvertes
    }

    /// Le MJ ouvre une famille. Renvoie celle qui se referme pour lui faire de la place, s'il y en a une.
    pub fn ouvrir_famille(&mut self, famille: &str) -> Option<String> {
        if self.ouvertes.iter().any(|f| f == famille) || self.familles_imposees().contains(famille) {
            return None;
        }
        self.ouvertes.push(famille.to_string());
        if self.ouvertes.len() > familles::PLAFOND {
            Some(self.ouvertes.remove(0))
        } else {
            None
        }
    }

    fn noms_visibles(&self) -> Vec<&'static str> {
        let mut noms: Vec<&'static str> = OUTILS.iter().filter(|o| self.visible(o)).map(|o| o.nom).collect();
        noms.sort_unstable();
        noms
    }

    /// Appelle un outil par son nom, avec ses arguments (un objet JSON, son texte, ou `null`). Ne panique jamais :
    /// les erreurs sont renvoyées en clair, `{"erreur": "…"}`. Chaque appel entre dans le journal.
    pub fn appeler(&mut self, nom: &str, arguments: impl Into<Value>) -> Value {
        let mut arguments: Value = arguments.into();
        let mut ouverture = Dict::new();
        let resultat = self.executer(nom, &mut arguments, &mut ouverture);
        let mut resultat = match resultat {
            Ok(r) => r,
            Err(erreur) => proprietes(vec![("erreur", Value::from(sans_guillemets(&erreur.0)))]),
        };
        for (cle, v) in ouverture {
            resultat.insert(cle, v);
        }
        let resultat = Value::Object(resultat);
        self.journal.push(EntreeJournal {
            outil: nom.to_string(),
            arguments,
            resultat: resultat.clone(),
        });
        resultat
    }

    fn executer(&mut self, nom: &str, arguments: &mut Value, ouverture: &mut Dict) -> Resultat_ {
        let outil = match outil(nom).filter(|o| (o.disponible)(self)) {
            Some(o) => o,
            None => {
                return Err(ErreurOutil(format!(
                    "Outil inconnu : « {nom} ». Outils disponibles : {}.",
                    repr_liste(&self.noms_visibles())
                )));
            }
        };
        if self.a_pied() && !self.visible(outil) {
            return Err(ErreurOutil(format!(
                "Le code mène ce combat : « {nom} » n'est pas à toi ici. Tu as : {}.",
                repr_liste(&self.noms_visibles())
            )));
        }
        if !self.visible(outil) {
            // Le MJ appelle un outil d'une famille fermée : le moteur l'ouvre et exécute l'appel
            let famille = familles::famille_de(nom);
            if self.famille_interdite(famille) {
                return Err(ErreurOutil(format!(
                    "Pas de {} en plein combat ni en poursuite : « {nom} » attendra.",
                    famille.unwrap_or_default()
                )));
            }
            let famille = famille.unwrap_or_default();
            let refermee = self.ouvrir_famille(famille);
            ouverture.insert("famille_ouverte".into(), Value::from(famille));
            if let Some(r) = refermee {
                ouverture.insert("famille_refermee".into(), Value::from(r));
            }
        }
        if let Value::String(texte) = arguments {
            let lu = if texte.trim().is_empty() {
                Value::Object(Map::new())
            } else {
                serde_json::from_str(texte)
                    .map_err(|e| ErreurOutil(format!("Arguments illisibles (JSON invalide) : {e}.")))?
            };
            *arguments = lu;
        }
        let mut dict = match arguments {
            Value::Null => Map::new(),
            Value::Object(d) => d.clone(),
            autre => {
                return Err(ErreurOutil(format!(
                    "Arguments illisibles : {} n'est pas un objet.",
                    repr(autre)
                )));
            }
        };
        self.normaliser(&mut dict);
        *arguments = Value::Object(dict.clone());
        verifier_objet(&dict, &(outil.parametres)(self), "arguments")?;
        let mut resultat = (outil.fonction)(self, &Arguments(dict))?;
        if self.monde.is_some() && self.moment.jour != self.jour_du_monde {
            resultat = fusion(resultat, self.vivre()?); // le temps a passé : le monde a bougé
        }
        Ok(resultat)
    }

    /// Accepte aussi les noms de socle (« Technologie ») là où le schéma attend ceux de l'univers.
    fn normaliser(&self, arguments: &mut Dict) {
        if let Some(Value::String(competence)) = arguments.get("competence") {
            let affiche = self
                .noms_competences
                .iter()
                .filter(|(_, socle)| *socle == competence)
                .map(|(affiche, _)| affiche.clone())
                .next_back();
            if let Some(affiche) = affiche {
                arguments.insert("competence".into(), Value::from(affiche));
            }
        }
    }

    // --- Aides internes ---

    /// Les implants du joueur, avec le catalogue de l'univers.
    pub fn corps_armure_et_armes(&self) -> (Option<crate::equipement::Armure>, Vec<Arme>) {
        let catalogue = self.univers.catalogue();
        let perso = self.personnage.borrow();
        let corps = catalogue.corps(&perso.implants);
        (
            corps.armure().cloned(),
            corps.armes().into_iter().cloned().collect(),
        )
    }

    /// Le véhicule de quelqu'un : celui du joueur, ou celui donné au PNJ à sa création.
    pub fn engin(&self, identifiant: &str) -> Result<Option<&Engin>, ErreurOutil> {
        self.combattant(identifiant)?;
        Ok(if identifiant == JOUEUR {
            self.vehicule.as_ref()
        } else {
            self.engins.get(identifiant)
        })
    }

    /// Le véhicule de quelqu'un, pour le changer.
    pub fn engin_mut(&mut self, identifiant: &str) -> Result<Option<&mut Engin>, ErreurOutil> {
        self.combattant(identifiant)?;
        Ok(if identifiant == JOUEUR {
            self.vehicule.as_mut()
        } else {
            self.engins.get_mut(identifiant)
        })
    }

    /// Tous les engins de la scène : celui du joueur, ceux des PNJ, puis les drones.
    pub fn pour_tous_les_engins(&mut self, mut faire: impl FnMut(&mut Engin)) {
        if let Some(e) = &mut self.vehicule {
            faire(e);
        }
        for e in self.engins.values_mut() {
            faire(e);
        }
        for place in self.pnj.values_mut() {
            if let Some(c) = sur_place_mut(place, &mut self.combat)
                && let Some(drone) = &mut c.drone
            {
                faire(drone);
            }
        }
    }

    /// Pendant une poursuite, la distance dit quelles armes portent (REGLES.md 12.4).
    pub fn verifier_portee(&self, attaquant: &str, cible: &str, arme: &Arme) -> Result<(), ErreurOutil> {
        let Some(p) = self.poursuite.as_ref().filter(|p| p.issue.is_none()) else {
            return Ok(());
        };
        let poursuivant = if attaquant == p.fuyard {
            cible
        } else if cible == p.fuyard {
            attaquant
        } else {
            return Ok(());
        };
        let Some(&distance) = p.distances.get(poursuivant) else {
            return Ok(());
        };
        if distance == crate::poursuite::SEME {
            return Err(ErreurOutil::new("Semé : personne n'est plus à portée."));
        }
        if distance == crate::poursuite::PROCHE && arme.corps_a_corps() {
            return Err(ErreurOutil::new(
                "À « proche », la mêlée ne porte pas : il faut être au contact.",
            ));
        }
        if distance == crate::poursuite::LOIN && arme.portee != crate::equipement::Portee::Longue {
            return Err(ErreurOutil(format!(
                "À « loin », seule la portée longue porte : pas {} ({}).",
                arme.nom,
                arme.portee.valeur()
            )));
        }
        Ok(())
    }

    /// Des dégâts hors des coups (un accident) : blessure grave, agonie, comme en combat.
    pub fn blesser(&mut self, identifiant: &str, degats: i32) -> Result<RapportBlessure, ErreurOutil> {
        let curseur = self.univers.curseur;
        if let (Some(i), Some(combat)) = (self.indice(identifiant), self.combat.as_mut()) {
            return Ok(combat.appliquer_degats(i, degats)?);
        }
        if identifiant != JOUEUR && !self.pnj.contains_key(identifiant) {
            return Err(self.pnj_inconnu(identifiant));
        }
        let place = if identifiant == JOUEUR {
            &mut self.joueur
        } else {
            self.pnj
                .get_mut(identifiant)
                .ok_or_else(|| introuvable(identifiant))?
        };
        let des = des_de(&mut self.combat, &mut self.des);
        match place {
            Place::Ici(c) => Ok(blesser(des, curseur, c, degats)),
            Place::EnCombat(_) => Err(introuvable(identifiant)),
        }
    }

    /// L'armure et les armes implantées du joueur, telles que le combat les voit.
    pub fn equiper_implants(&mut self) -> Result<(), ErreurOutil> {
        if !self.univers.implants.is_empty() {
            let (armure, armes) = self.corps_armure_et_armes();
            let joueur = self.joueur_mut()?;
            joueur.armure_implantee = armure;
            joueur.armes_implantees = armes.into_iter().map(|a| a.nom).collect();
        }
        Ok(())
    }

    /// Vrai si le personnage a un inventaire (les munitions sont comptées).
    pub fn a_un_inventaire(&self) -> bool {
        self.avec_inventaire
    }

    /// Travaille sur l'inventaire du joueur, le temps de `travail`. Refusé sans inventaire.
    pub fn avec_inventaire<R>(
        &self,
        travail: impl FnOnce(&mut Inventaire) -> Result<R, ErreurOutil>,
    ) -> Result<R, ErreurOutil> {
        let mut perso = self
            .personnage
            .try_borrow_mut()
            .map_err(|_| ErreurOutil::new("La fiche du joueur est déjà prise."))?;
        let mut inv = Inventaire::new(&mut perso, &self.univers)?;
        travail(&mut inv)
    }

    /// Les armes que le joueur possède, plus ses armes implantées (des lames-mantis…). Sans inventaire (avant
    /// l'économie) : toute l'armurerie de l'univers.
    pub fn armes_du_joueur(&self) -> Result<Vec<Arme>, ErreurOutil> {
        let mut armes = if self.avec_inventaire {
            self.avec_inventaire(|inv| Ok(inv.armes().into_iter().cloned().collect::<Vec<_>>()))?
        } else {
            self.univers.armes.clone()
        };
        if !self.univers.implants.is_empty() {
            armes.extend(self.corps_armure_et_armes().1);
        }
        Ok(armes)
    }

    /// Reprend, pour chaque arme de l'inventaire, ce que contenait son chargeur à la dernière sauvegarde.
    pub fn charger_les_armes(&mut self) -> Result<(), ErreurOutil> {
        let charges: Vec<(String, Option<i64>)> = self.avec_inventaire(|inv| {
            Ok(inv
                .objets()
                .iter()
                .filter(|o| o.famille == Famille::Arme)
                .map(|o| (o.nom.clone(), o.details.get("charge").and_then(Value::as_i64)))
                .collect())
        })?;
        let mut chargees = Vec::new();
        for (nom, charge) in charges {
            let arme = self.univers.arme(&nom)?;
            if arme.munitions.is_some() {
                let capacite = arme.chargeur().map_or(0, |c| c.capacite);
                chargees.push((nom, charge.unwrap_or(capacite)));
            }
        }
        let joueur = self.joueur_mut()?;
        for (nom, charge) in chargees {
            joueur.munitions.entry(nom).or_insert(charge);
        }
        Ok(())
    }

    /// Écrit dans l'inventaire ce que contient chaque arme, pour la sauvegarde.
    pub fn noter_les_charges(&mut self) -> Result<(), ErreurOutil> {
        if !self.avec_inventaire {
            return Ok(());
        }
        let munitions = self.joueur()?.munitions.clone();
        let univers = &self.univers;
        self.avec_inventaire(|inv| {
            for objet in inv.objets_mut() {
                if objet.famille == Famille::Arme
                    && univers.arme(&objet.nom).is_ok()
                    && let Some(charge) = munitions.get(&objet.nom)
                {
                    objet.details.insert("charge".into(), Value::from(*charge));
                }
            }
            Ok(())
        })
    }

    /// Une arme du joueur, par son nom.
    pub fn arme_par_nom(&self, nom: &str) -> Result<Arme, ErreurOutil> {
        self.armes_du_joueur()?
            .into_iter()
            .find(|a| a.nom == nom)
            .ok_or_else(|| ErreurOutil(format!("Arme inconnue : « {nom} ».")))
    }

    /// L'univers a de la magie : activée, et avec des domaines.
    pub fn a_la_magie(&self) -> bool {
        self.univers.magie_active && !self.univers.domaines.is_empty()
    }

    /// Le joueur connaît tous les sorts de ses deux domaines ; un PNJ, ceux qu'on lui a donnés.
    pub fn sorts_connus(&self, identifiant: &str) -> Result<IndexMap<String, Sort>, ErreurOutil> {
        if !self.a_la_magie() {
            return Ok(IndexMap::new());
        }
        let sorts: Vec<Sort> = if identifiant == JOUEUR {
            let domaines = self.personnage.borrow().domaines.clone();
            self.univers
                .sorts_connus(&domaines)?
                .into_iter()
                .cloned()
                .collect()
        } else {
            let noms = self
                .combattant(identifiant)?
                .fiche
                .pnj()
                .map(|f| f.sorts.clone())
                .unwrap_or_default();
            noms.iter()
                .map(|n| self.univers.sort(n).cloned())
                .collect::<Result<_, _>>()?
        };
        Ok(sorts.into_iter().map(|s| (s.nom.clone(), s)).collect())
    }

    /// Fait vivre le monde jusqu'au jour courant, et renvoie ce que le MJ doit en raconter.
    pub fn vivre(&mut self) -> Resultat_ {
        let jour = self.moment.jour;
        let Some(monde) = self.monde.as_mut() else {
            return Ok(Dict::new());
        };
        monde_::avancer(monde, des_de(&mut self.combat, &mut self.des), jour);
        self.jour_du_monde = jour;
        self.offres()?;
        let mut resultat = Dict::new();
        let univers = &self.univers;
        let Some(monde) = self.monde.as_mut() else {
            return Ok(resultat);
        };
        let fraiches = monde_::nouvelles(monde, monde_::NOUVELLES_AU_MJ);
        if !fraiches.is_empty() {
            resultat.insert("nouvelles_du_monde".into(), en_json(&fraiches));
        }
        if meteo::actif(Some(monde)) {
            meteo::avancer(monde, des_de(&mut self.combat, &mut self.des), jour);
            let vue = meteo::decrire(monde, &|c| univers.nom_affiche(c).to_string());
            resultat.insert("temps_du_jour".into(), en_json(&vue));
        }
        Ok(resultat)
    }

    /// Les noms des PNJ connus de la mémoire, vivants.
    fn contacts(&self) -> Vec<String> {
        self.memoire
            .pnj
            .iter()
            .filter(|(i, _)| !self.memoire.est_mort(i))
            .map(|(_, p)| p.nom.clone())
            .collect()
    }

    /// Les offres de mission ouvertes là où est le joueur, tenues à jour (REGLES.md 14.8).
    pub fn offres(&mut self) -> Result<Vec<Dict>, ErreurOutil> {
        let contacts = self.contacts();
        let cran = self.personnage.borrow().cran.clone();
        let jour = self.moment.jour;
        let Some(monde) = self.monde.as_mut() else {
            return Ok(Vec::new());
        };
        Ok(missions::renouveler(
            monde,
            des_de(&mut self.combat, &mut self.des),
            jour,
            &cran,
            &contacts,
        ))
    }

    /// Les effets des sorts ne survivent ni à la fin d'un combat, ni à la fin de la demi-journée.
    pub fn oublier_les_effets(&mut self) {
        let places = std::iter::once(&mut self.joueur).chain(self.pnj.values_mut());
        for place in places {
            if let Some(c) = sur_place_mut(place, &mut self.combat) {
                c.effets.clear();
            }
        }
    }

    /// Les lignes du compte rendu des appels du round en cours.
    pub fn evenements_du_round(&self) -> Vec<String> {
        self.journal
            .get(self.debut_round..)
            .unwrap_or_default()
            .iter()
            .flat_map(|e| compte_rendu::decrire(&e.outil, &e.arguments, &e.resultat, self))
            .collect()
    }

    /// Abandonne le combat en cours sans le clore (`session.combat = None`) : chacun retourne dans la session.
    pub fn abandonner_combat(&mut self) {
        self.fermer_combat();
    }

    /// Fait entrer un drone dans la session : un nouveau PNJ, rangé hors combat ou dans le combat en cours.
    fn ranger_drone(
        &mut self,
        identifiant: &str,
        drone: Combattant,
        operateur: Option<&str>,
    ) -> Result<(), ErreurOutil> {
        if let Some(op) = operateur {
            self.operateurs.insert(identifiant.to_string(), op.to_string());
        }
        self.ranger_pnj(identifiant, drone);
        if self.combat.is_some() {
            self.faire_entrer(identifiant)?;
        }
        Ok(())
    }

    /// L'opérateur d'un drone télépiloté.
    pub fn operateur(&self, identifiant: &str) -> Option<&str> {
        self.operateurs.get(identifiant).map(String::as_str)
    }
}

/// Charge une arme (son chargeur d'origine plein), comme `Combattant._charger`.
fn charger(combattant: &mut Combattant, arme: &Arme) {
    if let Some(chargeur) = arme.chargeur() {
        combattant.munitions.insert(arme.nom.clone(), chargeur.capacite);
    }
}

impl Contexte for Session {
    fn nom_affiche(&self, competence: &str) -> String {
        self.univers.nom_affiche(competence).to_string()
    }

    fn nom_du_combattant(&self, qui: &str) -> String {
        self.combattant(qui)
            .map_or_else(|_| qui.to_string(), |c| c.nom().to_string())
    }

    fn monnaie(&self) -> String {
        self.univers.monnaie.clone()
    }
}

// --- L'état des combattants, des engins et de la poursuite ----------------------------------------------------

/// Les effets des sorts sur un combattant, en clair.
pub(crate) fn effets(c: &Combattant) -> Vec<String> {
    c.effets
        .iter()
        .map(|e| match e.nature.as_str() {
            "protection" => format!("{} (armure +{})", e.sort, e.valeur),
            "attaque" => format!("{} (persistant)", e.sort),
            n if n == NATURE_IEM => format!("{} (électronique coupée)", e.sort),
            _ => format!("{} ({} à ses jets)", e.sort, signe(e.valeur)),
        })
        .collect()
}

/// L'état d'un combattant, tel que le MJ le lit.
pub(crate) fn etat_combattant(session: &Session, identifiant: &str, c: &Combattant) -> Dict {
    let f = &c.fiche;
    let mut etat = proprietes(vec![
        ("nom", Value::from(c.nom())),
        ("pv", Value::from(f.pv())),
        ("pv_max", Value::from(f.pv_max())),
        ("etat", Value::from(f.etat().valeur())),
        ("blessure_grave", Value::from(f.blessure_grave())),
        ("arme", texte_ou_null(c.arme.as_ref().map(|a| a.nom.as_str()))),
        ("armure", texte_ou_null(c.armure.as_ref().map(|a| a.nom.as_str()))),
    ]);
    if let Some(arme) = &c.arme {
        if let Some(calibre) = arme.calibre.as_deref().filter(|t| !t.is_empty()) {
            etat.insert("calibre".into(), Value::from(calibre));
        }
        if arme.munitions.is_some() {
            etat.insert("munitions".into(), en_json(&c.munitions_restantes()));
        }
        if let Some(zone) = arme.zone.as_deref().filter(|t| !t.is_empty()) {
            etat.insert("arme_de_zone".into(), Value::from(zone));
        }
    }
    if c.drone.is_some() {
        let mode = match session
            .operateur(identifiant)
            .and_then(|op| session.combattant(op).ok())
        {
            Some(op) => format!("télépiloté par {}", op.nom()),
            None => "autonome".to_string(),
        };
        etat.insert("drone".into(), Value::from(mode));
    }
    if let Some(pnj) = f.pnj().filter(|p| !p.sorts.is_empty()) {
        etat.insert("pm".into(), Value::from(pnj.pm));
    }
    if !c.effets.is_empty() {
        etat.insert("effets_magiques".into(), en_json(&effets(c)));
    }
    etat
}

/// L'état d'un engin.
pub(crate) fn etat_engin(e: &Engin) -> Dict {
    let mut etat = proprietes(vec![
        ("nom", Value::from(e.nom())),
        ("structure", Value::from(e.structure)),
        ("structure_max", Value::from(e.modele.structure_max())),
        ("etat", Value::from(e.etat())),
        ("vitesse", Value::from(e.vitesse())),
        ("maniabilite", Value::from(e.maniabilite())),
        ("blindage", Value::from(e.modele.blindage_total())),
    ]);
    if e.modele.nitro() {
        let nitro = if e.nitro_utilisee { "utilisée" } else { "prête" };
        etat.insert("nitro".into(), Value::from(nitro));
    }
    etat
}

/// L'état de la poursuite en cours.
pub(crate) fn etat_poursuite(session: &Session) -> Dict {
    let Some(p) = &session.poursuite else {
        return Dict::new();
    };
    let distances: Dict = p
        .poursuivants
        .iter()
        .map(|i| (i.clone(), texte_ou_null(p.distance(i))))
        .collect();
    let abandons: Vec<&String> = p.abandons.iter().collect();
    let mut etat = proprietes(vec![
        ("zone", Value::from(p.zone.as_str())),
        ("round", Value::from(p.round)),
        ("fuyard", Value::from(session.nom_du_combattant(&p.fuyard))),
        ("distances", Value::Object(distances)),
        ("abandons", en_json(&abandons)),
    ]);
    if let Some(issue) = &p.issue {
        etat.insert("issue".into(), Value::from(issue.as_str()));
    }
    etat
}
