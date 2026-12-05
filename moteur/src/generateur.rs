//! Le générateur d'univers (REGLES.md 1.3) : une campagne ne crée rien de zéro.
//!
//! 1. Le joueur choisit le genre, le cadre et les réglages ; ils sont préremplis par genre (REGLES.md 1.2).
//! 2. Le filtre de la bibliothèque ne garde que ce qui a droit au genre et à la magie.
//! 3. Le générateur pioche dedans, et le LLM adapte les noms au cadre : il propose, le code vérifie chaque
//!    proposition et garde les noms de la bibliothèque en cas de doute.
//! 4. L'univers est écrit dans le dossier de la campagne : une copie figée, que l'évolution de la bibliothèque ne
//!    touche plus.
//!
//! L'univers se manipule sous sa forme JSON (`Dict`), comme les `dict` de la 0.3 : la composition, les retraits,
//! les renommages et les parcours ajoutés gardent l'ordre des clés, et le fichier écrit est celui de la 0.3. Le
//! moteur ([`Univers::depuis_json`]) le vérifie à chaque étape.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::io;
use std::path::PathBuf;

use indexmap::IndexMap;
use serde_json::{Value, json};
use thiserror::Error;

use crate::bibliotheque::{
    self, ANNEES, Bibliotheque, BibliothequeInvalide, Composition, GENRES, ORDRE_RETRAIT,
};
use crate::campagne::{Campagne, blancs_resserres, ecrire_atomique, strip_python};
use crate::commerce::vrai;
use crate::equipement::Qualite;
use crate::llm::{DELAI_REPONSE, Discuter, ErreurLLM, Options};
use crate::noms::repr_texte;
use crate::personnage::{Dict, NB_COMPETENCES_PARCOURS};
use crate::reglages::Curseur;
use crate::ressources;
use crate::sante_mentale::Choc;
use crate::univers::{Univers, UniversInvalide, charger_univers};

pub use crate::bibliotheque::{calibres_par_epoque, retraits_par_epoque};

pub const ACTIVEE: &str = "activée";
pub const DESACTIVEE: &str = "désactivée";
pub const OPTION: &str = "option";
pub const NOM_MAX: usize = 60;
pub const CADRE_MAX: usize = 400;

/// Les catégories d'objets que le LLM peut renommer, avec leur libellé.
pub const CATEGORIES: [(&str, &str); 4] = [
    ("armes", "les armes"),
    ("armures", "les armures"),
    ("implants", "les implants"),
    ("vehicules", "les véhicules"),
];
/// Ce qu'un univers garde au moins après les retraits.
pub const MINIMUMS: [(&str, usize); 3] = [("armes", 5), ("armures", 2), ("vehicules", 0)];
pub const NOM_OBJET_MAX: usize = 40;
pub const CADRE_PROPOSE_MAX: usize = 300;
pub const DESCRIPTION_MAX: usize = 600;
pub const OBJET_MAX: usize = 80;
pub const ESSAIS: usize = 2;
// Les parcours (REGLES.md 5) : de 15 à 30 par univers, ajoutés par paquets de 5
pub const PARCOURS_MIN: usize = 15;
pub const PARCOURS_MAX: usize = 30;
pub const PAQUET: usize = 5;
pub const PAQUETS_MAX: usize = 4;
pub const OPTIONS_PAR_CASE: usize = 3;
pub const OBJETS_RACONTES: (usize, usize) = (3, 4);
pub const RIEN: &str = "rien";

// --- Les erreurs -----------------------------------------------------------------------------------------

/// Les choix du joueur ne respectent pas les règles du genre. `erreurs` les liste tous.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("Choix invalides :\n- {}", .erreurs.join("\n- "))]
pub struct ChoixInvalide {
    pub erreurs: Vec<String>,
}

impl ChoixInvalide {
    /// L'erreur qui porte ces problèmes.
    pub fn new(erreurs: Vec<String>) -> Self {
        Self { erreurs }
    }
}

/// Ce qui peut empêcher de générer l'univers d'une campagne.
#[derive(Debug, Error)]
pub enum ErreurGenerateur {
    #[error(transparent)]
    Choix(#[from] ChoixInvalide),
    #[error(transparent)]
    Univers(#[from] UniversInvalide),
    #[error(transparent)]
    Bibliotheque(#[from] BibliothequeInvalide),
    #[error(transparent)]
    Llm(#[from] ErreurLLM),
    /// L'univers d'une campagne est une copie figée : on ne l'écrase jamais (le `FileExistsError` de la 0.3).
    #[error("La campagne a déjà son univers : {}", .0.display())]
    DejaCree(PathBuf),
    #[error(transparent)]
    Io(#[from] io::Error),
}

// --- Les choix du joueur ---------------------------------------------------------------------------------

/// Ce que le joueur choisit pour sa campagne.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choix {
    pub genre: String,
    pub nom: String,
    pub cadre: String,
    pub magie: bool,
    /// La valeur d'un [`Curseur`].
    pub curseur: String,
    pub monde_impitoyable: bool,
    /// Les noms des chocs banals (`Choc`).
    pub chocs_banals: Vec<String>,
    /// L'année du cadre : ce qui apparaît plus tard est retiré (sinon, le LLM la déduit).
    pub annee: Option<i64>,
}

impl Choix {
    /// Un choix avec les valeurs par défaut de la 0.3 (pas de cadre, pas de magie, curseur standard).
    pub fn new(genre: &str, nom: &str) -> Self {
        Self {
            genre: genre.to_string(),
            nom: nom.to_string(),
            cadre: String::new(),
            magie: false,
            curseur: Curseur::Standard.valeur().to_string(),
            monde_impitoyable: false,
            chocs_banals: Vec::new(),
            annee: None,
        }
    }
}

/// La longueur d'un texte comme la compte Python (en caractères).
fn longueur(texte: &str) -> usize {
    texte.chars().count()
}

/// La fiche d'un genre, et son statut de magie.
fn statut_magie(bibliotheque: &Bibliotheque, genre: &str) -> Option<String> {
    bibliotheque
        .genres
        .get(genre)?
        .get("magie")?
        .get("statut")?
        .as_str()
        .map(str::to_string)
}

/// Les réglages préremplis du genre (REGLES.md 1.2) : le joueur peut ensuite tout changer, sauf la magie là où le
/// genre l'impose. `nom` vide : le nom du genre.
pub fn choix_par_defaut(
    bibliotheque: &Bibliotheque,
    genre: &str,
    nom: &str,
    cadre: &str,
    annee: Option<i64>,
) -> Result<Choix, ChoixInvalide> {
    let Some(fiche) = bibliotheque.genres.get(genre) else {
        return Err(ChoixInvalide::new(vec![format!(
            "Genre inconnu : « {genre} ». Genres : {}.",
            GENRES.join(", ")
        )]));
    };
    let reglages = fiche.get("reglages");
    let reglage = |cle: &str| reglages.and_then(|r| r.get(cle));
    Ok(Choix {
        genre: genre.to_string(),
        nom: if nom.is_empty() { genre } else { nom }.to_string(),
        cadre: cadre.to_string(),
        magie: statut_magie(bibliotheque, genre).as_deref() == Some(ACTIVEE),
        curseur: reglage("curseur")
            .and_then(Value::as_str)
            .unwrap_or(Curseur::Standard.valeur())
            .to_string(),
        monde_impitoyable: reglage("monde_impitoyable")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        chocs_banals: reglage("chocs_banals")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        annee,
    })
}

/// Les choix du joueur sont-ils permis par les règles du genre ? (vide s'ils le sont)
pub fn verifier_choix(bibliotheque: &Bibliotheque, choix: &Choix) -> Vec<String> {
    if !bibliotheque.genres.contains_key(&choix.genre) {
        return vec![format!("Genre inconnu : « {} ».", choix.genre)];
    }
    let mut erreurs = Vec::new();
    if strip_python(&choix.nom).is_empty() || longueur(&choix.nom) > NOM_MAX {
        erreurs.push(format!("Le nom de l'univers : de 1 à {NOM_MAX} caractères."));
    }
    if longueur(&choix.cadre) > CADRE_MAX {
        erreurs.push(format!("Le cadre : {CADRE_MAX} caractères au plus."));
    }
    let statut = statut_magie(bibliotheque, &choix.genre);
    if statut.as_deref() == Some(DESACTIVEE) && choix.magie {
        erreurs.push(format!("Pas de magie en {}.", choix.genre));
    }
    if statut.as_deref() == Some(ACTIVEE) && !choix.magie {
        erreurs.push(format!(
            "La magie fait partie du genre {} : elle reste activée.",
            choix.genre
        ));
    }
    if Curseur::depuis_valeur(&choix.curseur).is_none() {
        erreurs.push(format!("Curseur inconnu « {} ».", choix.curseur));
    }
    erreurs.extend(
        choix
            .chocs_banals
            .iter()
            .filter(|c| Choc::depuis_nom(c).is_none())
            .map(|c| format!("Choc inconnu « {c} ».")),
    );
    if let Some(annee) = choix.annee
        && !(ANNEES.0..=ANNEES.1).contains(&annee)
    {
        erreurs.push(format!("L'année du cadre va de {} à {}.", ANNEES.0, ANNEES.1));
    }
    erreurs
}

/// L'univers relu et vérifié par le moteur (`univers_depuis_dict`).
fn univers_de(donnees: &Dict) -> Result<Univers, UniversInvalide> {
    Univers::depuis_json(&Value::Object(donnees.clone()), false)
}

/// Le JSON de l'univers, composé depuis la bibliothèque et vérifié par le moteur. Rend [`ChoixInvalide`], ou
/// [`UniversInvalide`] si l'univers composé enfreint les règles.
pub fn generer(bibliotheque: &Bibliotheque, choix: &Choix) -> Result<Dict, ErreurGenerateur> {
    let erreurs = verifier_choix(bibliotheque, choix);
    if !erreurs.is_empty() {
        return Err(ChoixInvalide::new(erreurs).into());
    }
    let composition = Composition {
        cadre: strip_python(&choix.cadre).to_string(),
        curseur: choix.curseur.clone(),
        monde_impitoyable: choix.monde_impitoyable,
        chocs_banals: choix.chocs_banals.clone(),
        en_plus: Dict::new(),
    };
    let donnees = bibliotheque
        .composer(&choix.genre, choix.magie, strip_python(&choix.nom), &composition)
        .map_err(|e| ChoixInvalide::new(vec![e.0]))?;
    univers_de(&donnees)?; // le moteur vérifie tout avant qu'on l'écrive
    Ok(donnees)
}

/// Génère l'univers et l'écrit dans le dossier de la campagne. Avec un serveur, le LLM adapte les noms au cadre.
/// C'est une copie figée : on ne l'écrase jamais ([`ErreurGenerateur::DejaCree`] si elle existe). `bibliotheque` :
/// celle du jeu si `None`. `gardes` : les parcours qui doivent rester (celui d'un personnage prêt).
pub fn creer_campagne(
    campagne: &Campagne,
    choix: &Choix,
    bibliotheque: Option<&Bibliotheque>,
    serveur: Option<&dyn Discuter>,
    budget: Option<u32>,
    gardes: &BTreeSet<String>,
) -> Result<(Univers, Option<Adaptation>), ErreurGenerateur> {
    let chemin = campagne.univers();
    if chemin.exists() {
        return Err(ErreurGenerateur::DejaCree(chemin));
    }
    let bibliotheque = match bibliotheque {
        Some(b) => b,
        None => bibliotheque::charger()?,
    };
    let mut donnees = generer(bibliotheque, choix)?;
    let mut adaptation = None;
    match serveur {
        None => {
            // sans LLM : les noms de la bibliothèque, et les calibres de l'époque choisie
            let a = Adaptation {
                calibres: calibres_par_epoque(&donnees, choix.annee),
                ..Adaptation::new(&choix.nom, &choix.cadre, choix.annee)
            };
            donnees = appliquer(&donnees, &a);
        }
        Some(serveur) => {
            let mut a = adapter(serveur, &donnees, choix, budget, gardes)?;
            let adapte = appliquer(&donnees, &a);
            match univers_de(&adapte) {
                Ok(_) => {
                    donnees = adapte;
                    adaptation = Some(a);
                }
                Err(erreur) => {
                    // ne devrait pas arriver : on garde la bibliothèque, sans rien perdre
                    a.refus.extend(
                        erreur
                            .erreurs
                            .iter()
                            .map(|e| format!("univers adapté refusé : {e}")),
                    );
                    let repli = Adaptation {
                        refus: a.refus,
                        ..Adaptation::new(&a.nom, &a.cadre, None)
                    };
                    donnees.insert("nom".into(), Value::from(repli.nom.as_str()));
                    donnees.insert("cadre".into(), Value::from(repli.cadre.as_str()));
                    adaptation = Some(repli);
                }
            }
        }
    }
    fs::create_dir_all(&campagne.dossier)?;
    let texte = serde_json::to_string_pretty(&donnees).map_err(io::Error::other)? + "\n";
    ecrire_atomique(&chemin, &texte)?;
    Ok((charger_univers(&chemin, false)?, adaptation))
}

// --- Le LLM adapte les noms au cadre ---------------------------------------------------------------------
//
// Le LLM passe par des outils, comme le MJ : il ne peut proposer qu'un nom pour un objet qui existe (liste
// fermée). Le code valide chaque renommage ; un mauvais est écarté seul, la catégorie a droit à une relance avec
// ses erreurs, puis on garde les noms de la bibliothèque.

/// Ce que le LLM a apporté, étape par étape, et ce que le code a écarté.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Adaptation {
    pub nom: String,
    pub cadre: String,
    pub annee: Option<i64>,
    /// Retirés par le code : apparus après l'année du cadre.
    pub retraits_epoque: IndexMap<String, Vec<String>>,
    /// Arme (nom de la bibliothèque) → son calibre.
    pub calibres: IndexMap<String, String>,
    /// Catégorie → objets retirés par le LLM.
    pub retraits: IndexMap<String, Vec<String>>,
    /// Catégorie → {ancien : nouveau}.
    pub renommages: IndexMap<String, IndexMap<String, String>>,
    pub parcours_retires: Vec<String>,
    pub parcours_renommes: IndexMap<String, String>,
    /// Nom, description, compétences (du socle), équipement.
    pub parcours_ajoutes: Vec<Dict>,
    pub refus: Vec<String>,
}

impl Adaptation {
    /// Une adaptation qui ne change que le nom, le cadre et l'année.
    pub fn new(nom: &str, cadre: &str, annee: Option<i64>) -> Self {
        Self {
            nom: nom.to_string(),
            cadre: cadre.to_string(),
            annee,
            ..Self::default()
        }
    }
}

fn outil(nom: &str, description: &str, proprietes: Value, requis: &[&str]) -> Value {
    json!({"type": "function", "function": {"name": nom, "description": description, "parameters": {
        "type": "object", "properties": proprietes, "required": requis, "additionalProperties": false}}})
}

fn liste(valeurs: &[String], maximum: Option<usize>) -> Value {
    let mut schema = json!({"type": "array", "items": {"type": "string", "enum": valeurs}});
    if let (Some(maximum), Some(objet)) = (maximum, schema.as_object_mut()) {
        objet.insert("maxItems".into(), Value::from(maximum));
    }
    schema
}

fn paires(noms: &[String]) -> Value {
    json!({"type": "array", "items": {
        "type": "object", "properties": {"de": {"type": "string", "enum": noms}, "vers": {"type": "string"}},
        "required": ["de", "vers"], "additionalProperties": false}})
}

/// L'outil `nommer_univers` : un nom, un cadre et une année (« Surprends-moi », ou ce qui manque au joueur).
pub fn outil_nommer() -> Value {
    outil(
        "nommer_univers",
        "Donner un nom, un cadre et une année à l'univers.",
        json!({
            "nom": {"type": "string", "description": format!("Le nom de l'univers, {NOM_MAX} caractères au plus.")},
            "cadre": {"type": "string", "description": "Le cadre en deux phrases : où, quand, l'ambiance."},
            "annee": {"type": "integer",
                      "description": "L'année où se passe la campagne (négative avant notre ère)."},
        }),
        &["nom", "cadre", "annee"],
    )
}

/// L'outil `retirer`, fermé sur les noms d'une catégorie.
pub fn outil_retirer(noms: &[String]) -> Value {
    outil(
        "retirer",
        "Retirer les objets qui n'existent pas dans le cadre ou à son époque (liste vide si tous y ont leur place).",
        json!({"retirer": liste(noms, None)}),
        &["retirer"],
    )
}

/// L'outil `renommer`, fermé sur les noms d'une catégorie.
pub fn outil_renommer(noms: &[String]) -> Value {
    outil(
        "renommer",
        "Renommer les objets qui jurent avec le cadre (liste vide si aucun).",
        json!({"renommages": paires(noms)}),
        &["renommages"],
    )
}

/// L'outil `trier_parcours`, fermé sur les parcours de l'univers.
pub fn outil_trier_parcours(noms: &[String]) -> Value {
    outil(
        "trier_parcours",
        "Retirer les parcours qui n'ont pas leur place dans le cadre, et renommer ceux dont le nom jure (listes \
         vides si rien ne change).",
        json!({"retirer": liste(noms, None), "renommer": paires(noms)}),
        &["retirer", "renommer"],
    )
}

/// Ce qu'un parcours peut proposer au départ (REGLES.md 5), case par case.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OptionsDepart {
    pub armes: Vec<String>,
    pub armures: Vec<String>,
    pub implants: Vec<String>,
    pub vehicules: Vec<String>,
}

impl OptionsDepart {
    /// Les options d'une case (« armes », « armures », « implants », « vehicules »).
    pub fn case(&self, case: &str) -> &[String] {
        match case {
            "armes" => &self.armes,
            "armures" => &self.armures,
            "implants" => &self.implants,
            "vehicules" => &self.vehicules,
            _ => &[],
        }
    }
}

/// L'outil `ajouter_parcours` : de 0 à `maximum` parcours, leurs 8 compétences et leurs listes de départ fermées.
pub fn outil_ajouter_parcours(options: &OptionsDepart, competences: &[String], maximum: usize) -> Value {
    let avec_rien =
        |valeurs: &[String]| -> Vec<String> { valeurs.iter().cloned().chain([RIEN.to_string()]).collect() };
    let mut equipement = Dict::new();
    equipement.insert(
        "armes".into(),
        liste(&avec_rien(&options.armes), Some(OPTIONS_PAR_CASE)),
    );
    equipement.insert(
        "armures".into(),
        liste(&avec_rien(&options.armures), Some(OPTIONS_PAR_CASE)),
    );
    equipement.insert(
        "objets".into(),
        json!({"type": "array", "items": {"type": "string"}, "minItems": OBJETS_RACONTES.0,
               "maxItems": OBJETS_RACONTES.1, "description": "Des objets racontés, sans bonus chiffré."}),
    );
    if !options.implants.is_empty() {
        equipement.insert(
            "implants".into(),
            liste(&options.implants, Some(OPTIONS_PAR_CASE)),
        );
    }
    if !options.vehicules.is_empty() {
        equipement.insert(
            "vehicules".into(),
            liste(&options.vehicules, Some(OPTIONS_PAR_CASE)),
        );
    }
    let mut competences_schema = liste(competences, None);
    if let Some(objet) = competences_schema.as_object_mut() {
        objet.insert("minItems".into(), Value::from(NB_COMPETENCES_PARCOURS));
        objet.insert("maxItems".into(), Value::from(NB_COMPETENCES_PARCOURS));
    }
    let parcours = json!({"type": "object", "properties": {
        "nom": {"type": "string", "description": format!("Le métier, {NOM_OBJET_MAX} caractères au plus.")},
        "description": {"type": "string", "description": "Trois phrases : ce qu'il fait, comment le monde le voit, \
                                                          sa force et sa faiblesse."},
        "competences": competences_schema,
        "equipement": {"type": "object", "properties": equipement, "required": ["armes", "armures", "objets"],
                       "additionalProperties": false},
    }, "required": ["nom", "description", "competences", "equipement"], "additionalProperties": false});
    outil(
        "ajouter_parcours",
        &format!("Ajouter de 0 à {maximum} parcours propres au cadre."),
        json!({"parcours": {"type": "array", "items": parcours, "maxItems": maximum}}),
        &["parcours"],
    )
}

/// Remplace les champs `{nom}` d'un modèle en une passe, comme `str.format` (un champ remplacé n'est pas relu).
fn formater(modele: &str, champs: &[(&str, &str)]) -> String {
    let mut sortie = String::with_capacity(modele.len());
    let mut reste = modele;
    while let Some(debut) = reste.find('{') {
        sortie.push_str(reste.get(..debut).unwrap_or_default());
        let apres = reste.get(debut..).unwrap_or_default();
        match champs
            .iter()
            .find(|(cle, _)| apres.starts_with(&format!("{{{cle}}}")))
        {
            Some((cle, valeur)) => {
                sortie.push_str(valeur);
                reste = apres.get(cle.len() + 2..).unwrap_or_default();
            }
            None => {
                sortie.push('{');
                reste = apres.get(1..).unwrap_or_default();
            }
        }
    }
    sortie.push_str(reste);
    sortie
}

fn consigne(choix: &Choix, nom: &str, cadre: &str) -> Value {
    // les fins de ligne lues comme `read_text` de Python : le dépôt peut les avoir en « \r\n »
    let modele = ressources::prompt("generateur.md")
        .unwrap_or_default()
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let cadre = if cadre.is_empty() { "à inventer" } else { cadre };
    let texte = formater(
        &modele,
        &[("genre", &choix.genre), ("nom", nom), ("cadre", cadre)],
    );
    json!({"role": "system", "content": texte})
}

fn message(role: &str, contenu: &str) -> Value {
    json!({"role": role, "content": contenu})
}

/// `str(valeur)` en Python.
pub(crate) fn texte_python(valeur: Option<&Value>) -> String {
    match valeur {
        None | Some(Value::Null) => "None".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        Some(autre) => repr_python(autre),
    }
}

/// `repr(valeur)` en Python, pour les messages.
pub(crate) fn repr_python(valeur: &Value) -> String {
    match valeur {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => repr_texte(s),
        Value::Array(a) => format!("[{}]", a.iter().map(repr_python).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => format!(
            "{{{}}}",
            o.iter()
                .map(|(k, v)| format!("{}: {}", repr_texte(k), repr_python(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// `str(d.get(cle, ""))` en Python.
pub(crate) fn chaine(d: &Dict, cle: &str) -> String {
    d.get(cle).map_or_else(String::new, |v| texte_python(Some(v)))
}

/// Les arguments du premier appel à l'outil `nom` dans une réponse du serveur : `None` s'il ne l'a pas appelé,
/// `Some(None)` si ses arguments sont illisibles.
pub(crate) fn arguments_de(reponse: &Value, nom: &str) -> Option<Option<Dict>> {
    let message = reponse.get("choices")?.get(0)?.get("message")?;
    let appel = message
        .get("tool_calls")
        .and_then(Value::as_array)?
        .iter()
        .find(|a| {
            a.get("function")
                .and_then(|f| f.get("name"))
                .and_then(Value::as_str)
                == Some(nom)
        })?;
    let arguments = appel.get("function").and_then(|f| f.get("arguments"));
    let lus = match arguments {
        Some(Value::String(texte)) => serde_json::from_str::<Value>(texte).ok(),
        Some(autre) => Some(autre.clone()),
        None => None,
    };
    Some(match lus {
        Some(Value::Object(d)) => Some(d),
        _ => None,
    })
}

/// Envoie une demande avec un seul outil.
pub(crate) fn interroger(
    serveur: &dyn Discuter,
    messages: &[Value],
    outil: &Value,
    budget: Option<u32>,
) -> Result<Value, ErreurLLM> {
    let outils = [outil.clone()];
    let options = Options {
        outils: Some(&outils),
        budget,
        ..Options::default()
    };
    serveur.discuter(messages, &options, DELAI_REPONSE)
}

fn nom_d_outil(outil: &Value) -> &str {
    outil
        .get("function")
        .and_then(|f| f.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
}

/// Les arguments du premier appel à cet outil, ou `None` si le modèle ne l'a pas appelé (ou illisiblement).
fn appel_outil(
    serveur: &dyn Discuter,
    messages: &[Value],
    outil: &Value,
    budget: Option<u32>,
) -> Result<Option<Dict>, ErreurLLM> {
    let reponse = interroger(serveur, messages, outil, budget)?;
    Ok(arguments_de(&reponse, nom_d_outil(outil)).flatten())
}

/// Un appel d'outil validé par le code, avec une relance qui liste les erreurs. `valider(arguments)` rend
/// (résultat, erreurs). Rend le dernier résultat (`None` si l'outil n'a pas été appelé) et ses erreurs.
fn demander<T>(
    serveur: &dyn Discuter,
    consigne: &Value,
    demande: &str,
    outil: &Value,
    valider: impl Fn(&Dict) -> (T, Vec<String>),
    budget: Option<u32>,
) -> Result<(Option<T>, Vec<String>), ErreurLLM> {
    let mut messages = vec![consigne.clone(), message("user", demande)];
    let nom = nom_d_outil(outil);
    let mut dernier = (None, Vec::new());
    for essai in 0..ESSAIS {
        let (resultat, erreurs) = match appel_outil(serveur, &messages, outil, budget)? {
            Some(arguments) => {
                let (resultat, erreurs) = valider(&arguments);
                (Some(resultat), erreurs)
            }
            None => (None, vec![format!("Tu n'as pas appelé l'outil {nom}.")]),
        };
        if erreurs.is_empty() || essai == ESSAIS - 1 {
            return Ok((resultat, erreurs));
        }
        let relance = format!(
            "Ta proposition a des erreurs ; recommence en les corrigeant :\n{}",
            erreurs
                .iter()
                .map(|e| format!("- {e}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
        messages = vec![
            consigne.clone(),
            message("user", demande),
            message("user", &relance),
        ];
        dernier = (resultat, erreurs);
    }
    Ok(dernier)
}

fn nom_et_cadre(arguments: Option<&Dict>) -> (String, String, Option<i64>) {
    let Some(arguments) = arguments.filter(|a| !a.is_empty()) else {
        return (String::new(), String::new(), None);
    };
    let nom = blancs_resserres(&chaine(arguments, "nom"));
    let cadre = blancs_resserres(&chaine(arguments, "cadre"));
    let annee = arguments
        .get("annee")
        .filter(|a| a.is_i64() || a.is_u64())
        .and_then(Value::as_i64)
        .filter(|a| (ANNEES.0..=ANNEES.1).contains(a));
    let nom = if (1..=NOM_MAX).contains(&longueur(&nom)) {
        nom
    } else {
        String::new()
    };
    let cadre = if (1..=CADRE_PROPOSE_MAX).contains(&longueur(&cadre)) {
        cadre
    } else {
        String::new()
    };
    (nom, cadre, annee)
}

/// « Surprends-moi » : le LLM propose un nom et un cadre ; le joueur garde ou relance. `deja_vus` : les cadres
/// déjà refusés, pour qu'il en propose un autre.
pub fn proposer_cadre(
    serveur: &dyn Discuter,
    choix: &Choix,
    budget: Option<u32>,
    deja_vus: &[String],
) -> Result<Choix, ErreurGenerateur> {
    let mut demande = format!("Invente un cadre original pour une campagne de {}.", choix.genre);
    if !deja_vus.is_empty() {
        demande += &format!(" Pas ceux-ci, déjà refusés : {}", deja_vus.join(" | "));
    }
    for _ in 0..ESSAIS {
        let messages = [consigne(choix, &choix.nom, ""), message("user", &demande)];
        let arguments = appel_outil(serveur, &messages, &outil_nommer(), budget)?;
        let (nom, cadre, annee) = nom_et_cadre(arguments.as_ref());
        if !nom.is_empty() && !cadre.is_empty() {
            return Ok(Choix {
                nom,
                cadre,
                annee,
                ..choix.clone()
            });
        }
    }
    Err(ChoixInvalide::new(vec![
        "Le MJ n'a pas su proposer de cadre : écris-en un toi-même.".to_string(),
    ])
    .into())
}

fn objets_de<'a>(donnees: &'a Dict, cle: &str) -> impl Iterator<Item = &'a Value> {
    donnees.get(cle).and_then(Value::as_array).into_iter().flatten()
}

/// Les noms d'une catégorie de l'univers (« armes », « armures », « implants », « vehicules »).
pub fn noms_de(donnees: &Dict, categorie: &str) -> Vec<String> {
    if categorie == "implants" {
        return donnees
            .get("implants")
            .and_then(Value::as_object)
            .map(|catalogue| {
                objets_de(catalogue, "implants")
                    .map(|i| texte_python(i.get("nom")))
                    .collect()
            })
            .unwrap_or_default();
    }
    objets_de(donnees, categorie)
        .map(|x| texte_python(x.get("nom")))
        .collect()
}

/// Tous les noms d'objets de l'univers.
pub fn tous_les_noms(donnees: &Dict) -> HashSet<String> {
    CATEGORIES.iter().flat_map(|(c, _)| noms_de(donnees, c)).collect()
}

fn libelle(categorie: &str) -> &'static str {
    CATEGORIES
        .iter()
        .find(|(c, _)| *c == categorie)
        .map_or("", |(_, l)| *l)
}

// --- Les validations : le code décide de ce que le LLM propose -------------------------------------------

/// Les éléments d'une liste, sans doublon, dans l'ordre (`dict.fromkeys`).
fn sans_doublon(valeurs: &[Value]) -> Vec<&Value> {
    let mut vus: Vec<&Value> = Vec::new();
    for v in valeurs {
        if !vus.contains(&v) {
            vus.push(v);
        }
    }
    vus
}

fn est_parmi(valeur: &Value, noms: &[String]) -> bool {
    valeur.as_str().is_some_and(|v| noms.iter().any(|n| n == v))
}

/// Garde les renommages valides d'une liste de noms, et dit pourquoi chaque autre est refusé. `pris` : les noms
/// déjà utilisés, plus les nouveaux noms déjà acceptés ailleurs.
pub fn valider_renommages(
    proposes: Option<&Value>,
    noms: &[String],
    pris: &HashSet<String>,
) -> (IndexMap<String, String>, Vec<String>) {
    let Some(proposes) = proposes.and_then(Value::as_array) else {
        return (
            IndexMap::new(),
            vec!["« renommages » doit être une liste.".to_string()],
        );
    };
    let mut acceptes: IndexMap<String, String> = IndexMap::new();
    let mut refus = Vec::new();
    let mut nouveaux: HashSet<String> = HashSet::new();
    for r in proposes {
        let Some(r) = r.as_object() else {
            refus.push(format!("Renommage illisible : {}.", repr_python(r)));
            continue;
        };
        let ancien = r.get("de").unwrap_or(&Value::Null);
        let nouveau = blancs_resserres(&chaine(r, "vers"));
        let texte_ancien = texte_python(Some(ancien));
        if !est_parmi(ancien, noms) {
            refus.push(format!("« {texte_ancien} » n'existe pas dans cette liste."));
        } else if acceptes.contains_key(&texte_ancien) {
            refus.push(format!("« {texte_ancien} » est renommé deux fois."));
        } else if !(1..=NOM_OBJET_MAX).contains(&longueur(&nouveau)) {
            refus.push(format!(
                "« {texte_ancien} » : un nom de 1 à {NOM_OBJET_MAX} caractères."
            ));
        } else if nouveau == texte_ancien {
            continue; // rien ne change
        } else if pris.contains(&nouveau) || nouveaux.contains(&nouveau) {
            refus.push(format!(
                "« {texte_ancien} » → « {nouveau} » : ce nom est déjà pris."
            ));
        } else {
            nouveaux.insert(nouveau.clone());
            acceptes.insert(texte_ancien, nouveau);
        }
    }
    (acceptes, refus)
}

/// Les armes que portent les véhicules (montées) et les drones (intégrées).
fn armes_portees(donnees: &Dict) -> HashSet<String> {
    let mut portees = HashSet::new();
    for v in objets_de(donnees, "vehicules") {
        for monte in v
            .get("armes_montees")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            portees.insert(texte_python(monte.get("arme")));
        }
        if vrai(v.get("arme_integree")) {
            portees.insert(texte_python(v.get("arme_integree")));
        }
    }
    portees
}

/// Les objets qu'on peut retirer de cette catégorie : ils existent, ne sont pas portés par un véhicule gardé, et il
/// en reste au moins le minimum.
pub fn valider_retraits(
    proposes: Option<&Value>,
    categorie: &str,
    donnees: &Dict,
) -> (Vec<String>, Vec<String>) {
    let Some(proposes) = proposes.and_then(Value::as_array) else {
        return (Vec::new(), vec!["« retirer » doit être une liste.".to_string()]);
    };
    let noms = noms_de(donnees, categorie);
    let portees = if categorie == "armes" {
        armes_portees(donnees)
    } else {
        HashSet::new()
    };
    let mut acceptes = Vec::new();
    let mut refus = Vec::new();
    for nom in sans_doublon(proposes) {
        let texte = texte_python(Some(nom));
        if !est_parmi(nom, &noms) {
            refus.push(format!("« {texte} » n'existe pas dans cette catégorie."));
        } else if portees.contains(&texte) {
            refus.push(format!(
                "« {texte} » est porté par un véhicule ou un drone de l'univers : on le garde."
            ));
        } else {
            acceptes.push(texte);
        }
    }
    let minimum = MINIMUMS
        .iter()
        .find(|(c, _)| *c == categorie)
        .map_or(0, |(_, m)| *m);
    // l'époque a pu passer sous le minimum : ne rien retirer reste permis
    if !acceptes.is_empty() && noms.len().saturating_sub(acceptes.len()) < minimum {
        refus.push(format!(
            "Il faut garder au moins {minimum} objets dans {} ({} aujourd'hui) : retire-en moins.",
            libelle(categorie),
            noms.len()
        ));
        return (Vec::new(), refus);
    }
    (acceptes, refus)
}

fn noms_des_parcours(donnees: &Dict) -> Vec<String> {
    donnees
        .get("parcours")
        .and_then(Value::as_object)
        .map(|p| p.keys().cloned().collect())
        .unwrap_or_default()
}

/// Le tri des parcours : ceux qu'on retire, et ceux qu'on renomme (ancien → nouveau).
pub type Tri = (Vec<String>, IndexMap<String, String>);

/// Les parcours retirés (pas un parcours gardé, pas plus que ce que les ajouts peuvent combler) et renommés.
pub fn valider_tri(proposes: &Value, donnees: &Dict, gardes: &BTreeSet<String>) -> (Tri, Vec<String>) {
    let Some(proposes) = proposes.as_object() else {
        return (
            (Vec::new(), IndexMap::new()),
            vec!["Réponse illisible.".to_string()],
        );
    };
    let noms = noms_des_parcours(donnees);
    let mut retires = Vec::new();
    let mut refus = Vec::new();
    let a_retirer = proposes
        .get("retirer")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    for nom in sans_doublon(a_retirer) {
        let texte = texte_python(Some(nom));
        if !est_parmi(nom, &noms) {
            refus.push(format!("Parcours inconnu : « {texte} »."));
        } else if gardes.contains(&texte) {
            refus.push(format!("« {texte} » doit rester : un personnage en a besoin."));
        } else {
            retires.push(texte);
        }
    }
    let plancher = PARCOURS_MIN - PAQUET;
    if noms.len().saturating_sub(retires.len()) < plancher {
        refus.push(format!(
            "Il faut garder au moins {plancher} parcours : retire-en moins."
        ));
        retires.clear();
    }
    let restants: Vec<String> = noms.iter().filter(|n| !retires.contains(n)).cloned().collect();
    let vide = Value::Array(Vec::new());
    let tous: HashSet<String> = noms.iter().cloned().collect();
    let (renommes, erreurs) =
        valider_renommages(Some(proposes.get("renommer").unwrap_or(&vide)), &restants, &tous);
    refus.extend(erreurs);
    ((retires, renommes), refus)
}

/// Nom affiché dans l'univers → nom du socle (ou de la compétence thématique).
fn competences_affichees(univers: &Univers) -> IndexMap<String, String> {
    univers
        .competences_disponibles()
        .keys()
        .map(|nom| (univers.nom_affiche(nom).to_string(), nom.clone()))
        .collect()
}

/// Ce qu'un parcours peut proposer au départ (REGLES.md 5) : tout d'origine et générique, une protection de 3 au
/// plus, un implant standard, un véhicule léger ou moyen.
pub fn options_de_depart(univers: &Univers) -> OptionsDepart {
    let origine = |qualite: Qualite, fabricant: &Option<String>| {
        qualite == Qualite::Origine && fabricant.as_deref().is_none_or(str::is_empty)
    };
    OptionsDepart {
        armes: univers
            .armes
            .iter()
            .filter(|a| origine(a.qualite, &a.fabricant) && !a.montee)
            .map(|a| a.nom.clone())
            .collect(),
        armures: univers
            .armures
            .iter()
            .filter(|a| origine(a.qualite, &a.fabricant) && a.protection_totale() <= 3)
            .map(|a| a.nom.clone())
            .collect(),
        implants: univers
            .implants
            .iter()
            .filter(|i| matches!(i.gamme.as_deref(), None | Some("standard")))
            .map(|i| i.nom.clone())
            .collect(),
        vehicules: univers
            .vehicules
            .iter()
            .filter(|v| origine(v.qualite, &v.fabricant) && matches!(v.gabarit.as_str(), "léger" | "moyen"))
            .map(|v| v.nom.clone())
            .collect(),
    }
}

/// Un parcours ajouté : son nom, sa description, ses 8 compétences et ses listes de départ ; le moteur vérifie
/// ensuite l'univers avec lui. Rend le parcours prêt à ajouter (compétences du socle).
pub fn valider_parcours(
    propose: &Value,
    donnees: &Dict,
    pris: &HashSet<String>,
) -> (Option<Dict>, Vec<String>) {
    let Some(propose) = propose.as_object() else {
        return (
            None,
            vec![format!("Parcours illisible : {}.", repr_python(propose))],
        );
    };
    let nom = blancs_resserres(&chaine(propose, "nom"));
    if !(1..=NOM_OBJET_MAX).contains(&longueur(&nom)) {
        return (
            None,
            vec![format!(
                "Un nom de parcours de 1 à {NOM_OBJET_MAX} caractères (« {nom} »)."
            )],
        );
    }
    if pris.contains(&nom) {
        return (None, vec![format!("« {nom} » : ce parcours existe déjà.")]);
    }
    let mut erreurs = Vec::new();
    let description = blancs_resserres(&chaine(propose, "description"));
    if !(1..=DESCRIPTION_MAX).contains(&longueur(&description)) {
        erreurs.push(format!(
            "{nom} : une description de 1 à {DESCRIPTION_MAX} caractères."
        ));
    }
    let univers = match univers_de(donnees) {
        Ok(u) => u,
        Err(e) => return (None, e.erreurs),
    };
    let correspondance = competences_affichees(&univers);
    let competences: Vec<Option<String>> = propose
        .get("competences")
        .and_then(Value::as_array)
        .map(|affichees| {
            affichees
                .iter()
                .map(|c| c.as_str().and_then(|c| correspondance.get(c)).cloned())
                .collect()
        })
        .unwrap_or_default();
    let distinctes: HashSet<&Option<String>> = competences.iter().collect();
    if competences.len() != NB_COMPETENCES_PARCOURS
        || competences.contains(&None)
        || distinctes.len() != competences.len()
    {
        erreurs.push(format!(
            "{nom} : {NB_COMPETENCES_PARCOURS} compétences distinctes de l'univers."
        ));
    }
    let vide = Dict::new();
    let equipement = propose
        .get("equipement")
        .and_then(Value::as_object)
        .unwrap_or(&vide);
    let options = options_de_depart(&univers);
    let mut listes = Dict::new();
    for case in ["armes", "armures", "implants", "vehicules"] {
        let choisies = equipement
            .get(case)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        if matches!(case, "armes" | "armures") && !(1..=OPTIONS_PAR_CASE).contains(&choisies.len()) {
            erreurs.push(format!(
                "{nom} : de 1 à {OPTIONS_PAR_CASE} options pour « {case} » (« {RIEN} » compris)."
            ));
        } else if choisies.len() > OPTIONS_PAR_CASE {
            erreurs.push(format!(
                "{nom} : {OPTIONS_PAR_CASE} options au plus pour « {case} »."
            ));
        }
        for option in choisies {
            if option.as_str() != Some(RIEN) && !est_parmi(option, options.case(case)) {
                erreurs.push(format!(
                    "{nom} : « {} » n'est pas une option de départ pour « {case} ».",
                    texte_python(Some(option))
                ));
            }
        }
        if !choisies.is_empty() {
            let valeurs: Vec<Value> = sans_doublon(choisies)
                .into_iter()
                .map(|o| {
                    if o.as_str() == Some(RIEN) {
                        Value::Null
                    } else {
                        o.clone()
                    }
                })
                .collect();
            listes.insert(case.into(), Value::Array(valeurs));
        }
    }
    let objets: Vec<String> = equipement
        .get("objets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|o| texte_python(Some(o)))
        .filter(|o| !strip_python(o).is_empty())
        .map(|o| blancs_resserres(&o))
        .collect();
    let mut distincts: Vec<String> = Vec::new();
    for o in &objets {
        if !distincts.contains(o) {
            distincts.push(o.clone());
        }
    }
    if !(OBJETS_RACONTES.0..=OBJETS_RACONTES.1).contains(&distincts.len())
        || objets.iter().any(|o| longueur(o) > OBJET_MAX)
    {
        erreurs.push(format!(
            "{nom} : de {} à {} objets racontés différents, {OBJET_MAX} caractères au plus chacun.",
            OBJETS_RACONTES.0, OBJETS_RACONTES.1
        ));
    }
    if !erreurs.is_empty() {
        return (None, erreurs);
    }
    listes.insert(
        "objets".into(),
        Value::from(distincts.into_iter().map(Value::from).collect::<Vec<_>>()),
    );
    let mut parcours = Dict::new();
    parcours.insert("nom".into(), Value::from(nom.as_str()));
    parcours.insert("description".into(), Value::from(description));
    parcours.insert(
        "competences".into(),
        Value::from(
            competences
                .into_iter()
                .flatten()
                .map(Value::from)
                .collect::<Vec<_>>(),
        ),
    );
    parcours.insert("equipement".into(), Value::Object(listes));
    // le moteur vérifie l'univers avec ce parcours : rien d'autre n'a changé, ses erreurs sont les siennes
    if let Err(erreur) = univers_de(&avec_parcours(donnees, &parcours)) {
        return (
            None,
            erreur.erreurs.iter().map(|e| format!("{nom} : {e}")).collect(),
        );
    }
    (Some(parcours), Vec::new())
}

// --- Les étapes, appliquées sur une copie de l'univers ---------------------------------------------------

fn origine(d: &mut Dict, ancien: &str, nouveau: &str) {
    let origines = d.entry("origines").or_insert_with(|| Value::Object(Dict::new()));
    if let Some(origines) = origines.as_object_mut() {
        let source = origines
            .shift_remove(ancien)
            .unwrap_or_else(|| Value::from(ancien));
        origines.insert(nouveau.to_string(), source);
    }
}

fn nom_de(x: &Value) -> String {
    texte_python(x.get("nom"))
}

fn retirer_objets(d: &mut Dict, categorie: &str, noms: &[String]) {
    let retires: HashSet<&str> = noms.iter().map(String::as_str).collect();
    let gardes: Vec<Value> = objets_de(d, categorie)
        .filter(|x| !retires.contains(nom_de(x).as_str()))
        .cloned()
        .collect();
    d.insert(categorie.to_string(), Value::Array(gardes));
    if let Some(equipements) = d.get_mut("equipements").and_then(Value::as_object_mut) {
        for listes in equipements.values_mut() {
            if let Some(options) = listes.get_mut(categorie).and_then(Value::as_array_mut) {
                options.retain(|o| !o.as_str().is_some_and(|o| retires.contains(o)));
            }
        }
    }
}

fn renommer_valeur(valeur: &mut Value, tout: &IndexMap<String, String>) {
    if let Some(nouveau) = valeur.as_str().and_then(|v| tout.get(v)) {
        *valeur = Value::from(nouveau.as_str());
    }
}

fn renommer_objets(d: &mut Dict, tout: &IndexMap<String, String>) {
    if tout.is_empty() {
        return;
    }
    for categorie in ["armes", "armures", "vehicules"] {
        for x in d
            .get_mut(categorie)
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if let Some(nom) = x.get_mut("nom") {
                renommer_valeur(nom, tout);
            }
        }
    }
    for v in d
        .get_mut("vehicules")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        for monte in v
            .get_mut("armes_montees")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if let Some(arme) = monte.get_mut("arme") {
                renommer_valeur(arme, tout);
            }
        }
        if vrai(v.get("arme_integree"))
            && let Some(arme) = v.get_mut("arme_integree")
        {
            renommer_valeur(arme, tout);
        }
        if vrai(v.get("drones"))
            && let Some(modele) = v.get_mut("drones").and_then(|d| d.get_mut("modele"))
        {
            renommer_valeur(modele, tout);
        }
    }
    if let Some(implants) = d.get_mut("implants").and_then(Value::as_object_mut) {
        for i in implants
            .get_mut("implants")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if let Some(nom) = i.get_mut("nom") {
                renommer_valeur(nom, tout);
            }
        }
        for s in implants
            .get_mut("systemes")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            for cle in ["fondation", "requiert"] {
                if vrai(s.get(cle))
                    && let Some(valeur) = s.get_mut(cle)
                {
                    renommer_valeur(valeur, tout);
                }
            }
        }
    }
    if let Some(equipements) = d.get_mut("equipements").and_then(Value::as_object_mut) {
        for listes in equipements.values_mut() {
            for case in ["armes", "armures", "implants", "vehicules"] {
                for option in listes
                    .get_mut(case)
                    .and_then(Value::as_array_mut)
                    .into_iter()
                    .flatten()
                {
                    if vrai(Some(option)) {
                        renommer_valeur(option, tout);
                    }
                }
            }
        }
    }
    for (ancien, nouveau) in tout {
        origine(d, ancien, nouveau);
    }
}

const CLES_DES_PARCOURS: [&str; 4] = ["parcours", "descriptions", "equipements", "rangs"];

fn retirer_parcours(d: &mut Dict, noms: &[String]) {
    for nom in noms {
        for cle in CLES_DES_PARCOURS {
            if let Some(dict) = d.get_mut(cle).and_then(Value::as_object_mut) {
                dict.shift_remove(nom);
            }
        }
    }
}

fn renommer_parcours(d: &mut Dict, renommes: &IndexMap<String, String>) {
    for cle in CLES_DES_PARCOURS {
        if let Some(dict) = d.get_mut(cle).and_then(Value::as_object_mut) {
            let ancien = std::mem::take(dict);
            for (nom, valeur) in ancien {
                let nom = renommes.get(&nom).cloned().unwrap_or(nom);
                dict.insert(nom, valeur);
            }
        }
    }
    for (ancien, nouveau) in renommes {
        origine(d, ancien, nouveau);
    }
}

fn avec_parcours(d: &Dict, p: &Dict) -> Dict {
    let mut copie = d.clone();
    ajouter_parcours(&mut copie, p);
    copie
}

fn sous_dict<'a>(d: &'a mut Dict, cle: &str) -> Option<&'a mut Dict> {
    d.entry(cle)
        .or_insert_with(|| Value::Object(Dict::new()))
        .as_object_mut()
}

fn ajouter_parcours(d: &mut Dict, p: &Dict) {
    let nom = texte_python(p.get("nom"));
    let champ = |cle: &str| p.get(cle).cloned().unwrap_or(Value::Null);
    if let Some(parcours) = sous_dict(d, "parcours") {
        parcours.insert(nom.clone(), champ("competences"));
    }
    if let Some(descriptions) = sous_dict(d, "descriptions") {
        descriptions.insert(nom.clone(), champ("description"));
    }
    if let Some(equipements) = sous_dict(d, "equipements") {
        equipements.insert(nom, champ("equipement"));
    }
}

/// Rejoue l'adaptation sur une copie : retraits, renommages, tri et ajout des parcours. Garde la trace des noms de
/// la bibliothèque. Ne change aucune règle.
pub fn appliquer(donnees: &Dict, adaptation: &Adaptation) -> Dict {
    let mut d = donnees.clone();
    d.insert("nom".into(), Value::from(adaptation.nom.as_str()));
    d.insert("cadre".into(), Value::from(adaptation.cadre.as_str()));
    // le calibre de l'époque, avant les renommages
    for arme in d
        .get_mut("armes")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let nom = nom_de(arme);
        if let Some(arme) = arme.as_object_mut()
            && arme
                .shift_remove("calibres")
                .is_some_and(|liste| !liste.is_null())
            && let Some(calibre) = adaptation.calibres.get(&nom)
        {
            arme.insert("calibre".into(), Value::from(calibre.as_str()));
        }
    }
    for retraits in [&adaptation.retraits_epoque, &adaptation.retraits] {
        for categorie in ORDRE_RETRAIT {
            let noms = retraits.get(categorie).map(Vec::as_slice).unwrap_or_default();
            retirer_objets(&mut d, categorie, noms);
        }
    }
    renommer_objets(&mut d, &tous_les_renommages(adaptation));
    retirer_parcours(&mut d, &adaptation.parcours_retires);
    renommer_parcours(&mut d, &adaptation.parcours_renommes);
    for p in &adaptation.parcours_ajoutes {
        ajouter_parcours(&mut d, p);
    }
    d
}

fn tous_les_renommages(adaptation: &Adaptation) -> IndexMap<String, String> {
    adaptation
        .renommages
        .values()
        .flat_map(|r| r.iter().map(|(a, n)| (a.clone(), n.clone())))
        .collect()
}

fn puces(noms: &[String]) -> String {
    noms.iter()
        .map(|n| format!("- {n}"))
        .collect::<Vec<_>>()
        .join("\n")
}

// --- L'adaptation, étape par étape -----------------------------------------------------------------------

/// Le LLM complète le nom et le cadre s'ils manquent, retire les objets anachroniques, renomme ce qui jure, trie
/// les parcours puis en ajoute par paquets. `gardes` : les parcours qui doivent rester.
pub fn adapter(
    serveur: &dyn Discuter,
    donnees: &Dict,
    choix: &Choix,
    budget: Option<u32>,
    gardes: &BTreeSet<String>,
) -> Result<Adaptation, ErreurGenerateur> {
    let (mut nom, mut cadre, mut annee) = (choix.nom.clone(), choix.cadre.clone(), choix.annee);
    if nom == choix.genre || cadre.is_empty() || annee.is_none() {
        let mut demande = format!("Donne un nom à cet univers de {}", choix.genre);
        if cadre.is_empty() {
            demande += ", et un cadre original.";
        } else {
            demande += &format!(", dont le cadre est : {cadre}.");
        }
        demande += " Donne aussi l'année où se passe la campagne.";
        let messages = [consigne(choix, &nom, &cadre), message("user", &demande)];
        let (nouveau_nom, nouveau_cadre, nouvelle_annee) =
            nom_et_cadre(appel_outil(serveur, &messages, &outil_nommer(), budget)?.as_ref());
        if nom == choix.genre && !nouveau_nom.is_empty() {
            nom = nouveau_nom;
        }
        if cadre.is_empty() {
            cadre = nouveau_cadre;
        }
        annee = annee.or(nouvelle_annee);
    }
    let mut a = Adaptation {
        calibres: calibres_par_epoque(donnees, annee),
        ..Adaptation::new(&nom, &cadre, annee)
    };
    match annee {
        None => a
            .refus
            .push("pas d'année pour le cadre : aucun objet n'est retiré par époque".to_string()),
        Some(annee) => a.retraits_epoque = retraits_par_epoque(donnees, annee),
    }
    let consigne = consigne(choix, &nom, &cadre);
    let mut d = appliquer(donnees, &a);

    // 1. Ce qui n'existe pas dans le cadre ou à son époque
    for categorie in ORDRE_RETRAIT {
        let noms = noms_de(&d, categorie);
        if noms.is_empty() {
            continue;
        }
        let demande = format!(
            "Voici {} de l'univers. Appelle retirer avec ceux qui n'existent pas dans le cadre ou à son époque \
             (une liste vide si tous y ont leur place) :\n{}",
            libelle(categorie),
            puces(&noms)
        );
        let (retires, erreurs) = demander(
            serveur,
            &consigne,
            &demande,
            &outil_retirer(&noms),
            |arguments| valider_retraits(arguments.get("retirer"), categorie, &d),
            budget,
        )?;
        a.refus.extend(
            erreurs
                .iter()
                .map(|e| format!("retrait, {} : {e}", libelle(categorie))),
        );
        if let Some(retires) = retires.filter(|r| !r.is_empty()) {
            retirer_objets(&mut d, categorie, &retires);
            a.retraits.insert(categorie.to_string(), retires);
        }
    }

    // 2. Ce qui reste et jure avec le cadre ; une arme se renomme d'après son calibre
    let mut pris = tous_les_noms(&d);
    let calibres: IndexMap<String, String> = objets_de(&d, "armes")
        .filter(|arme| vrai(arme.get("calibre")))
        .map(|arme| (nom_de(arme), texte_python(arme.get("calibre"))))
        .collect();
    for (categorie, libelle) in CATEGORIES {
        let noms = noms_de(&d, categorie);
        if noms.is_empty() {
            continue;
        }
        let lignes: Vec<String> = noms
            .iter()
            .map(|n| match calibres.get(n) {
                Some(calibre) => format!("- {n} ({calibre})"),
                None => format!("- {n}"),
            })
            .collect();
        let demande = format!(
            "Voici {libelle} de l'univers. Appelle renommer avec ceux dont le nom jure avec le cadre (une liste \
             vide si aucun). Un calibre entre parenthèses est celui de l'arme : son nouveau nom doit lui \
             correspondre.\n{}",
            lignes.join("\n")
        );
        let (acceptes, erreurs) = demander(
            serveur,
            &consigne,
            &demande,
            &outil_renommer(&noms),
            |arguments| valider_renommages(arguments.get("renommages"), &noms, &pris),
            budget,
        )?;
        a.refus
            .extend(erreurs.iter().map(|e| format!("renommage, {libelle} : {e}")));
        if let Some(acceptes) = acceptes.filter(|r| !r.is_empty()) {
            pris.extend(acceptes.values().cloned());
            a.renommages.insert(categorie.to_string(), acceptes);
        }
    }
    renommer_objets(&mut d, &tous_les_renommages(&a));

    // 3. Les parcours : ceux qui n'ont pas leur place, ceux dont le nom jure
    let noms = noms_des_parcours(&d);
    let mut demande = format!(
        "Voici les parcours (les métiers) de l'univers. Appelle trier_parcours : retire ceux qui n'ont pas leur \
         place dans le cadre, renomme ceux dont le nom jure (listes vides si rien ne change) :\n{}",
        puces(&noms)
    );
    if !gardes.is_empty() {
        demande += &format!(
            "\nCeux-ci doivent rester : {}.",
            gardes.iter().cloned().collect::<Vec<_>>().join(", ")
        );
    }
    let (resultat, erreurs) = demander(
        serveur,
        &consigne,
        &demande,
        &outil_trier_parcours(&noms),
        |arguments| valider_tri(&Value::Object(arguments.clone()), &d, gardes),
        budget,
    )?;
    a.refus.extend(erreurs.iter().map(|e| format!("parcours : {e}")));
    if let Some((retires, renommes)) = resultat {
        retirer_parcours(&mut d, &retires);
        renommer_parcours(&mut d, &renommes);
        a.parcours_retires = retires;
        a.parcours_renommes = renommes;
    }

    // 4. Des parcours propres au cadre, par paquets : toujours un paquet, d'autres tant qu'il en manque
    for paquet in 0..PAQUETS_MAX {
        let nombre = noms_des_parcours(&d).len();
        let manque = PARCOURS_MIN as i64 - nombre as i64;
        let place = PAQUET.min(PARCOURS_MAX.saturating_sub(nombre));
        if place == 0 || (paquet > 0 && manque <= 0) {
            break;
        }
        let univers = univers_de(&d)?;
        let mut competences: Vec<String> = competences_affichees(&univers).into_keys().collect();
        competences.sort();
        let outil = outil_ajouter_parcours(&options_de_depart(&univers), &competences, place);
        let combien = if manque > 0 {
            format!("de {} à {place}", manque.min(place as i64))
        } else {
            format!("de 0 à {place}")
        };
        let demande = format!(
            "L'univers a déjà ces parcours : {}. Appelle ajouter_parcours avec {combien} parcours propres au \
             cadre, différents de ceux-là : des métiers que le joueur, ses compagnons ou des PNJ pourraient \
             exercer.",
            noms_des_parcours(&d).join(", ")
        );
        let (ajoutes, erreurs) = demander(
            serveur,
            &consigne,
            &demande,
            &outil,
            |arguments| valider_paquet(arguments.get("parcours"), &d, place),
            budget,
        )?;
        a.refus
            .extend(erreurs.iter().map(|e| format!("ajout de parcours : {e}")));
        let ajoutes = ajoutes.unwrap_or_default();
        for p in &ajoutes {
            ajouter_parcours(&mut d, p);
        }
        let aucun = ajoutes.is_empty();
        a.parcours_ajoutes.extend(ajoutes);
        if aucun && manque <= 0 {
            break;
        }
    }
    Ok(a)
}

/// Les parcours valides d'un paquet ; un parcours fautif est écarté sans emporter les autres.
fn valider_paquet(proposes: Option<&Value>, d: &Dict, place: usize) -> (Vec<Dict>, Vec<String>) {
    let Some(proposes) = proposes.and_then(Value::as_array) else {
        return (Vec::new(), vec!["« parcours » doit être une liste.".to_string()]);
    };
    let mut valides = Vec::new();
    let mut erreurs = Vec::new();
    let mut pris: HashSet<String> = noms_des_parcours(d).into_iter().collect();
    let mut essai = d.clone();
    for propose in proposes.iter().take(place) {
        let (parcours, refus) = valider_parcours(propose, &essai, &pris);
        if let Some(parcours) = parcours {
            pris.insert(texte_python(parcours.get("nom")));
            ajouter_parcours(&mut essai, &parcours);
            valides.push(parcours);
        }
        erreurs.extend(refus);
    }
    (valides, erreurs)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::campagne::essai::DossierTemporaire;
    use crate::llm::{Replique, ServeurScripte};
    use sha2::{Digest, Sha256};

    pub(crate) fn bibliotheque() -> &'static Bibliotheque {
        bibliotheque::charger().unwrap()
    }

    pub(crate) fn defaut(genre: &str, nom: &str, cadre: &str, annee: Option<i64>) -> Choix {
        choix_par_defaut(bibliotheque(), genre, nom, cadre, annee).unwrap()
    }

    fn cyberpunk() -> Dict {
        generer(
            bibliotheque(),
            &defaut("Cyberpunk", "Osaka 2091", "Osaka sous la pluie.", None),
        )
        .unwrap()
    }

    fn horreur() -> Dict {
        generer(
            bibliotheque(),
            &defaut("Horreur", "Arkham 1925", "Arkham, 1925.", None),
        )
        .unwrap()
    }

    pub(crate) fn univers(d: &Dict) -> Univers {
        univers_de(d).unwrap()
    }

    fn textes(liste: &[&str]) -> Vec<String> {
        liste.iter().map(|t| t.to_string()).collect()
    }

    fn ensemble(liste: &[&str]) -> HashSet<String> {
        liste.iter().map(|t| t.to_string()).collect()
    }

    fn gardes(liste: &[&str]) -> BTreeSet<String> {
        liste.iter().map(|t| t.to_string()).collect()
    }

    fn contient(erreurs: &[String], morceau: &str) -> bool {
        erreurs.iter().any(|e| e.contains(morceau))
    }

    pub(crate) fn empreinte(valeur: &impl serde::Serialize) -> String {
        let texte = serde_json::to_string(valeur).unwrap();
        Sha256::digest(texte.as_bytes())
            .iter()
            .map(|o| format!("{o:02x}"))
            .collect()
    }

    /// L'empreinte d'un fichier écrit, ses fins de ligne ramenées à « \n ».
    pub(crate) fn empreinte_fichier(chemin: &std::path::Path) -> String {
        let texte = std::fs::read_to_string(chemin).unwrap().replace("\r\n", "\n");
        Sha256::digest(texte.as_bytes())
            .iter()
            .map(|o| format!("{o:02x}"))
            .collect()
    }

    // --- Le faux LLM ---

    pub(crate) fn outil(nom: &str, arguments: Value) -> Replique {
        Replique::Appels(vec![(nom.to_string(), arguments)])
    }

    fn texte(t: &str) -> Replique {
        Replique::Texte(t.to_string())
    }

    fn nommer(nom: &str, cadre: &str, annee: Value) -> Replique {
        outil(
            "nommer_univers",
            json!({"nom": nom, "cadre": cadre, "annee": annee}),
        )
    }

    pub(crate) fn retirer(noms: &[&str]) -> Replique {
        outil("retirer", json!({"retirer": noms}))
    }

    fn paires_json(paires: &[(&str, &str)]) -> Value {
        Value::Array(paires.iter().map(|(a, b)| json!({"de": a, "vers": b})).collect())
    }

    pub(crate) fn renommer(paires: &[(&str, &str)]) -> Replique {
        outil("renommer", json!({"renommages": paires_json(paires)}))
    }

    pub(crate) fn trier(retires: &[&str], renommes: &[(&str, &str)]) -> Replique {
        outil(
            "trier_parcours",
            json!({"retirer": retires, "renommer": paires_json(renommes)}),
        )
    }

    pub(crate) fn ajouter(parcours: &[Value]) -> Replique {
        outil("ajouter_parcours", json!({"parcours": parcours}))
    }

    /// Un univers qui colle déjà au cadre : aucun retrait, aucun renommage, aucun parcours ajouté.
    pub(crate) fn rien(implants: bool) -> Vec<Replique> {
        let mut script = vec![
            retirer(&[]),
            retirer(&[]),
            retirer(&[]),
            renommer(&[]),
            renommer(&[]),
        ];
        if implants {
            script.push(renommer(&[]));
        }
        script.extend([renommer(&[]), trier(&[], &[]), ajouter(&[])]);
        script
    }

    fn avec_equipement(parcours: &Value, cases: Value) -> Value {
        let mut p = parcours.clone();
        for (cle, valeur) in cases.as_object().unwrap() {
            p["equipement"][cle] = valeur.clone();
        }
        p
    }

    fn avec(parcours: &Value, champs: Value) -> Value {
        let mut p = parcours.clone();
        for (cle, valeur) in champs.as_object().unwrap() {
            p[cle] = valeur.clone();
        }
        p
    }

    fn data_coursier() -> Value {
        json!({
            "nom": "Passeur de données", "description": "Il transporte des données trop sensibles pour le Net. Les \
            corpos le paient bien et l'oublient vite. Il est rapide et discret, mais il ne survit pas à une vraie \
            fusillade.",
            "competences": ["Conduite", "Esquive", "Vigilance", "Athlétisme", "Infiltration", "Réseau", "Arnaque",
                            "Piratage"],
            "equipement": {"armes": ["Pistolet léger", "rien"], "armures": ["Veste renforcée"],
                           "implants": ["Neuroport"],
                           "objets": ["une puce chiffrée", "un téléphone jetable", "un contact chez un fixer"]},
        })
    }

    fn derniere_demande(serveur: &ServeurScripte, i: usize) -> String {
        let recus = serveur.recus.borrow();
        recus[i].0.last().unwrap()["content"]
            .as_str()
            .unwrap()
            .to_string()
    }

    fn noms_d(d: &Dict, cle: &str) -> Vec<String> {
        noms_de(d, cle)
    }

    // --- test_generateur.py ---

    #[test]
    fn les_reglages_sont_preremplis_par_genre() {
        for (genre, magie, curseur, impitoyable) in [
            ("Fantasy", true, "héroïque", false),
            ("Horreur", true, "réaliste", false),
            ("Contemporain", false, "standard", false),
            ("Cyberpunk", false, "standard", true),
            ("Post-apo", false, "réaliste", true),
        ] {
            let choix = defaut(genre, "", "", None);
            assert_eq!(
                (
                    choix.magie,
                    choix.curseur.as_str(),
                    choix.monde_impitoyable,
                    choix.nom.as_str()
                ),
                (magie, curseur, impitoyable, genre)
            );
        }
    }

    #[test]
    fn chaque_genre_donne_un_univers_valide() {
        for genre in GENRES {
            let choix = defaut(genre, "Test", "Un cadre.", None);
            let u = univers(&generer(bibliotheque(), &choix).unwrap());
            assert!(
                u.genre == genre && (15..=30).contains(&u.parcours.len()),
                "{genre}"
            );
            assert_eq!(u.magie_active, choix.magie);
            if matches!(genre, "Fantasy" | "Dark fantasy") {
                // les seuls domaines de la bibliothèque, pour l'instant
                assert!(!u.domaines.is_empty());
            }
        }
    }

    #[test]
    fn le_joueur_change_les_reglages() {
        let choix = Choix {
            curseur: "réaliste".into(),
            monde_impitoyable: false,
            chocs_banals: Vec::new(),
            ..defaut("Cyberpunk", "Osaka 2091", "", None)
        };
        let u = univers(&generer(bibliotheque(), &choix).unwrap());
        assert_eq!(
            (
                u.nom.as_str(),
                u.curseur.valeur(),
                u.monde_impitoyable,
                u.chocs_banals.len()
            ),
            ("Osaka 2091", "réaliste", false, 0)
        );
    }

    #[test]
    fn la_magie_option_du_post_apo() {
        let sans = univers(&generer(bibliotheque(), &defaut("Post-apo", "", "", None)).unwrap());
        let choix = Choix {
            magie: true,
            ..defaut("Post-apo", "", "", None)
        };
        let avec_psi = univers(&generer(bibliotheque(), &choix).unwrap());
        assert!(sans.domaines.is_empty() && avec_psi.parcours.len() >= sans.parcours.len());
    }

    /// Un réglage que le joueur change.
    type Changement = fn(&mut Choix);

    #[test]
    fn les_choix_impossibles_sont_refuses() {
        let cas: [(&str, Changement, &str); 5] = [
            ("Cyberpunk", |c| c.magie = true, "Pas de magie en Cyberpunk"),
            ("Fantasy", |c| c.magie = false, "reste activée"),
            ("Contemporain", |c| c.curseur = "épique".into(), "Curseur inconnu"),
            ("Contemporain", |c| c.nom = " ".into(), "nom de l'univers"),
            (
                "Contemporain",
                |c| c.chocs_banals = textes(&["PANIQUE"]),
                "Choc inconnu",
            ),
        ];
        for (genre, changer, erreur) in cas {
            let mut choix = defaut(genre, "", "", None);
            changer(&mut choix);
            match generer(bibliotheque(), &choix) {
                Err(ErreurGenerateur::Choix(e)) => assert!(contient(&e.erreurs, erreur), "{:?}", e.erreurs),
                autre => panic!("{erreur} : {autre:?}"),
            }
        }
    }

    #[test]
    fn genre_inconnu() {
        let erreur = choix_par_defaut(bibliotheque(), "Space opera", "", "", None).unwrap_err();
        assert!(erreur.to_string().contains("Genre inconnu"));
    }

    #[test]
    fn l_univers_de_la_campagne_est_une_copie_figee() {
        let dossier = DossierTemporaire::new();
        let campagne = Campagne::new(dossier.chemin().join("osaka"));
        let choix = defaut("Cyberpunk", "Osaka 2091", "Osaka sous la pluie acide.", None);
        let (u, adaptation) = creer_campagne(
            &campagne,
            &choix,
            Some(bibliotheque()),
            None,
            None,
            &BTreeSet::new(),
        )
        .unwrap();
        assert!(adaptation.is_none()); // sans serveur, pas de LLM
        assert!(u.nom == "Osaka 2091" && u.cadre == "Osaka sous la pluie acide.");
        let ecrit: Value =
            serde_json::from_str(&std::fs::read_to_string(campagne.univers()).unwrap()).unwrap();
        assert_eq!(ecrit["nom"], "Osaka 2091");
        assert!(!campagne.dossier.join("univers.json.tmp").exists());
        let deuxieme = creer_campagne(
            &campagne,
            &choix,
            Some(bibliotheque()),
            None,
            None,
            &BTreeSet::new(),
        );
        assert!(matches!(deuxieme, Err(ErreurGenerateur::DejaCree(_))));
        assert_eq!(ACTIVEE, "activée");
    }

    // --- test_adaptation.py : appliquer, tout se rejoue et rien ne change dans les règles ---

    #[test]
    fn appliquer_rejoue_toute_l_adaptation() {
        let cyberpunk = cyberpunk();
        let mut a = Adaptation {
            retraits: [
                ("vehicules".to_string(), textes(&["Drone de combat"])),
                ("armes".to_string(), textes(&["Pistolet-mitrailleur"])),
            ]
            .into_iter()
            .collect(),
            renommages: [
                ("armes", ("Pistolet silencieux", "Pistolet à silencieux")),
                ("armures", ("Veste renforcée", "Veston doublé")),
                ("implants", ("Neuroport", "Port neural")),
            ]
            .into_iter()
            .map(|(c, (a, n))| {
                (
                    c.to_string(),
                    [(a.to_string(), n.to_string())].into_iter().collect(),
                )
            })
            .collect(),
            parcours_retires: textes(&["Idol"]),
            parcours_renommes: [("Netrunner".to_string(), "Coureur de réseau".to_string())]
                .into_iter()
                .collect(),
            ..Adaptation::new("Osaka 2091", "Osaka sous la pluie.", None)
        };
        // Un parcours ajouté se valide sur l'univers déjà renommé, comme dans le vrai déroulé
        let avant = appliquer(&cyberpunk, &a);
        let ajoute = avec_equipement(
            &data_coursier(),
            json!({"armures": ["Veston doublé"], "implants": ["Port neural"]}),
        );
        let pris: HashSet<String> = noms_des_parcours(&avant).into_iter().collect();
        a.parcours_ajoutes = vec![valider_parcours(&ajoute, &avant, &pris).0.unwrap()];
        let u = univers(&appliquer(&cyberpunk, &a)); // toujours valide pour le moteur
        assert!(u.armes.iter().all(|x| x.nom != "Pistolet-mitrailleur"));
        assert!(u.vehicules.iter().all(|v| v.nom != "Drone de combat"));
        let coureur = &u.equipements["Coureur de réseau"];
        assert!(
            coureur["implants"]
                .as_array()
                .unwrap()
                .contains(&json!("Port neural"))
        );
        assert!(
            coureur["armes"]
                .as_array()
                .unwrap()
                .contains(&json!("Pistolet à silencieux"))
        );
        assert!(!u.parcours.contains_key("Idol") && !u.parcours.contains_key("Netrunner"));
        assert_eq!(u.nom_local("Netrunner"), "Coureur de réseau");
        assert_eq!(u.nom_local("Neuroport"), "Port neural");
        assert_eq!(u.parcours["Passeur de données"][0], "Pilotage"); // « Conduite » ramenée au socle
        assert_eq!(
            u.equipements["Passeur de données"]["armes"],
            json!(["Pistolet léger", null])
        );
        let cortex = u.systemes.iter().find(|s| s.nom == "Cortex frontal").unwrap();
        assert_eq!(cortex.requiert.as_deref(), Some("Port neural"));
        assert!(noms_d(&cyberpunk, "armes").contains(&"Pistolet-mitrailleur".to_string())); // l'original n'a pas bougé
    }

    #[test]
    fn les_retraits_purgent_les_listes_de_depart() {
        let cyberpunk = cyberpunk();
        assert!(
            cyberpunk["equipements"]["Netrunner"]["armes"]
                .as_array()
                .unwrap()
                .contains(&json!("Pistolet silencieux"))
        );
        let a = Adaptation {
            retraits: [("armes".to_string(), textes(&["Pistolet silencieux"]))]
                .into_iter()
                .collect(),
            ..Adaptation::new("A", "B", None)
        };
        let d = appliquer(&cyberpunk, &a);
        for listes in d["equipements"].as_object().unwrap().values() {
            let armes = listes.get("armes").and_then(Value::as_array);
            assert!(!armes.is_some_and(|a| a.contains(&json!("Pistolet silencieux"))));
        }
        univers(&d);
    }

    #[test]
    fn un_renommage_ne_change_pas_les_regles() {
        let horreur = horreur();
        let trouver = |d: &Dict, nom: &str| -> Dict {
            objets_de(d, "armes")
                .find(|a| a["nom"] == nom)
                .unwrap()
                .as_object()
                .unwrap()
                .clone()
        };
        let pistolet = trouver(&horreur, "Pistolet lourd");
        let a = Adaptation {
            renommages: [(
                "armes".to_string(),
                [("Pistolet lourd".to_string(), "Colt .45".to_string())]
                    .into_iter()
                    .collect(),
            )]
            .into_iter()
            .collect(),
            ..Adaptation::new("Arkham", "1925", None)
        };
        let colt = trouver(&appliquer(&horreur, &a), "Colt .45");
        // le nom et le calibre sont des étiquettes : ils peuvent changer
        let regles = |d: &Dict| -> Dict {
            d.iter()
                .filter(|(k, _)| !["nom", "calibre", "calibres"].contains(&k.as_str()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        };
        assert_eq!(regles(&colt), regles(&pistolet));
    }

    // --- test_adaptation.py : les validations ---

    /// Ce que le LLM propose, ce que le code accepte, et l'erreur attendue.
    type CasDeRenommage = (Value, Vec<(&'static str, &'static str)>, Option<&'static str>);

    #[test]
    fn valider_les_renommages() {
        let couteau = |vers: &str| json!([{"de": "Couteau", "vers": vers}]);
        let cas: Vec<CasDeRenommage> = vec![
            (couteau("Tantō"), vec![("Couteau", "Tantō")], None),
            (couteau("Couteau"), vec![], None),
            (
                json!([{"de": "Sabre laser", "vers": "X"}]),
                vec![],
                Some("n'existe pas"),
            ),
            (
                json!([{"de": "Couteau", "vers": "A"}, {"de": "Couteau", "vers": "B"}]),
                vec![("Couteau", "A")],
                Some("deux fois"),
            ),
            (couteau(&"x".repeat(41)), vec![], Some("de 1 à 40")),
            (couteau("Katana"), vec![], Some("déjà pris")),
            (json!("pas une liste"), vec![], Some("doit être une liste")),
        ];
        for (proposes, accepte, erreur) in cas {
            let noms = textes(&["Couteau", "Katana"]);
            let (acceptes, refus) =
                valider_renommages(Some(&proposes), &noms, &ensemble(&["Couteau", "Katana"]));
            let attendu: IndexMap<String, String> = accepte
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect();
            assert_eq!(acceptes, attendu);
            match erreur {
                None => assert!(refus.is_empty(), "{refus:?}"),
                Some(e) => assert!(contient(&refus, e), "{refus:?}"),
            }
        }
    }

    #[test]
    fn valider_les_retraits() {
        let cyberpunk = cyberpunk();
        let (acceptes, refus) = valider_retraits(
            Some(&json!(["Minigun", "Lance-flammes", "Sabre laser"])),
            "armes",
            &cyberpunk,
        );
        assert_eq!(acceptes, textes(&["Lance-flammes"])); // le minigun est monté sur un AV de l'univers
        assert!(
            refus
                .iter()
                .any(|r| r.contains("Minigun") && r.contains("véhicule"))
        );
        assert!(contient(&refus, "Sabre laser"));
        let toutes = Value::from(noms_d(&cyberpunk, "armures"));
        let (acceptes, refus) = valider_retraits(Some(&toutes), "armures", &cyberpunk);
        assert!(acceptes.is_empty() && contient(&refus, "au moins 2"));
        assert_eq!(
            valider_retraits(Some(&json!("non")), "armes", &cyberpunk),
            (Vec::new(), textes(&["« retirer » doit être une liste."]))
        );
        // l'époque n'a laissé qu'une armure
        let mut peu = cyberpunk.clone();
        let premiere = peu["armures"].as_array().unwrap()[..1].to_vec();
        peu.insert("armures".into(), Value::Array(premiere));
        assert_eq!(
            valider_retraits(Some(&json!([])), "armures", &peu),
            (Vec::new(), Vec::new())
        );
    }

    #[test]
    fn valider_le_tri_des_parcours() {
        let cyberpunk = cyberpunk();
        let proposes = json!({"retirer": ["Netrunner", "Idol", "Pirate"], "renommer": [{"de": "Solo", "vers": "Ronin"}]});
        let ((retires, renommes), refus) = valider_tri(&proposes, &cyberpunk, &gardes(&["Netrunner"]));
        assert_eq!(retires, textes(&["Idol"]));
        assert_eq!(renommes.get("Solo").map(String::as_str), Some("Ronin"));
        assert!(contient(&refus, "doit rester") && contient(&refus, "Pirate"));
        let douze: Vec<String> = noms_des_parcours(&cyberpunk).into_iter().take(12).collect();
        let ((retires, _), refus) = valider_tri(
            &json!({"retirer": douze, "renommer": []}),
            &cyberpunk,
            &BTreeSet::new(),
        );
        assert!(retires.is_empty() && contient(&refus, "au moins 10"));
    }

    #[test]
    fn valider_un_parcours_ajoute() {
        let cyberpunk = cyberpunk();
        let coursier = data_coursier();
        let equipement = |cases: Value| {
            let mut e = coursier["equipement"].clone();
            for (cle, valeur) in cases.as_object().unwrap() {
                e[cle] = valeur.clone();
            }
            json!({"equipement": e})
        };
        let cas: Vec<(Value, Option<&str>)> = vec![
            (json!({}), None),
            (json!({"nom": "Netrunner"}), Some("existe déjà")),
            (json!({"description": "x".repeat(601)}), Some("description")),
            (
                json!({"competences": vec!["Conduite"; 8]}),
                Some("compétences distinctes"),
            ),
            // pas de Magie en Cyberpunk
            (
                json!({"competences": ["Conduite", "Esquive", "Vigilance", "Athlétisme", "Infiltration", "Réseau",
                                       "Arnaque", "Magie"]}),
                Some("compétences distinctes"),
            ),
            (
                equipement(json!({"armures": ["Armure tactique"]})),
                Some("option de départ"),
            ),
            (
                equipement(json!({"armes": ["Pistolet lourd Arasaka"]})),
                Some("option de départ"),
            ),
            (equipement(json!({"armes": []})), Some("de 1 à 3 options")),
            (
                equipement(json!({"objets": ["un seul"]})),
                Some("objets racontés"),
            ),
        ];
        let pris: HashSet<String> = noms_des_parcours(&cyberpunk).into_iter().collect();
        for (changements, erreur) in cas {
            let (parcours, refus) = valider_parcours(&avec(&coursier, changements), &cyberpunk, &pris);
            match erreur {
                None => {
                    assert!(refus.is_empty(), "{refus:?}");
                    assert_eq!(parcours.unwrap()["nom"], "Passeur de données");
                }
                Some(e) => assert!(parcours.is_none() && contient(&refus, e), "{e} : {refus:?}"),
            }
        }
    }

    // --- test_adaptation.py : l'adaptation complète, avec un faux LLM ---

    #[test]
    fn adapter_avec_relances() {
        let cyberpunk = cyberpunk();
        let choix = defaut("Cyberpunk", "Osaka 2091", "Osaka sous la pluie.", Some(2091));
        let passeur = avec_equipement(&data_coursier(), json!({"implants": []})); // le neuroport est renommé ici
        let faux = avec(&passeur, json!({"nom": "Netrunner"}));
        let serveur = ServeurScripte::new(vec![
            retirer(&[]), // véhicules
            retirer(&["Minigun"]),
            retirer(&["Lance-flammes"]), // armes : le minigun est monté, relance
            retirer(&[]),                // armures
            renommer(&[("Pistolet lourd", "Nambu lourd"), ("Sabre laser", "X")]),
            renommer(&[("Pistolet lourd", "Nambu lourd")]),
            renommer(&[]),
            renommer(&[("Neuroport", "Port neural")]),
            texte("Je ne vois rien à changer."),
            texte("Toujours rien."), // véhicules : pas d'outil, deux fois
            trier(&["Netrunner"], &[]),
            trier(&["Idol"], &[]), // le Netrunner est gardé : relance
            ajouter(&[passeur.clone(), faux]),
            ajouter(&[passeur]), // un parcours fautif : relance
        ]);
        let a = adapter(&serveur, &cyberpunk, &choix, Some(128), &gardes(&["Netrunner"])).unwrap();
        assert_eq!(a.retraits.len(), 1);
        assert_eq!(a.retraits["armes"], textes(&["Lance-flammes"]));
        assert_eq!(a.renommages.keys().collect::<Vec<_>>(), ["armes", "implants"]);
        assert_eq!(a.renommages["armes"]["Pistolet lourd"], "Nambu lourd");
        assert_eq!(a.renommages["armes"].len(), 1);
        assert_eq!(a.renommages["implants"]["Neuroport"], "Port neural");
        assert_eq!(a.parcours_retires, textes(&["Idol"]));
        let ajoutes: Vec<&Value> = a.parcours_ajoutes.iter().map(|p| &p["nom"]).collect();
        assert_eq!(ajoutes, [&json!("Passeur de données")]);
        assert!(
            a.refus
                .iter()
                .any(|r| r.contains("véhicules") && r.contains("renommer"))
        );
        assert!(derniere_demande(&serveur, 2).contains("Minigun")); // la relance cite l'erreur
        assert_eq!(serveur.recus.borrow().len(), 14); // tout le scénario a été joué
        univers(&appliquer(&cyberpunk, &a));
    }

    fn medium() -> Value {
        json!({"nom": "Spirite", "description": "Elle fait tourner les tables dans les salons. La bonne société \
               s'en amuse et s'en méfie. Elle entend parfois de vraies voix, et ne s'en remet jamais tout à fait.",
               "competences": ["Occultisme", "Psychologie", "Persuasion", "Mensonge", "Perception", "Arts", "Mythe",
                               "Culture générale"],
               "equipement": {"armes": ["rien"], "armures": ["rien"],
                              "objets": ["un guéridon", "un jeu de tarot", "une clientèle fortunée"]}})
    }

    #[test]
    fn arkham_retire_puis_comble_les_parcours() {
        let horreur = horreur();
        let choix = defaut("Horreur", "Arkham 1925", "Arkham, 1925.", Some(1925));
        let retires: Vec<String> = noms_des_parcours(&horreur).into_iter().take(8).collect(); // 20 - 8 = 12
        let retires: Vec<&str> = retires.iter().map(String::as_str).collect();
        let bootlegger = avec(
            &medium(),
            json!({"nom": "Bootlegger", "competences": ["Conduite", "Armes à distance", "Intimidation",
                   "Persuasion", "Perception", "Esquive", "Mécanique", "Survie"]}),
        );
        let garde = avec(
            &medium(),
            json!({"nom": "Garde du campus", "competences": ["Combat rapproché", "Perception", "Intimidation",
                   "Athlétisme", "Esquive", "Investigation", "Survie", "Meneur"]}),
        );
        let serveur = ServeurScripte::new(vec![
            retirer(&[]),
            retirer(&["Shuriken"]),
            retirer(&[]), // l'époque a déjà fait le gros du travail
            renommer(&[("Pistolet lourd", "Colt .45")]),
            renommer(&[]),
            renommer(&[]),
            trier(&retires, &[]),
            ajouter(&[medium(), bootlegger]), // 14 : il en manque encore un
            ajouter(&[garde]),                // 15 : c'est assez
        ]);
        let a = adapter(&serveur, &horreur, &choix, None, &BTreeSet::new()).unwrap();
        assert_eq!(a.annee, Some(1925));
        assert!(a.retraits.len() == 1 && a.retraits["armes"] == textes(&["Shuriken"]));
        assert!(a.refus.is_empty(), "{:?}", a.refus);
        let epoque = &a.retraits_epoque;
        for arme in ["Lance-roquettes", "Minigun", "Fusil d'assaut", "Grenade flash"] {
            assert!(epoque["armes"].contains(&arme.to_string()));
        }
        assert!(epoque["vehicules"].contains(&"Jet-ski".to_string()));
        assert!(!epoque["vehicules"].contains(&"Blindé de reconnaissance".to_string()));
        let d = appliquer(&horreur, &a);
        assert!(noms_des_parcours(&d).len() == 15 && noms_des_parcours(&d).contains(&"Spirite".to_string()));
        assert!(noms_d(&d, "armes").contains(&"Colt .45".to_string()));
        assert_eq!(serveur.recus.borrow().len(), 9);
        assert!(derniere_demande(&serveur, 7).contains("de 3 à 5"));
        assert!(derniere_demande(&serveur, 8).contains("de 1 à 5"));
        // le même univers que la 0.3
        assert_eq!(
            empreinte(&d),
            "ff64f7907499ff74edd80eb0be7c86a3f7489ae957bdfe0120f885cd7c0ec601"
        );
    }

    #[test]
    fn le_llm_nomme_un_univers_sans_nom() {
        let choix = defaut("Cyberpunk", "", "", None); // nom = le genre, pas de cadre
        let mut script = vec![nommer(
            "Neo-Kobe",
            "Kobe en 2088, sous la coupe des zaibatsus.",
            json!(2088),
        )];
        script.extend(rien(true));
        let a = adapter(
            &ServeurScripte::new(script),
            &cyberpunk(),
            &choix,
            None,
            &BTreeSet::new(),
        )
        .unwrap();
        assert_eq!(
            (a.nom.as_str(), a.cadre.as_str(), a.annee),
            (
                "Neo-Kobe",
                "Kobe en 2088, sous la coupe des zaibatsus.",
                Some(2088)
            )
        );
        assert!(a.refus.is_empty() && a.retraits_epoque.is_empty()); // en 2088, tout existe déjà
    }

    #[test]
    fn surprends_moi_garder_ou_relancer() {
        // La boucle « garder ou relancer » est celle du jeu (pas encore porté) : ici, ce qu'elle demande au LLM.
        let choix = defaut("Horreur", "", "", None);
        let serveur = ServeurScripte::new(vec![
            nommer(
                "Arkham",
                "Arkham, 1925. Le brouillard ne se lève plus.",
                json!(1925),
            ),
            nommer("Salem", "Salem, 1692. Les procès commencent.", json!(1692)),
        ]);
        let premier = proposer_cadre(&serveur, &choix, Some(128), &[]).unwrap();
        assert_eq!(premier.nom, "Arkham");
        let garde = proposer_cadre(&serveur, &choix, Some(128), &[premier.cadre]).unwrap();
        assert_eq!(
            (garde.nom.as_str(), garde.cadre.as_str(), garde.annee),
            ("Salem", "Salem, 1692. Les procès commencent.", Some(1692))
        );
        assert!(derniere_demande(&serveur, 1).contains("Arkham, 1925"));
        let muet = ServeurScripte::new(vec![texte("Hmm."), texte("Hmm.")]);
        let erreur = proposer_cadre(&muet, &choix, None, &[]).unwrap_err();
        assert!(erreur.to_string().contains("écris-en un"));
    }

    #[test]
    fn une_campagne_generee_et_adaptee() {
        // La partie qui ne passe pas par le jeu : l'univers adapté, écrit dans la campagne.
        let dossier = DossierTemporaire::new();
        let campagne = Campagne::new(dossier.chemin());
        let choix = defaut(
            "Cyberpunk",
            "Osaka 2091",
            "Osaka sous la pluie acide.",
            Some(2091),
        );
        let serveur = ServeurScripte::new(vec![
            retirer(&[]),
            retirer(&[]),
            retirer(&[]),
            renommer(&[("Pistolet silencieux", "Pistolet à silencieux")]),
            renommer(&[("Veste renforcée", "Veston doublé")]),
            renommer(&[("Neuroport", "Port neural")]),
            renommer(&[]),
            trier(&[], &[("Netrunner", "Coureur de réseau")]),
            ajouter(&[avec_equipement(
                &data_coursier(),
                json!({"armures": ["Veston doublé"], "implants": ["Port neural"]}),
            )]),
        ]);
        let (u, a) = creer_campagne(
            &campagne,
            &choix,
            Some(bibliotheque()),
            Some(&serveur),
            Some(128),
            &gardes(&["Netrunner"]),
        )
        .unwrap();
        let a = a.unwrap();
        assert!(a.refus.is_empty(), "{:?}", a.refus);
        assert_eq!(a.renommages["armures"]["Veste renforcée"], "Veston doublé");
        assert!(
            a.parcours_ajoutes
                .iter()
                .any(|p| p["nom"] == "Passeur de données")
        );
        assert!(u.parcours.contains_key("Coureur de réseau"));
        let ecrit: Value =
            serde_json::from_str(&std::fs::read_to_string(campagne.univers()).unwrap()).unwrap();
        assert_eq!(ecrit["origines"]["Coureur de réseau"], "Netrunner");
        let relu = charger_univers(&campagne.univers(), false).unwrap();
        assert_eq!(relu.nom_local("Neuroport"), "Port neural");
        // le même fichier que la 0.3, et les mêmes demandes au LLM
        assert_eq!(
            empreinte_fichier(&campagne.univers()),
            "77db36a180d1d13915b0c480ffacbbf51febcd407edad59bb6fd2ad45e1c36c2"
        );
        let recus = serveur.recus.borrow();
        assert_eq!(
            empreinte(&recus[0].0[0]),
            "0cd0b06db5fd6c57f6f435154eca060ba55a76d5defdfde97d877dc347862981"
        );
        assert_eq!(
            empreinte(&recus.last().unwrap().1.as_ref().unwrap()[0]),
            "ff030acf1bd19c03c05e373e094877c31f9d6f8a863507ff1ba0314503421778"
        );
    }

    #[test]
    fn l_epoque_retire_avant_le_llm() {
        let horreur = horreur();
        let r = retraits_par_epoque(&horreur, 1925);
        assert!(r["armes"].contains(&"Grenade flash".to_string()));
        assert!(!r["armes"].contains(&"Pistolet lourd".to_string()));
        assert!(r["vehicules"].contains(&"Blindé de transport".to_string()));
        assert!(!r["vehicules"].contains(&"Char".to_string()));
        assert!(retraits_par_epoque(&horreur, 2100).is_empty());
        let a = Adaptation {
            retraits_epoque: r,
            ..Adaptation::new("Arkham", "1925", Some(1925))
        };
        univers(&appliquer(&horreur, &a)); // rien d'orphelin : les armes montées partent avec leur véhicule
    }

    #[test]
    fn sans_annee_le_llm_la_donne() {
        let horreur = horreur();
        let choix = defaut("Horreur", "Arkham", "Arkham, au temps de la Prohibition.", None);
        let mut script = vec![nommer(
            "Arkham",
            "Arkham, au temps de la Prohibition.",
            json!(1926),
        )];
        script.extend(rien(false));
        let a = adapter(
            &ServeurScripte::new(script),
            &horreur,
            &choix,
            None,
            &BTreeSet::new(),
        )
        .unwrap();
        assert!(a.annee == Some(1926) && a.retraits_epoque["armes"].contains(&"Minigun".to_string()));
        let mut script = vec![nommer("Arkham", "Arkham.", json!("vers 1920"))];
        script.extend(rien(false));
        let sans = adapter(
            &ServeurScripte::new(script),
            &horreur,
            &choix,
            None,
            &BTreeSet::new(),
        )
        .unwrap();
        assert!(sans.annee.is_none() && sans.retraits_epoque.is_empty());
        assert!(contient(&sans.refus, "pas d'année"));
    }

    // --- test_calibres.py (ce qui passe par l'univers et par le LLM) ---

    #[test]
    fn appliquer_pose_le_calibre_et_suit_le_renommage() {
        let horreur = generer(bibliotheque(), &defaut("Horreur", "Arkham", "Arkham.", None)).unwrap();
        let a = Adaptation {
            calibres: calibres_par_epoque(&horreur, Some(1925)),
            renommages: [(
                "armes".to_string(),
                [("Pistolet lourd".to_string(), "Colt .45".to_string())]
                    .into_iter()
                    .collect(),
            )]
            .into_iter()
            .collect(),
            ..Adaptation::new("Arkham", "1925", Some(1925))
        };
        let d = appliquer(&horreur, &a);
        let colt = objets_de(&d, "armes").find(|x| x["nom"] == "Colt .45").unwrap();
        assert!(colt["calibre"] == ".45 ACP" && colt.get("calibres").is_none());
        let u = univers(&d);
        assert_eq!(u.arme("Colt .45").unwrap().calibre.as_deref(), Some(".45 ACP"));
        assert_eq!(u.arme("Couteau").unwrap().calibre, None);
        let indice = u.armes.iter().position(|x| x.nom == "Colt .45").unwrap();
        assert_eq!(u.vers_json()["armes"][indice]["calibre"], ".45 ACP");
    }

    #[test]
    fn une_campagne_sans_llm_prend_les_calibres_de_son_annee() {
        let dossier = DossierTemporaire::new();
        let choix = defaut("Horreur", "Arkham 1925", "Arkham, 1925.", Some(1925));
        let (u, adaptation) = creer_campagne(
            &Campagne::new(dossier.chemin()),
            &choix,
            Some(bibliotheque()),
            None,
            None,
            &BTreeSet::new(),
        )
        .unwrap();
        assert!(adaptation.is_none());
        assert_eq!(
            u.arme("Pistolet lourd").unwrap().calibre.as_deref(),
            Some(".45 ACP")
        );
    }

    #[test]
    fn le_llm_voit_le_calibre_quand_il_renomme() {
        let horreur = generer(bibliotheque(), &defaut("Horreur", "Arkham", "Arkham.", None)).unwrap();
        let choix = defaut("Horreur", "Arkham 1925", "Arkham, 1925.", Some(1925));
        let serveur = ServeurScripte::new(Vec::new()); // muet : on ne regarde que ce qu'on lui demande
        adapter(&serveur, &horreur, &choix, None, &BTreeSet::new()).unwrap();
        let demandes: Vec<String> = serveur
            .recus
            .borrow()
            .iter()
            .map(|(messages, _)| messages.last().unwrap()["content"].as_str().unwrap().to_string())
            .collect();
        let armes = demandes
            .iter()
            .find(|t| t.starts_with("Voici les armes de l'univers. Appelle renommer"))
            .unwrap();
        assert!(armes.contains("- Pistolet lourd (.45 ACP)") && armes.contains("- Couteau\n"));
    }

    // --- Fidélité à la 0.3 : empreintes relevées avec le moteur Python ---

    #[test]
    fn les_outils_ont_le_schema_de_la_0_3() {
        let deux = textes(&["Couteau", "Katana"]);
        assert_eq!(
            empreinte(&outil_nommer()),
            "ac1b4d0abaf21e553e313866b33af28217973651bf80ad5f14567ed3eb586cd8"
        );
        assert_eq!(
            empreinte(&outil_retirer(&deux)),
            "9912bbf7f5886c2cb6cbdaf1272c074946909aa0665ace3d8c7ef9211ee671bf"
        );
        assert_eq!(
            empreinte(&outil_renommer(&deux)),
            "d78f10fc9845d49867e4790ede5637b69c5d8d2c182ce2118da897a5388a29f1"
        );
        assert_eq!(
            empreinte(&outil_trier_parcours(&textes(&["Solo", "Netrunner"]))),
            "9eccd9436ce870d2898fcf6485c889b7bf7a6dce07b66b76279b37a720360dc3"
        );
        let cyberpunk = cyberpunk();
        assert_eq!(
            empreinte(&cyberpunk),
            "c5e703ff642a9e9aca934b0d3bdba39f7fd25edabcd2ad7fb6567b27ead5c557"
        );
        let u = univers(&cyberpunk);
        let mut competences: Vec<String> = competences_affichees(&u).into_keys().collect();
        competences.sort();
        assert_eq!(
            empreinte(&outil_ajouter_parcours(&options_de_depart(&u), &competences, 5)),
            "7a9943ea1fcdf20d8a49cd4072f10f86b6bd87b10385c8cb4ec16e963ff6e376"
        );
    }

    #[test]
    fn les_univers_ecrits_sont_ceux_de_la_0_3() {
        let dossier = DossierTemporaire::new();
        for (nom, choix, attendu) in [
            (
                "osaka",
                defaut("Cyberpunk", "Osaka 2091", "Osaka sous la pluie acide.", None),
                "1ffe53ecd30c62f96e55d4039215fe5983af7cd76bc7d1275836d99405417f20",
            ),
            (
                "arkham",
                defaut("Horreur", "Arkham 1925", "Arkham, 1925.", Some(1925)),
                "ec8a1642590dba59ad6c8b8af040ca0a45c5e53088a3cfaa9518e89f3f401f98",
            ),
        ] {
            let campagne = Campagne::new(dossier.chemin().join(nom));
            creer_campagne(&campagne, &choix, None, None, None, &BTreeSet::new()).unwrap();
            assert_eq!(empreinte_fichier(&campagne.univers()), attendu, "{nom}");
        }
    }

    #[test]
    fn les_champs_du_prompt_se_remplacent_en_une_passe() {
        assert_eq!(
            formater(
                "{genre} / {nom} / {cadre} {x}",
                &[("genre", "{nom}"), ("nom", "N"), ("cadre", "C")]
            ),
            "{nom} / N / C {x}"
        );
    }
}
