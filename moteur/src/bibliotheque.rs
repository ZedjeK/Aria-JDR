//! La bibliothèque : tout ce qui peut exister dans une partie, rangé une seule fois (REGLES.md 1.3).
//!
//! Chaque entrée porte ses étiquettes : ses genres (un par un ou par raccourci), sa condition de magie, et si elle est
//! électronique. Une campagne ne crée rien de zéro : le filtre ne garde que ce qui a droit au genre et à la magie
//! choisis, et le générateur pioche dedans.
//!
//! Les données vivent dans le dossier `bibliotheque\` (un fichier JSON par catégorie), embarqué dans l'exe
//! ([`crate::ressources`]). Ce module les charge et les vérifie avec les règles du moteur : une entrée fausse est
//! refusée au chargement. La bibliothèque chargée est gardée en mémoire ([`charger`]).
//!
//! Les entrées restent sous leur forme JSON (`Dict`), comme les `dict` de Python : la composition d'un univers les
//! recopie telles quelles, dans l'ordre de leurs clés. Le module `univers` n'est pas encore porté :
//! [`Bibliotheque::composer`] rend le JSON de l'univers (exactement celui de la 0.3), que l'univers relira.
//!
//! Le tri par époque ([`calibres_par_epoque`], [`retraits_par_epoque`]) vient du générateur de la 0.3
//! (`generateur.py`) : il travaille sur le JSON composé, et le générateur le reprendra.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

use indexmap::IndexMap;
use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;

use crate::economie;
use crate::equipement::{Arme, Armure, verifier_arme, verifier_armure};
use crate::implants::{Implant, Systeme, verifier_catalogue};
use crate::magie::{Domaine, Effet, ProprieteSort, Puissance, Sort, verifier_domaines};
use crate::personnage::{Dict, MAGIE, NB_COMPETENCES_PARCOURS, noms_du_socle};
use crate::reglages::Curseur;
use crate::ressources;
use crate::sante_mentale::Choc;
use crate::vehicules::{vehicule_depuis_json, verifier_armement, verifier_vehicule};

/// Les huit genres, dans l'ordre de REGLES.md 1.2.
pub const GENRES: [&str; 8] = [
    "Fantasy",
    "Dark fantasy",
    "Horreur",
    "Contemporain",
    "Militaire",
    "Science-fiction",
    "Cyberpunk",
    "Post-apo",
];
/// Les raccourcis d'étiquettes : « moderne » vaut cinq genres.
pub const RACCOURCIS: [(&str, &[&str]); 4] = [
    ("médiéval", &["Fantasy", "Dark fantasy"]),
    (
        "moderne",
        &["Contemporain", "Horreur", "Militaire", "Cyberpunk", "Post-apo"],
    ),
    ("futuriste", &["Cyberpunk", "Science-fiction"]),
    ("tous", &GENRES),
];
pub const QUALITES: [&str; 4] = ["usé", "d'origine", "personnalisé", "unique"];
/// Les emplacements de modification de chaque qualité.
pub const EMPLACEMENTS: [(&str, usize); 4] =
    [("usé", 0), ("d'origine", 1), ("personnalisé", 2), ("unique", 3)];
/// Le bonus de compétence de chaque gamme.
pub const GAMMES: [(&str, i32); 3] = [("standard", 0), ("avancée", 5), ("militaire", 10)];
pub const EFFETS_IMPLANT: [&str; 6] = ["arme", "armure", "bonus", "utilitaire", "esthétique", "médical"];
/// Ce sur quoi une modification se pose.
pub const POUR: [&str; 7] = [
    "armes à distance",
    "armes de mêlée",
    "armures",
    "implants",
    "objets électroniques",
    "véhicules",
    "montures",
];
/// Les effets permis pour chaque « pour ».
pub const EFFETS_MODIFICATION: [(&str, &[&str]); 7] = [
    (
        "armes à distance",
        &["précision", "puissance", "propriété", "munitions", "utilitaire"],
    ),
    (
        "armes de mêlée",
        &["précision", "puissance", "propriété", "utilitaire"],
    ),
    ("armures", &["puissance", "confort", "utilitaire"]),
    ("implants", &["puissance", "utilitaire"]),
    ("objets électroniques", &["utilitaire"]),
    (
        "véhicules",
        &[
            "moteur",
            "châssis",
            "renfort",
            "blindage",
            "propriété",
            "support d'arme",
            "nitro",
            "utilitaire",
            "défensif",
        ],
    ),
    (
        "montures",
        &["moteur", "châssis", "renfort", "blindage", "propriété"],
    ),
];
/// Les plafonds des modifications d'un objet (REGLES.md 7.5).
pub const PLAFONDS: [(&str, i64); 5] = [
    ("précision", 10),
    ("puissance_arme", 2),
    ("puissance_armure", 2),
    ("puissance_implant", 10),
    ("propriété", 1),
];
/// La catégorie d'un implant selon son système ; les autres sont des cybermembres.
pub const CATEGORIES_IMPLANT: [(&str, &str); 5] = [
    ("Visage et yeux", "implants optiques"),
    ("Cortex frontal", "implants neuro"),
    ("Système nerveux", "implants neuro"),
    ("Peau", "implants de peau"),
    ("Organes internes", "organes internes"),
];
pub const DECKS: [&str; 2] = ["Deck neural", "Deck militaire"];
/// Les clés propres à la bibliothèque, que le moteur ne connaît pas.
pub const CHAMPS_BIBLIOTHEQUE: [&str; 1] = ["genres"];

/// Les bornes de l'année d'un cadre (`generateur.ANNEES`).
pub const ANNEES: (i64, i64) = (-3000, 3000);
/// L'ordre des retraits : les véhicules d'abord, une arme montée suit son véhicule (`generateur.ORDRE_RETRAIT`).
pub const ORDRE_RETRAIT: [&str; 3] = ["vehicules", "armes", "armures"];

fn plafond(nom: &str) -> i64 {
    PLAFONDS.iter().find(|(n, _)| *n == nom).map_or(0, |(_, v)| *v)
}

// --- Erreurs ---------------------------------------------------------------------------------------------

/// La bibliothèque ne respecte pas les règles. `erreurs` liste tous les problèmes trouvés.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("Bibliothèque invalide :\n- {}", .erreurs.join("\n- "))]
pub struct BibliothequeInvalide {
    pub erreurs: Vec<String>,
}

/// Ce que la bibliothèque n'a pas : un objet introuvable, un genre inconnu (le `KeyError` de Python).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct Introuvable(pub String);

// --- Aides au JSON (les `dict` de Python) ------------------------------------------------------------------

/// Le texte d'une clé ; vide si elle manque ou n'est pas un texte.
fn texte<'a>(entree: &'a Dict, cle: &str) -> &'a str {
    entree.get(cle).and_then(Value::as_str).unwrap_or("")
}

/// Les textes d'une liste (les valeurs qui ne sont pas des textes sont sautées).
fn textes(valeur: Option<&Value>) -> impl Iterator<Item = &str> {
    valeur
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

/// La longueur d'une liste (0 si ce n'en est pas une).
fn longueur(valeur: Option<&Value>) -> usize {
    valeur.and_then(Value::as_array).map_or(0, Vec::len)
}

/// La vérité d'une valeur selon Python : `None`, `False`, `0`, `""`, `[]` et `{}` sont faux.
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

/// `str(valeur)` en Python, pour les messages.
fn texte_python(valeur: Option<&Value>) -> String {
    match valeur {
        None | Some(Value::Null) => "None".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        Some(autre) => autre.to_string(),
    }
}

/// `repr(texte)` en Python : entre apostrophes, ou entre guillemets s'il contient une apostrophe et pas de guillemet.
fn repr_texte(texte: &str) -> String {
    let guillemet = if texte.contains('\'') && !texte.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut repr = String::with_capacity(texte.len() + 2);
    repr.push(guillemet);
    for c in texte.chars() {
        match c {
            '\\' => repr.push_str("\\\\"),
            '\n' => repr.push_str("\\n"),
            '\r' => repr.push_str("\\r"),
            '\t' => repr.push_str("\\t"),
            c if c == guillemet => {
                repr.push('\\');
                repr.push(c);
            }
            c if u32::from(c) < 0x20 || u32::from(c) == 0x7f => {
                repr.push_str(&format!("\\x{:02x}", u32::from(c)))
            }
            c => repr.push(c),
        }
    }
    repr.push(guillemet);
    repr
}

/// `repr(liste)` en Python.
fn repr_liste(valeurs: &[&Value]) -> String {
    let elements: Vec<String> = valeurs
        .iter()
        .map(|v| match v {
            Value::String(s) => repr_texte(s),
            autre => texte_python(Some(autre)),
        })
        .collect();
    format!("[{}]", elements.join(", "))
}

/// `str(KeyError(message))` en Python : le message entre apostrophes.
fn cle_manquante(erreur: &Introuvable) -> String {
    repr_texte(&erreur.0)
}

/// Un entier selon Python (`isinstance(x, int)`).
fn entier(valeur: Option<&Value>) -> Option<i64> {
    valeur
        .filter(|v| v.is_i64() || v.is_u64())
        .and_then(Value::as_i64)
}

/// L'entrée sans ses étiquettes de bibliothèque ni les clés données (le `sans` de `composer`).
fn sans(entree: &Dict, cles: &[&str]) -> Dict {
    entree
        .iter()
        .filter(|(k, _)| !CHAMPS_BIBLIOTHEQUE.contains(&k.as_str()) && !cles.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// Les genres d'une entrée, raccourcis dépliés : « moderne » vaut cinq genres.
pub fn genres_de<'a>(etiquettes: impl IntoIterator<Item = &'a str>) -> BTreeSet<String> {
    let mut genres = BTreeSet::new();
    for etiquette in etiquettes {
        match RACCOURCIS.iter().find(|(r, _)| *r == etiquette) {
            Some((_, deplies)) => genres.extend(deplies.iter().map(|g| (*g).to_string())),
            None => {
                genres.insert(etiquette.to_string());
            }
        }
    }
    genres
}

/// Les genres d'une entrée de la bibliothèque (sa clé `genres`).
fn genres_entree(entree: &Dict) -> BTreeSet<String> {
    genres_de(textes(entree.get("genres")))
}

/// La catégorie d'un implant, celle qu'un fabricant peut revendiquer.
pub fn categorie_implant(implant: &Dict) -> String {
    let nom = texte(implant, "nom");
    if DECKS.contains(&nom) {
        return "decks".to_string();
    }
    let systeme = texte(implant, "systeme");
    CATEGORIES_IMPLANT
        .iter()
        .find(|(s, _)| *s == systeme)
        .map_or("cybermembres", |(_, c)| *c)
        .to_string()
}

/// Les armes montées et l'arme intégrée d'un véhicule.
fn portees(vehicule: &Dict) -> Vec<String> {
    let mut armes: Vec<String> = vehicule
        .get("armes_montees")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| m.get("arme").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    if vrai(vehicule.get("arme_integree")) {
        armes.push(texte_python(vehicule.get("arme_integree")));
    }
    armes
}

/// Le domaine tel que le moteur le connaît (`univers._domaine_depuis_dict`).
fn domaine_depuis_json(d: &Dict) -> Result<Domaine, String> {
    let nom = d
        .get("nom")
        .and_then(Value::as_str)
        .ok_or_else(|| "un domaine sans nom".to_string())?;
    let mut effets = BTreeSet::new();
    for effet in d.get("effets").and_then(Value::as_array).into_iter().flatten() {
        let valeur = effet.as_str().unwrap_or("");
        effets.insert(
            Effet::depuis_valeur(valeur).ok_or_else(|| format!("effet inconnu {}", repr_texte(valeur)))?,
        );
    }
    let sorts = |cle: &str, improvisation: bool| -> Result<Vec<Sort>, String> {
        let mut sorts = Vec::new();
        for s in d.get(cle).and_then(Value::as_array).into_iter().flatten() {
            let champ = |c: &str| s.get(c).and_then(Value::as_str).unwrap_or("");
            let effet = Effet::depuis_valeur(champ("effet"))
                .ok_or_else(|| format!("effet inconnu {}", repr_texte(champ("effet"))))?;
            let puissance = Puissance::depuis_valeur(champ("puissance"))
                .ok_or_else(|| format!("puissance inconnue {}", repr_texte(champ("puissance"))))?;
            let propriete = if vrai(s.get("propriete")) {
                Some(
                    ProprieteSort::depuis_valeur(champ("propriete"))
                        .ok_or_else(|| format!("propriété inconnue {}", repr_texte(champ("propriete"))))?,
                )
            } else {
                None
            };
            sorts.push(Sort {
                nom: champ("nom").to_string(),
                effet,
                puissance,
                propriete,
                description: champ("description").to_string(),
                improvisation,
                domaine: nom.to_string(),
            });
        }
        Ok(sorts)
    };
    Ok(Domaine {
        nom: nom.to_string(),
        effets,
        sorts: sorts("sorts", false)?,
        improvisations: sorts("improvisations", true)?,
        description: texte(d, "description").to_string(),
    })
}

// --- La bibliothèque --------------------------------------------------------------------------------------

/// Toute la bibliothèque : chaque entrée sous sa forme JSON, avec ses étiquettes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bibliotheque {
    /// La fiche de chaque genre (`genres.json`).
    pub genres: IndexMap<String, Dict>,
    pub parcours: Vec<Dict>,
    pub armes: Vec<Dict>,
    pub armures: Vec<Dict>,
    pub modifications: Vec<Dict>,
    pub fabricants: Vec<Dict>,
    pub systemes: Vec<Dict>,
    pub implants: Vec<Dict>,
    pub vehicules: Vec<Dict>,
    pub modeles: Vec<Dict>,
    pub domaines: Vec<Dict>,
}

/// Les options de [`Bibliotheque::composer`], préremplies comme en Python.
#[derive(Debug, Clone, PartialEq)]
pub struct Composition {
    pub cadre: String,
    /// La valeur d'un [`Curseur`] (« standard » par défaut).
    pub curseur: String,
    pub monde_impitoyable: bool,
    pub chocs_banals: Vec<String>,
    /// Des objets propres à cet univers, ajoutés à ses listes (par exemple `{"armes": [...]}`).
    pub en_plus: Dict,
}

impl Default for Composition {
    fn default() -> Self {
        Self {
            cadre: String::new(),
            curseur: Curseur::Standard.valeur().to_string(),
            monde_impitoyable: false,
            chocs_banals: Vec::new(),
            en_plus: Dict::new(),
        }
    }
}

#[derive(Deserialize)]
struct ImplantsLus {
    systemes: Vec<Dict>,
    implants: Vec<Dict>,
}

fn par_nom<'a>(liste: &'a [Dict], nom: &str, quoi: &str) -> Result<&'a Dict, Introuvable> {
    liste
        .iter()
        .find(|e| texte(e, "nom") == nom)
        .ok_or_else(|| Introuvable(format!("Introuvable dans la bibliothèque : {quoi} « {nom} ».")))
}

impl Bibliotheque {
    /// Lit la bibliothèque embarquée, sans la vérifier.
    pub fn lire_ressources() -> Result<Self, BibliothequeInvalide> {
        fn lire<T: serde::de::DeserializeOwned>(nom: &str) -> Result<T, BibliothequeInvalide> {
            ressources::lire_bibliotheque(nom).map_err(|e| BibliothequeInvalide {
                erreurs: vec![e.to_string()],
            })
        }
        let implants: ImplantsLus = lire("implants.json")?;
        Ok(Self {
            genres: lire("genres.json")?,
            parcours: lire("parcours.json")?,
            armes: lire("armes.json")?,
            armures: lire("armures.json")?,
            modifications: lire("modifications.json")?,
            fabricants: lire("fabricants.json")?,
            systemes: implants.systemes,
            implants: implants.implants,
            vehicules: lire("vehicules.json")?,
            modeles: lire("modeles.json")?,
            domaines: lire("domaines.json")?,
        })
    }

    /// Les listes, dans l'ordre des champs (celui des vérifications de Python).
    fn listes(&self) -> [(&'static str, &Vec<Dict>); 10] {
        [
            ("parcours", &self.parcours),
            ("armes", &self.armes),
            ("armures", &self.armures),
            ("modifications", &self.modifications),
            ("fabricants", &self.fabricants),
            ("systemes", &self.systemes),
            ("implants", &self.implants),
            ("vehicules", &self.vehicules),
            ("modeles", &self.modeles),
            ("domaines", &self.domaines),
        ]
    }

    /// La bibliothèque en JSON, champ par champ (`dataclasses.asdict`).
    pub fn vers_json(&self) -> Value {
        let mut d = Dict::new();
        let genres: Dict = self
            .genres
            .iter()
            .map(|(g, fiche)| (g.clone(), Value::Object(fiche.clone())))
            .collect();
        d.insert("genres".into(), Value::Object(genres));
        for (champ, liste) in self.listes() {
            d.insert(
                champ.into(),
                Value::Array(liste.iter().cloned().map(Value::Object).collect()),
            );
        }
        Value::Object(d)
    }

    // --- Recherche ---

    /// L'arme de ce nom.
    pub fn arme(&self, nom: &str) -> Result<&Dict, Introuvable> {
        par_nom(&self.armes, nom, "arme")
    }

    /// L'armure de ce nom.
    pub fn armure(&self, nom: &str) -> Result<&Dict, Introuvable> {
        par_nom(&self.armures, nom, "armure")
    }

    /// La modification de ce nom.
    pub fn modification(&self, nom: &str) -> Result<&Dict, Introuvable> {
        par_nom(&self.modifications, nom, "modification")
    }

    /// Le fabricant de ce nom.
    pub fn fabricant(&self, nom: &str) -> Result<&Dict, Introuvable> {
        par_nom(&self.fabricants, nom, "fabricant")
    }

    /// L'implant de ce nom.
    pub fn implant(&self, nom: &str) -> Result<&Dict, Introuvable> {
        par_nom(&self.implants, nom, "implant")
    }

    /// Le véhicule de ce nom.
    pub fn vehicule(&self, nom: &str) -> Result<&Dict, Introuvable> {
        par_nom(&self.vehicules, nom, "véhicule")
    }

    /// L'objet de base d'un modèle de marque, selon son type (« arme », « armure » ou « véhicule »).
    fn base(&self, type_: &str, nom: &str) -> Result<&Dict, Introuvable> {
        match type_ {
            "arme" => self.arme(nom),
            "armure" => self.armure(nom),
            "véhicule" => self.vehicule(nom),
            autre => Err(Introuvable(autre.to_string())),
        }
    }

    /// Les compétences du socle et les compétences thématiques du genre.
    pub fn competences_du_genre(&self, genre: &str) -> BTreeSet<String> {
        let mut competences: BTreeSet<String> = noms_du_socle().map(str::to_string).collect();
        if let Some(fiche) = self.genres.get(genre) {
            competences.extend(
                fiche
                    .get("competences_thematiques")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|c| c.get("nom").and_then(Value::as_str))
                    .map(str::to_string),
            );
        }
        competences
    }

    /// Toutes les catégories d'objets, celles qu'un fabricant peut revendiquer.
    pub fn categories(&self) -> BTreeSet<String> {
        self.armes
            .iter()
            .chain(&self.armures)
            .chain(&self.vehicules)
            .map(|e| texte(e, "categorie").to_string())
            .chain(self.implants.iter().map(categorie_implant))
            .collect()
    }

    // --- Le filtre de campagne (REGLES.md 1.3) ---

    /// Ne garde que ce qui a droit au genre et à la magie choisis.
    pub fn filtrer(&self, genre: &str, magie: bool) -> Result<Bibliotheque, Introuvable> {
        if !GENRES.contains(&genre) {
            return Err(Introuvable(format!(
                "Genre inconnu : « {genre} ». Genres : {}.",
                GENRES.join(", ")
            )));
        }
        let fiche = self
            .genres
            .get(genre)
            .ok_or_else(|| Introuvable(genre.to_string()))?;
        let permis = |liste: &[Dict]| -> Vec<Dict> {
            liste
                .iter()
                .filter(|e| genres_entree(e).contains(genre))
                .cloned()
                .collect()
        };
        let implants = vrai(fiche.get("implants"));
        Ok(Bibliotheque {
            genres: IndexMap::from([(genre.to_string(), fiche.clone())]),
            parcours: self
                .parcours
                .iter()
                .filter(|p| texte(p, "genre") == genre && (magie || !vrai(p.get("magie"))))
                .cloned()
                .collect(),
            armes: permis(&self.armes),
            armures: permis(&self.armures),
            modifications: permis(&self.modifications),
            fabricants: permis(&self.fabricants),
            systemes: if implants {
                self.systemes.clone()
            } else {
                Vec::new()
            },
            implants: if implants {
                permis(&self.implants)
            } else {
                Vec::new()
            },
            vehicules: permis(&self.vehicules),
            modeles: permis(&self.modeles),
            domaines: if magie { permis(&self.domaines) } else { Vec::new() },
        })
    }

    // --- Composer un univers ---

    /// Le JSON d'un univers pioché dans la bibliothèque : tout ce qui a droit au genre et à la magie, les modèles de
    /// marque compris, avec les parcours, leurs descriptions et leurs listes de départ. Les noms restent ceux de la
    /// bibliothèque : les adapter au cadre, c'est le travail du générateur.
    pub fn composer(
        &self,
        genre: &str,
        magie: bool,
        nom: &str,
        options: &Composition,
    ) -> Result<Dict, Introuvable> {
        let f = self.filtrer(genre, magie)?;
        let fiche = f
            .genres
            .get(genre)
            .ok_or_else(|| Introuvable(genre.to_string()))?;
        let mods: HashMap<&str, Value> = f
            .modifications
            .iter()
            .map(|m| (texte(m, "nom"), Value::Object(sans(m, &["pour"]))))
            .collect();
        let mut modeles: IndexMap<&str, Vec<Value>> = IndexMap::from([
            ("arme", Vec::new()),
            ("armure", Vec::new()),
            ("véhicule", Vec::new()),
        ]);
        for m in &f.modeles {
            let type_ = texte(m, "type");
            let mut objet = self.base(type_, texte(m, "base"))?.clone();
            objet.insert("nom".into(), m.get("nom").cloned().unwrap_or(Value::Null));
            objet.insert("qualite".into(), m.get("qualite").cloned().unwrap_or(Value::Null));
            objet.insert(
                "fabricant".into(),
                m.get("fabricant").cloned().unwrap_or(Value::Null),
            );
            let mut poses = Vec::new();
            for n in textes(m.get("modifications")) {
                poses.push(mods.get(n).cloned().ok_or_else(|| Introuvable(n.to_string()))?);
            }
            objet.insert("modifications".into(), Value::Array(poses));
            modeles
                .get_mut(type_)
                .ok_or_else(|| Introuvable(type_.to_string()))?
                .push(Value::Object(sans(&objet, &[])));
        }
        let mut modeles_de = |type_: &str| modeles.get_mut(type_).map(std::mem::take).unwrap_or_default();
        let liste = |entrees: &[Dict]| -> Vec<Value> {
            entrees.iter().map(|e| Value::Object(sans(e, &[]))).collect()
        };
        let par_parcours = |cle: &str, seulement_vrai: bool| -> Value {
            Value::Object(
                f.parcours
                    .iter()
                    .filter(|p| !seulement_vrai || vrai(p.get(cle)))
                    .map(|p| {
                        (
                            texte(p, "nom").to_string(),
                            p.get(cle).cloned().unwrap_or(Value::Null),
                        )
                    })
                    .collect(),
            )
        };

        let mut donnees = Dict::new();
        donnees.insert("nom".into(), Value::from(nom));
        donnees.insert("genre".into(), Value::from(genre));
        donnees.insert("cadre".into(), Value::from(options.cadre.as_str()));
        donnees.insert("curseur".into(), Value::from(options.curseur.as_str()));
        donnees.insert("monde_impitoyable".into(), Value::Bool(options.monde_impitoyable));
        donnees.insert("magie".into(), Value::Bool(magie));
        donnees.insert(
            "habillage".into(),
            fiche
                .get("habillage")
                .cloned()
                .unwrap_or_else(|| Value::Object(Dict::new())),
        );
        donnees.insert(
            "competences_thematiques".into(),
            fiche
                .get("competences_thematiques")
                .cloned()
                .unwrap_or_else(|| Value::Array(Vec::new())),
        );
        donnees.insert("parcours".into(), par_parcours("competences", false));
        donnees.insert("descriptions".into(), par_parcours("description", false));
        donnees.insert("equipements".into(), par_parcours("equipement", true));
        donnees.insert("rangs".into(), par_parcours("rang", true));
        donnees.insert(
            "monnaie".into(),
            fiche
                .get("monnaie")
                .cloned()
                .unwrap_or_else(|| Value::from("crédits")),
        );
        donnees.insert(
            "niveaux_de_vie".into(),
            fiche
                .get("niveaux_de_vie")
                .cloned()
                .unwrap_or_else(|| Value::Object(Dict::new())),
        );
        let mut armes = liste(&f.armes);
        armes.extend(modeles_de("arme"));
        donnees.insert("armes".into(), Value::Array(armes));
        let mut armures = liste(&f.armures);
        armures.extend(modeles_de("armure"));
        donnees.insert("armures".into(), Value::Array(armures));
        donnees.insert(
            "chocs_banals".into(),
            Value::Array(
                options
                    .chocs_banals
                    .iter()
                    .map(|c| Value::from(c.as_str()))
                    .collect(),
            ),
        );
        if !f.implants.is_empty() {
            let mut implants = Dict::new();
            implants.insert(
                "systemes".into(),
                Value::Array(f.systemes.iter().cloned().map(Value::Object).collect()),
            );
            implants.insert("implants".into(), Value::Array(liste(&f.implants)));
            donnees.insert("implants".into(), Value::Object(implants));
        }
        if !f.vehicules.is_empty() {
            let mut vehicules = liste(&f.vehicules);
            vehicules.extend(modeles_de("véhicule"));
            donnees.insert("vehicules".into(), Value::Array(vehicules));
        }
        if magie && !f.domaines.is_empty() {
            donnees.insert("domaines".into(), Value::Array(liste(&f.domaines)));
        }
        for (cle, objets) in &options.en_plus {
            let Some(objets) = objets.as_array() else {
                return Err(Introuvable(format!(
                    "« {cle} » : on n'ajoute qu'une liste d'objets."
                )));
            };
            match donnees.get_mut(cle) {
                None => {
                    donnees.insert(cle.clone(), Value::Array(objets.clone()));
                }
                Some(Value::Array(liste)) => liste.extend(objets.iter().cloned()),
                Some(_) => {
                    return Err(Introuvable(format!(
                        "« {cle} » n'est pas une liste de l'univers."
                    )));
                }
            }
        }
        Ok(donnees)
    }

    // --- Vérifications ---

    /// Liste tous les problèmes de la bibliothèque (vide si elle est valide).
    pub fn verifier(&self) -> Vec<String> {
        let mut erreurs = Vec::new();
        for (champ, liste) in self.listes() {
            // Un nom est unique dans sa liste ; un parcours, dans son genre (le Journaliste existe en Horreur et en
            // Contemporain)
            let noms: Vec<(&str, &str)> = liste
                .iter()
                .map(|e| {
                    (
                        if champ == "parcours" {
                            texte(e, "genre")
                        } else {
                            ""
                        },
                        texte(e, "nom"),
                    )
                })
                .collect();
            let mut doubles: Vec<(&str, &str)> = Vec::new();
            for n in &noms {
                if noms.iter().filter(|m| *m == n).count() > 1 && !doubles.contains(n) {
                    doubles.push(*n);
                }
            }
            for (_, nom) in doubles {
                erreurs.push(format!("{champ} : « {nom} » existe deux fois."));
            }
            for entree in liste {
                if let Some(genres) = entree.get("genres") {
                    let inconnus: Vec<&Value> = genres
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|g| {
                            let g = g.as_str().unwrap_or("");
                            !GENRES.contains(&g) && !RACCOURCIS.iter().any(|(r, _)| *r == g)
                        })
                        .collect();
                    if !inconnus.is_empty() {
                        erreurs.push(format!(
                            "{} : genre inconnu {}.",
                            texte(entree, "nom"),
                            repr_liste(&inconnus)
                        ));
                    }
                }
            }
        }
        erreurs.extend(self.verifier_genres());
        erreurs.extend(self.verifier_armes());
        erreurs.extend(self.verifier_armures());
        erreurs.extend(self.verifier_modifications());
        erreurs.extend(self.verifier_fabricants());
        erreurs.extend(self.verifier_implants());
        erreurs.extend(self.verifier_vehicules());
        erreurs.extend(self.verifier_modeles());
        erreurs.extend(self.verifier_parcours());
        erreurs.extend(self.verifier_annees());
        let noms: BTreeSet<String> = self
            .armes
            .iter()
            .chain(&self.armures)
            .chain(&self.implants)
            .chain(&self.vehicules)
            .map(|e| texte(e, "nom").to_string())
            .collect();
        erreurs.extend(economie::verifier_exceptions(&noms));
        if !self.domaines.is_empty() {
            let mut domaines = Vec::new();
            let mut lisibles = true;
            for d in &self.domaines {
                match domaine_depuis_json(d) {
                    Ok(domaine) => domaines.push(domaine),
                    Err(erreur) => {
                        lisibles = false;
                        erreurs.push(format!("{} : fiche mal formée ({erreur}).", texte(d, "nom")));
                    }
                }
            }
            if lisibles {
                erreurs.extend(verifier_domaines(&domaines));
            }
        }
        erreurs
    }

    fn verifier_genres(&self) -> Vec<String> {
        let mut erreurs: Vec<String> = GENRES
            .iter()
            .filter(|g| !self.genres.contains_key(**g))
            .map(|g| format!("Genre manquant : {g}."))
            .collect();
        let socle: HashSet<&str> = noms_du_socle().collect();
        for (genre, fiche) in &self.genres {
            match fiche.get("reglages").filter(|r| !r.is_null()) {
                None => erreurs.push(format!("{genre} : pas de réglages par défaut.")),
                Some(reglages) => {
                    let curseur = reglages.get("curseur");
                    if Curseur::depuis_valeur(curseur.and_then(Value::as_str).unwrap_or("")).is_none() {
                        erreurs.push(format!(
                            "{genre} : curseur inconnu « {} ».",
                            texte_python(curseur)
                        ));
                    }
                    for choc in reglages
                        .get("chocs_banals")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        if Choc::depuis_nom(choc.as_str().unwrap_or("")).is_none() {
                            erreurs.push(format!(
                                "{genre} : choc inconnu « {} ».",
                                texte_python(Some(choc))
                            ));
                        }
                    }
                }
            }
            for socle_habille in fiche
                .get("habillage")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .map(|(k, _)| k)
            {
                if !socle.contains(socle_habille.as_str()) {
                    erreurs.push(format!(
                        "{genre} : habillage d'une compétence qui n'est pas du socle « {socle_habille} »."
                    ));
                }
            }
            let statut = fiche
                .get("magie")
                .and_then(|m| m.get("statut"))
                .and_then(Value::as_str);
            if !matches!(statut, Some("activée" | "désactivée" | "option")) {
                erreurs.push(format!("{genre} : statut de magie inconnu."));
            }
            for thematique in fiche
                .get("competences_thematiques")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let base = thematique.get("base").and_then(Value::as_f64);
                if !base.is_some_and(|b| (0.0..=10.0).contains(&b)) {
                    erreurs.push(format!(
                        "{genre} : « {} » a une base de 0 à 10.",
                        texte_python(thematique.get("nom"))
                    ));
                }
            }
        }
        erreurs
    }

    /// Chaque arme, armure et véhicule a son année d'apparition ; un véhicule n'est jamais plus ancien que les armes
    /// qu'il porte (le filtre par époque les retire ensemble).
    fn verifier_annees(&self) -> Vec<String> {
        let mut erreurs = Vec::new();
        for entree in self.armes.iter().chain(&self.armures).chain(&self.vehicules) {
            if entier(entree.get("apparition")).is_none() {
                erreurs.push(format!(
                    "{} : il lui faut une année d'apparition.",
                    texte(entree, "nom")
                ));
            }
        }
        for a in &self.armes {
            let calibres: Vec<&Value> = a
                .get("calibres")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .collect();
            let mal_forme = calibres.iter().any(|c| {
                let nom_vide = match c.get("nom") {
                    None => true,
                    Some(Value::String(s)) => s.trim().is_empty(),
                    Some(_) => false,
                };
                entier(c.get("apparition")).is_none() || nom_vide
            });
            if mal_forme {
                erreurs.push(format!(
                    "{} : chaque calibre a un nom et une année.",
                    texte(a, "nom")
                ));
                continue;
            }
            let dates: Vec<i64> = calibres
                .iter()
                .filter_map(|c| entier(c.get("apparition")))
                .collect();
            if !dates.is_sorted() {
                erreurs.push(format!(
                    "{} : les calibres se rangent du plus ancien au plus récent.",
                    texte(a, "nom")
                ));
            }
            if let (Some(premiere), Some(apparition)) = (dates.first(), entier(a.get("apparition")))
                && *premiere > apparition
            {
                erreurs.push(format!(
                    "{} ({apparition}) n'a aucun calibre à son apparition.",
                    texte(a, "nom")
                ));
            }
        }
        let annees: HashMap<&str, Option<i64>> = self
            .armes
            .iter()
            .map(|a| (texte(a, "nom"), entier(a.get("apparition"))))
            .collect();
        for v in &self.vehicules {
            for arme in portees(v) {
                if let (Some(Some(annee)), Some(apparition)) =
                    (annees.get(arme.as_str()), entier(v.get("apparition")))
                    && *annee > apparition
                {
                    erreurs.push(format!(
                        "{} ({apparition}) porte « {arme} », plus récent ({annee}).",
                        texte(v, "nom")
                    ));
                }
            }
        }
        erreurs
    }

    fn verifier_armes(&self) -> Vec<String> {
        let mut erreurs = Vec::new();
        for entree in &self.armes {
            let nom = texte(entree, "nom");
            match Arme::depuis_json(&Value::Object(sans(entree, &[]))) {
                Ok(arme) => erreurs.extend(
                    verifier_arme(&arme, true)
                        .into_iter()
                        .map(|e| format!("{nom} : {e}")),
                ),
                Err(erreur) => erreurs.push(format!("{nom} : fiche mal formée ({erreur}).")),
            }
        }
        erreurs
    }

    fn verifier_armures(&self) -> Vec<String> {
        let mut erreurs = Vec::new();
        for entree in &self.armures {
            let nom = texte(entree, "nom");
            match Armure::depuis_json(&Value::Object(sans(entree, &[]))) {
                Ok(armure) => {
                    erreurs.extend(
                        verifier_armure(&armure, true)
                            .into_iter()
                            .map(|e| format!("{nom} : {e}")),
                    );
                }
                Err(erreur) => erreurs.push(format!("{nom} : fiche mal formée ({erreur}).")),
            }
        }
        erreurs
    }

    fn verifier_modifications(&self) -> Vec<String> {
        let mut erreurs = Vec::new();
        for m in &self.modifications {
            let nom = texte(m, "nom");
            let pour = texte_python(m.get("pour"));
            let effet = texte_python(m.get("effet"));
            match EFFETS_MODIFICATION.iter().find(|(p, _)| *p == pour) {
                None => erreurs.push(format!("{nom} : « pour » inconnu « {pour} ».")),
                Some((_, effets)) if !effets.contains(&effet.as_str()) => {
                    erreurs.push(format!("{nom} : l'effet « {effet} » ne va pas sur des {pour}."));
                }
                Some(_) => {}
            }
            let valeur = m.get("valeur").and_then(Value::as_f64);
            if (effet == "précision" || effet == "confort") && valeur != Some(5.0) {
                erreurs.push(format!("{nom} : une modification de {effet} vaut 5."));
            }
            if effet == "puissance" && valeur != Some(1.0) && valeur != Some(5.0) {
                erreurs.push(format!(
                    "{nom} : une modification de puissance vaut +1 (+5 pour un implant)."
                ));
            }
            if effet == "propriété" && !vrai(m.get("propriete")) {
                erreurs.push(format!("{nom} : quelle propriété ?"));
            }
        }
        erreurs
    }

    fn verifier_fabricants(&self) -> Vec<String> {
        let mut erreurs = Vec::new();
        let categories = self.categories();
        let noms_mods: HashSet<&str> = self.modifications.iter().map(|m| texte(m, "nom")).collect();
        for f in &self.fabricants {
            let nom = texte(f, "nom");
            for (categorie, modification) in f
                .get("categories")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
            {
                if !categories.contains(categorie) {
                    erreurs.push(format!("{nom} : catégorie inconnue « {categorie} »."));
                }
                if !modification.is_null() && !modification.as_str().is_some_and(|m| noms_mods.contains(m)) {
                    erreurs.push(format!(
                        "{nom} : modification d'usine inconnue « {} ».",
                        texte_python(Some(modification))
                    ));
                }
            }
            if !vrai(f.get("reputation")) {
                erreurs.push(format!("{nom} : il lui faut une réputation."));
            }
        }
        erreurs
    }

    fn verifier_implants(&self) -> Vec<String> {
        let competences = if self.genres.contains_key("Cyberpunk") {
            self.competences_du_genre("Cyberpunk")
        } else {
            noms_du_socle().map(str::to_string).collect()
        };
        let systemes: Result<Vec<Systeme>, _> = self
            .systemes
            .iter()
            .map(|s| Systeme::depuis_json(&Value::Object(s.clone())))
            .collect();
        let implants: Result<Vec<Implant>, _> = self
            .implants
            .iter()
            .map(|i| Implant::depuis_json(&Value::Object(i.clone())))
            .collect();
        match (systemes, implants) {
            (Ok(systemes), Ok(implants)) => verifier_catalogue(&systemes, &implants, &competences),
            (Err(erreur), _) | (_, Err(erreur)) => vec![format!("Implants mal formés ({erreur}).")],
        }
    }

    fn verifier_vehicules(&self) -> Vec<String> {
        let mut erreurs = Vec::new();
        let mut armes: IndexMap<String, Arme> = IndexMap::new();
        for a in &self.armes {
            if let Ok(arme) = Arme::depuis_json(&Value::Object(sans(a, &[]))) {
                armes.insert(texte(a, "nom").to_string(), arme);
            } // sinon, verifier_armes la signale déjà
        }
        let mods: HashMap<&str, &Dict> = self.modifications.iter().map(|m| (texte(m, "nom"), m)).collect();
        let noms: HashSet<&str> = self.vehicules.iter().map(|v| texte(v, "nom")).collect();
        for v in &self.vehicules {
            let nom = texte(v, "nom");
            let vehicule = match vehicule_depuis_json(&Value::Object(v.clone()), None) {
                Ok(vehicule) => vehicule,
                Err(erreur) => {
                    erreurs.push(format!("{nom} : fiche mal formée ({erreur})."));
                    continue;
                }
            };
            erreurs.extend(
                verifier_vehicule(&vehicule, true)
                    .into_iter()
                    .chain(verifier_armement(&vehicule, &armes))
                    .map(|e| format!("{nom} : {e}")),
            );
            for systeme in textes(v.get("systemes")) {
                if mods.get(systeme).map(|m| texte(m, "effet")) != Some("défensif") {
                    erreurs.push(format!(
                        "{nom} : le système « {systeme} » n'est pas dans les modifications."
                    ));
                }
            }
            if let Some(drones) = v.get("drones") {
                let modele = drones.get("modele");
                if !modele.and_then(Value::as_str).is_some_and(|m| noms.contains(m)) {
                    erreurs.push(format!("{nom} : drone inconnu « {} ».", texte_python(modele)));
                }
            }
            // Une arme montée existe dans tous les genres de son véhicule : sinon l'univers composé la perd
            for arme in portees(v) {
                if !armes.contains_key(&arme) {
                    continue;
                }
                let genres_arme = self
                    .armes
                    .iter()
                    .find(|a| texte(a, "nom") == arme)
                    .map(genres_entree)
                    .unwrap_or_default();
                let manque: Vec<String> = genres_entree(v).difference(&genres_arme).cloned().collect();
                if !manque.is_empty() {
                    erreurs.push(format!("{nom} : « {arme} » manque en {}.", manque.join(", ")));
                }
            }
        }
        erreurs
    }

    fn verifier_modeles(&self) -> Vec<String> {
        let mut erreurs = Vec::new();
        for m in &self.modeles {
            let nom = texte(m, "nom");
            let type_ = texte(m, "type");
            let base = match self.base(type_, texte(m, "base")) {
                Ok(base) => base,
                Err(erreur) => {
                    erreurs.push(format!("{nom} : {}", cle_manquante(&erreur)));
                    continue;
                }
            };
            let qualite = texte(m, "qualite");
            let Some((_, emplacements)) = EMPLACEMENTS.iter().find(|(q, _)| *q == qualite) else {
                erreurs.push(format!(
                    "{nom} : qualité inconnue « {} ».",
                    texte_python(m.get("qualite"))
                ));
                continue;
            };
            let noms_mods: Vec<&str> = textes(m.get("modifications")).collect();
            if longueur(m.get("modifications")) > *emplacements {
                erreurs.push(format!("{nom} : trop de modifications pour un objet {qualite}."));
            }
            if noms_mods.iter().collect::<HashSet<_>>().len() != noms_mods.len() {
                erreurs.push(format!("{nom} : une modification ne se pose qu'une fois."));
            }
            let mods: Result<Vec<&Dict>, Introuvable> =
                noms_mods.iter().map(|n| self.modification(n)).collect();
            let mods = match mods {
                Ok(mods) => mods,
                Err(erreur) => {
                    erreurs.push(format!("{nom} : {}", cle_manquante(&erreur)));
                    continue;
                }
            };
            if vrai(m.get("fabricant")) {
                let fabricant = match self.fabricant(texte(m, "fabricant")) {
                    Ok(fabricant) => fabricant,
                    Err(erreur) => {
                        erreurs.push(format!("{nom} : {}", cle_manquante(&erreur)));
                        continue;
                    }
                };
                let categorie = texte(base, "categorie");
                match fabricant.get("categories").and_then(|c| c.get(categorie)) {
                    None => erreurs.push(format!(
                        "{nom} : {} ne fabrique pas de {categorie}.",
                        texte(fabricant, "nom")
                    )),
                    Some(usine) => {
                        if vrai(Some(usine)) && !usine.as_str().is_some_and(|u| noms_mods.contains(&u)) {
                            erreurs.push(format!(
                                "{nom} : il manque la modification d'usine « {} ».",
                                texte_python(Some(usine))
                            ));
                        }
                    }
                }
            }
            let mut objet = base.clone();
            objet.insert("qualite".into(), m.get("qualite").cloned().unwrap_or(Value::Null));
            objet.insert(
                "fabricant".into(),
                m.get("fabricant").cloned().unwrap_or(Value::Null),
            );
            if type_ == "arme" || type_ == "armure" {
                // Le moteur vérifie l'objet monté, avec sa qualité et ses modifications (7.5)
                let poses: Vec<Value> = mods
                    .iter()
                    .map(|x| Value::Object(sans(x, &["pour", "electronique"])))
                    .collect();
                objet.insert("modifications".into(), Value::Array(poses));
                let objet = Value::Object(sans(&objet, &[]));
                let verifiees = if type_ == "arme" {
                    Arme::depuis_json(&objet).map(|a| verifier_arme(&a, true))
                } else {
                    Armure::depuis_json(&objet).map(|a| verifier_armure(&a, true))
                };
                match verifiees {
                    Ok(liste) => erreurs.extend(liste.into_iter().map(|e| format!("{nom} : {e}"))),
                    Err(erreur) => erreurs.push(format!("{nom} : fiche mal formée ({erreur}).")),
                }
            } else {
                let poses: Vec<Value> = mods.iter().map(|x| Value::Object((*x).clone())).collect();
                objet.insert("modifications".into(), Value::Array(poses));
                match vehicule_depuis_json(&Value::Object(objet), None) {
                    Ok(v) => erreurs.extend(
                        verifier_vehicule(&v, true)
                            .into_iter()
                            .map(|e| format!("{nom} : {e}")),
                    ),
                    Err(erreur) => erreurs.push(format!("{nom} : fiche mal formée ({erreur}).")),
                }
            }
            let somme = |effet: &str| -> i64 {
                mods.iter()
                    .filter(|x| texte(x, "effet") == effet)
                    .map(|x| x.get("valeur").and_then(Value::as_i64).unwrap_or(0))
                    .sum()
            };
            let proprietes = mods.iter().filter(|x| texte(x, "effet") == "propriété").count();
            if somme("précision") > plafond("précision")
                || somme("puissance") > 2
                || proprietes as i64 > plafond("propriété")
            {
                erreurs.push(format!("{nom} : les modifications dépassent le plafond (7.5)."));
            }
        }
        erreurs
    }

    fn verifier_parcours(&self) -> Vec<String> {
        let mut erreurs = Vec::new();
        let rangs: Vec<&str> = economie::RANGS.iter().map(|r| r.nom).collect();
        for p in &self.parcours {
            let genre = texte(p, "genre");
            let nom = format!(
                "{} ({})",
                texte_python(p.get("nom")),
                texte_python(p.get("genre"))
            );
            if !GENRES.contains(&genre) {
                erreurs.push(format!("{nom} : genre inconnu."));
                continue;
            }
            if let Some(rang) = p.get("rang")
                && !rang.as_str().is_some_and(|r| rangs.contains(&r))
            {
                erreurs.push(format!(
                    "{nom} : rang de revenu inconnu « {} » ({}).",
                    texte_python(Some(rang)),
                    rangs.join(", ")
                ));
            }
            let competences: Vec<&str> = textes(p.get("competences")).collect();
            let distinctes: HashSet<&&str> = competences.iter().collect();
            if longueur(p.get("competences")) != NB_COMPETENCES_PARCOURS
                || distinctes.len() != competences.len()
            {
                erreurs.push(format!(
                    "{nom} : {NB_COMPETENCES_PARCOURS} compétences distinctes attendues."
                ));
            }
            let permises = self.competences_du_genre(genre);
            for c in &competences {
                if !permises.contains(*c) {
                    erreurs.push(format!("{nom} : compétence inconnue dans ce genre « {c} »."));
                }
            }
            if vrai(p.get("magie")) {
                if !competences.contains(&MAGIE) {
                    erreurs.push(format!("{nom} : un parcours de magie contient la Magie."));
                }
                let statut = self
                    .genres
                    .get(genre)
                    .and_then(|g| g.get("magie"))
                    .and_then(|m| m.get("statut"))
                    .and_then(Value::as_str);
                if statut == Some("désactivée") {
                    erreurs.push(format!("{nom} : parcours de magie dans un genre sans magie."));
                }
            } else if competences.contains(&MAGIE) {
                erreurs.push(format!(
                    "{nom} : la Magie n'est que dans un parcours marqué magie."
                ));
            }
            if texte(p, "description").trim().is_empty() {
                erreurs.push(format!("{nom} : il lui faut une description."));
            }
            if let Some(equipement) = p.get("equipement") {
                let vide = Dict::new();
                erreurs.extend(self.verifier_equipement(
                    &nom,
                    genre,
                    equipement.as_object().unwrap_or(&vide),
                ));
            }
        }
        erreurs
    }

    /// Les listes de choix de l'équipement de départ (REGLES.md 5).
    fn verifier_equipement(&self, nom: &str, genre: &str, equipement: &Dict) -> Vec<String> {
        let mut erreurs = Vec::new();
        for case in ["armes", "armures", "implants", "vehicules"] {
            let options: &[Value] = equipement
                .get(case)
                .and_then(Value::as_array)
                .map_or(&[], Vec::as_slice);
            if (case != "vehicules" && !(1..=3).contains(&options.len())) || options.len() > 3 {
                erreurs.push(format!("{nom} : de 1 à 3 options pour « {case} »."));
            }
            for option in options {
                if option.is_null() {
                    continue;
                }
                let option = texte_python(Some(option));
                let trouve = match case {
                    "armes" => self.arme(&option),
                    "armures" => self.armure(&option),
                    "implants" => self.implant(&option),
                    _ => self.vehicule(&option),
                };
                let objet = match trouve {
                    Ok(objet) => objet,
                    Err(erreur) => {
                        erreurs.push(format!("{nom} : {}", cle_manquante(&erreur)));
                        continue;
                    }
                };
                if !genres_entree(objet).contains(genre) {
                    erreurs.push(format!("{nom} : « {option} » n'existe pas dans ce genre."));
                }
                if case == "armures"
                    && objet
                        .get("protection")
                        .and_then(Value::as_f64)
                        .is_some_and(|p| p > 3.0)
                {
                    erreurs.push(format!(
                        "{nom} : « {option} » protège plus de 3 : interdit à la création."
                    ));
                }
                if case == "implants" && texte(objet, "gamme") != "standard" {
                    erreurs.push(format!("{nom} : « {option} » n'est pas de gamme standard."));
                }
                if case == "vehicules" && !matches!(texte(objet, "gabarit"), "léger" | "moyen") {
                    erreurs.push(format!("{nom} : « {option} » est trop lourd pour un départ."));
                }
            }
        }
        if !(3..=4).contains(&longueur(equipement.get("objets"))) {
            erreurs.push(format!("{nom} : de 3 à 4 objets racontés."));
        }
        erreurs
    }
}

/// La bibliothèque embarquée, chargée et vérifiée une seule fois. Rend [`BibliothequeInvalide`] si une entrée
/// enfreint les règles.
pub fn charger() -> Result<&'static Bibliotheque, BibliothequeInvalide> {
    static BIBLIOTHEQUE: OnceLock<Result<Bibliotheque, BibliothequeInvalide>> = OnceLock::new();
    BIBLIOTHEQUE
        .get_or_init(|| {
            let bibliotheque = Bibliotheque::lire_ressources()?;
            let erreurs = bibliotheque.verifier();
            if erreurs.is_empty() {
                Ok(bibliotheque)
            } else {
                Err(BibliothequeInvalide { erreurs })
            }
        })
        .as_ref()
        .map_err(Clone::clone)
}

// --- Le tri par époque (generateur.py) --------------------------------------------------------------------

/// Pour chaque arme à feu de l'univers composé, le calibre le plus récent qui existe à l'année du cadre (le plus
/// récent de tous, sans année). Une arme n'existe jamais avant son premier calibre : elle en a toujours un.
pub fn calibres_par_epoque(donnees: &Dict, annee: Option<i64>) -> IndexMap<String, String> {
    let mut choisis = IndexMap::new();
    for arme in donnees
        .get("armes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let possibles: Vec<&Value> = arme
            .get("calibres")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|c| {
                annee.is_none_or(|a| {
                    c.get("apparition")
                        .and_then(Value::as_i64)
                        .is_some_and(|x| x <= a)
                })
            })
            .collect();
        if let Some(dernier) = possibles.last() {
            choisis.insert(texte_python(arme.get("nom")), texte_python(dernier.get("nom")));
        }
    }
    choisis
}

/// Ce que le code retire tout seul de l'univers composé : les objets apparus après l'année du cadre. La bibliothèque
/// garantit qu'un véhicule n'est jamais plus ancien que ses armes : une arme retirée n'est jamais montée sur un
/// véhicule gardé.
pub fn retraits_par_epoque(donnees: &Dict, annee: i64) -> IndexMap<String, Vec<String>> {
    let mut retraits = IndexMap::new();
    for categorie in ORDRE_RETRAIT {
        let trop_recents: Vec<String> = donnees
            .get(categorie)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|x| x.get("apparition").and_then(Value::as_i64).unwrap_or(ANNEES.0) > annee)
            .map(|x| texte_python(x.get("nom")))
            .collect();
        if !trop_recents.is_empty() {
            retraits.insert(categorie.to_string(), trop_recents);
        }
    }
    retraits
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use sha2::{Digest, Sha256};

    fn bibliotheque() -> Bibliotheque {
        charger().unwrap().clone()
    }

    fn erreurs_avec(modifier: impl FnOnce(&mut Bibliotheque)) -> Vec<String> {
        let mut copie = bibliotheque();
        modifier(&mut copie);
        copie.verifier()
    }

    fn entree<'a>(liste: &'a mut [Dict], nom: &str) -> &'a mut Dict {
        liste.iter_mut().find(|e| texte(e, "nom") == nom).unwrap()
    }

    fn contient(erreurs: &[String], morceau: &str) -> bool {
        erreurs.iter().any(|e| e.contains(morceau))
    }

    fn noms(liste: &[Dict]) -> BTreeSet<&str> {
        liste.iter().map(|e| texte(e, "nom")).collect()
    }

    fn empreinte(valeur: &impl serde::Serialize) -> String {
        let texte = serde_json::to_string(valeur).unwrap();
        Sha256::digest(texte.as_bytes())
            .iter()
            .map(|o| format!("{o:02x}"))
            .collect()
    }

    /// Les réglages par défaut du genre, comme les prend `choix_par_defaut`.
    fn par_defaut(b: &Bibliotheque, genre: &str, cadre: &str) -> (bool, Composition) {
        let fiche = &b.genres[genre];
        let reglages = &fiche["reglages"];
        let composition = Composition {
            cadre: cadre.to_string(),
            curseur: reglages["curseur"].as_str().unwrap().to_string(),
            monde_impitoyable: reglages["monde_impitoyable"].as_bool().unwrap(),
            chocs_banals: textes(reglages.get("chocs_banals")).map(str::to_string).collect(),
            en_plus: Dict::new(),
        };
        (fiche["magie"]["statut"] == "activée", composition)
    }

    // --- test_bibliotheque.py ---

    #[test]
    fn la_bibliotheque_est_valide() {
        let b = charger().unwrap();
        assert_eq!(b.verifier(), Vec::<String>::new());
        assert_eq!(b.parcours.len(), 159);
        let genres: BTreeSet<&str> = b.genres.keys().map(String::as_str).collect();
        assert_eq!(genres, GENRES.into_iter().collect());
    }

    #[test]
    fn les_raccourcis_de_genre() {
        let attendu = |g: &[&str]| -> BTreeSet<String> { g.iter().map(|x| x.to_string()).collect() };
        assert_eq!(
            genres_de(["moderne"]),
            attendu(&["Contemporain", "Horreur", "Militaire", "Cyberpunk", "Post-apo"])
        );
        assert_eq!(
            genres_de(["futuriste", "Militaire"]),
            attendu(&["Cyberpunk", "Science-fiction", "Militaire"])
        );
        assert_eq!(genres_de(["tous"]), attendu(&GENRES));
    }

    #[test]
    fn le_filtre_du_cyberpunk() {
        let cyber = charger().unwrap().filtrer("Cyberpunk", false).unwrap();
        let armes = noms(&cyber.armes);
        assert!(
            ["Pistolet lourd", "Pistolet intelligent", "Katana"]
                .iter()
                .all(|n| armes.contains(n))
        );
        assert!(!armes.contains("Épée longue")); // médiéval
        assert!(cyber.parcours.len() == 19 && !cyber.implants.is_empty() && cyber.domaines.is_empty());
        let vehicules = noms(&cyber.vehicules);
        assert!(
            ["Char", "AV de corpo", "Drone de combat"]
                .iter()
                .all(|n| vehicules.contains(n))
        );
    }

    #[test]
    fn le_filtre_et_la_magie() {
        let b = charger().unwrap();
        let sans = b.filtrer("Fantasy", false).unwrap();
        let avec = b.filtrer("Fantasy", true).unwrap();
        assert!(!noms(&sans.parcours).contains("Mage") && noms(&avec.parcours).contains("Mage"));
        assert!(sans.domaines.is_empty() && avec.domaines.len() == 6);
        assert!(sans.implants.is_empty()); // pas d'implants hors du Cyberpunk
        let vehicules: Vec<&str> = avec.vehicules.iter().map(|v| texte(v, "nom")).collect();
        assert_eq!(vehicules, ["Cheval"]);
    }

    #[test]
    fn un_genre_inconnu() {
        let erreur = charger().unwrap().filtrer("Western", false).unwrap_err();
        assert!(erreur.0.starts_with("Genre inconnu : « Western »."));
    }

    #[test]
    fn les_parcours_sont_verifies() {
        let erreurs = erreurs_avec(|b| {
            let competences = b.parcours[0]["competences"].as_array_mut().unwrap();
            competences.truncate(7);
        });
        assert!(contient(&erreurs, "8 compétences"));

        let erreurs = erreurs_avec(|b| {
            let p = b
                .parcours
                .iter_mut()
                .find(|p| texte(p, "genre") == "Cyberpunk")
                .unwrap();
            p.insert("magie".into(), Value::Bool(true));
        });
        assert!(contient(&erreurs, "genre sans magie"));
    }

    #[test]
    fn l_equipement_de_depart_est_verifie() {
        let solo = |case: &'static str, option: &'static str| {
            move |b: &mut Bibliotheque| {
                let solo = entree(&mut b.parcours, "Solo");
                solo["equipement"][case] = json!([option]);
            }
        };
        assert!(contient(
            &erreurs_avec(solo("armures", "Armure tactique")),
            "plus de 3"
        ));
        assert!(contient(
            &erreurs_avec(solo("implants", "Sandevistan")),
            "gamme standard"
        ));
        assert!(contient(
            &erreurs_avec(solo("armes", "Épée longue")),
            "n'existe pas dans ce genre"
        ));
    }

    #[test]
    fn les_armes_sont_verifiees() {
        let erreurs = erreurs_avec(|b| {
            entree(&mut b.armes, "Pistolet lourd").insert("degats".into(), json!("4d10"));
        });
        assert!(contient(&erreurs, "Pistolet lourd"));
        let erreurs = erreurs_avec(|b| {
            entree(&mut b.armes, "Grenade à fragmentation").insert("degats".into(), json!("6d6"));
        });
        assert!(contient(&erreurs, "hors des bornes"));
    }

    #[test]
    fn les_vehicules_sont_verifies() {
        let erreurs = erreurs_avec(|b| {
            entree(&mut b.vehicules, "Moto sportive").insert("blindage".into(), json!(6));
        });
        assert!(contient(&erreurs, "le blindage va de 0 à 2"));
        let erreurs = erreurs_avec(|b| {
            entree(&mut b.vehicules, "Citadine").insert(
                "armes_montees".into(),
                json!([{"tourelle": "légère", "arme": "Canon de char"}]),
            );
        });
        assert!(contient(&erreurs, "tourelle lourde"));
        let erreurs = erreurs_avec(|b| {
            let monture = json!({"tourelle": "légère", "arme": "Fusil d'assaut"});
            entree(&mut b.vehicules, "Berline")
                .insert("armes_montees".into(), json!([monture.clone(), monture]));
        });
        assert!(contient(&erreurs, "points d'emport"));
    }

    #[test]
    fn les_fabricants_et_leurs_categories() {
        let erreurs = erreurs_avec(|b| {
            let modele = json!({"nom": "Gilet Kiroshi", "type": "armure", "base": "Gilet balistique",
                                "fabricant": "Kiroshi", "qualite": "personnalisé", "modifications": [],
                                "genres": ["Cyberpunk"]});
            b.modeles.push(modele.as_object().unwrap().clone());
        });
        assert!(contient(&erreurs, "ne fabrique pas"));
        let erreurs = erreurs_avec(|b| {
            entree(&mut b.modeles, "Pistolet lourd Arasaka")
                .insert("modifications".into(), json!(["Nouveau calibre"]));
        });
        assert!(contient(&erreurs, "modification d'usine"));
    }

    #[test]
    fn le_plafond_des_modifications() {
        let erreurs = erreurs_avec(|b| {
            let mut bis = b.modification("Viseur holographique").unwrap().clone();
            bis.insert("nom".into(), json!("Viseur bis"));
            b.modifications.push(bis);
            entree(&mut b.modeles, "Fusil de précision Tsunami « Nekomata »").insert(
                "modifications".into(),
                json!(["Pointeur laser", "Viseur holographique", "Viseur bis"]),
            );
        });
        assert!(contient(&erreurs, "plafond"));
    }

    #[test]
    fn les_implants_sont_verifies() {
        let erreurs = erreurs_avec(|b| {
            entree(&mut b.implants, "Optiques Kiroshi").insert("gamme".into(), json!("avancée"));
        });
        assert!(contient(&erreurs, "bonus vaut +5"));
        let erreurs = erreurs_avec(|b| {
            entree(&mut b.implants, "Neuroport").insert("systeme".into(), json!("Rate"));
        });
        assert!(contient(&erreurs, "système inconnu"));
    }

    // --- test_calibres.py (ce qui ne passe ni par l'univers ni par le LLM) ---

    fn horreur() -> Dict {
        let b = charger().unwrap();
        let (magie, composition) = par_defaut(b, "Horreur", "Arkham.");
        b.composer("Horreur", magie, "Arkham", &composition).unwrap()
    }

    #[test]
    fn le_calibre_de_l_epoque() {
        let horreur = horreur();
        for (annee, arme, calibre) in [
            (Some(1925), "Pistolet lourd", ".45 ACP"),
            (Some(1925), "Pistolet-mitrailleur", ".45 ACP"), // la Thompson
            (Some(1925), "Mitrailleuse lourde", ".50 BMG"),
            (Some(1968), "Fusil d'assaut", "5,56 mm"), // le M16
            (Some(1968), "Pistolet lourd", ".44 Magnum"),
            (None, "Pistolet lourd", ".50 AE"), // sans année : le plus récent
            (Some(1925), "Fusil à pompe", "calibre 12"),
        ] {
            assert_eq!(
                calibres_par_epoque(&horreur, annee)[arme],
                calibre,
                "{annee:?} {arme}"
            );
        }
    }

    #[test]
    fn les_armes_sans_calibre() {
        let choisis = calibres_par_epoque(&horreur(), Some(2000));
        assert!(
            !choisis.contains_key("Lance-roquettes")
                && !choisis.contains_key("Couteau")
                && !choisis.contains_key("Grenade à fragmentation")
        );
    }

    #[test]
    fn la_bibliotheque_verifie_les_calibres() {
        let erreurs = erreurs_avec(|b| {
            let lourd = entree(&mut b.armes, "Pistolet lourd");
            lourd["calibres"].as_array_mut().unwrap().reverse();
            entree(&mut b.armes, "Pistolet compact")
                .insert("calibres".into(), json!([{"nom": ".25 ACP", "apparition": 1950}]));
            entree(&mut b.armes, "Revolver lourd")
                .insert("calibres".into(), json!([{"nom": "", "apparition": 1850}]));
        });
        assert!(contient(&erreurs, "Pistolet lourd : les calibres se rangent"));
        assert!(contient(&erreurs, "Pistolet compact (1906) n'a aucun calibre"));
        assert!(contient(&erreurs, "Revolver lourd : chaque calibre a un nom"));
    }

    // --- test_adaptation.py : test_l_epoque_retire_avant_le_llm (sans l'univers) ---

    #[test]
    fn l_epoque_retire_avant_le_llm() {
        let horreur = horreur();
        let r = retraits_par_epoque(&horreur, 1925);
        assert!(
            r["armes"].iter().any(|a| a == "Grenade flash")
                && !r["armes"].iter().any(|a| a == "Pistolet lourd")
        );
        assert!(r["vehicules"].iter().any(|v| v == "Blindé de transport"));
        assert!(!r.get("vehicules").is_some_and(|v| v.iter().any(|x| x == "Char")));
        assert!(retraits_par_epoque(&horreur, 2100).is_empty());
    }

    // --- test_generateur.py : test_la_bibliotheque_verifie_les_reglages ---

    #[test]
    fn la_bibliotheque_verifie_les_reglages() {
        let erreurs = erreurs_avec(|b| {
            b.genres["Cyberpunk"]["reglages"]["curseur"] = json!("épique");
            b.genres["Horreur"]["reglages"]["chocs_banals"] = json!(["PANIQUE"]);
        });
        assert!(contient(&erreurs, "curseur inconnu") && contient(&erreurs, "choc inconnu"));
    }

    // --- test_depart.py et test_economie.py (la partie qui ne relit pas l'univers) ---

    #[test]
    fn neo_tokyo_est_compose_depuis_la_bibliotheque() {
        let fichier: Dict = ressources::lire_univers("cyberpunk.json").unwrap();
        let composition = Composition {
            cadre: fichier["cadre"].as_str().unwrap().to_string(),
            curseur: fichier["curseur"].as_str().unwrap().to_string(),
            monde_impitoyable: fichier["monde_impitoyable"].as_bool().unwrap(),
            chocs_banals: textes(fichier.get("chocs_banals")).map(str::to_string).collect(),
            en_plus: Dict::new(),
        };
        let compose = charger()
            .unwrap()
            .composer("Cyberpunk", false, fichier["nom"].as_str().unwrap(), &composition)
            .unwrap();
        assert_eq!(fichier, compose); // régénérer le fichier si la bibliothèque change
        // l'ordre des clés aussi : le fichier écrit par la 0.3 se relit à l'identique
        assert_eq!(
            serde_json::to_string(&fichier).unwrap(),
            serde_json::to_string(&compose).unwrap()
        );
        assert_eq!(compose["parcours"].as_object().unwrap().len(), 19);
        assert_eq!(
            compose["parcours"]["Netrunner"]
                .as_array()
                .unwrap()
                .last()
                .unwrap(),
            "Esquive"
        );
        assert!(
            compose["descriptions"]["Solo"]
                .as_str()
                .unwrap()
                .starts_with("Mercenaire augmenté")
        );
        assert!(compose.contains_key("implants") && compose.contains_key("vehicules"));
        assert!(!compose.contains_key("domaines"));
        let arasaka = compose["armes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["nom"] == "Pistolet lourd Arasaka")
            .unwrap();
        assert_eq!(arasaka["fabricant"], "Arasaka"); // les modèles de marque sont là
    }

    #[test]
    fn la_magie_suit_le_reglage() {
        let b = charger().unwrap();
        let avec = b
            .composer("Fantasy", true, "Avec", &Composition::default())
            .unwrap();
        let sans = b
            .composer("Fantasy", false, "Sans", &Composition::default())
            .unwrap();
        assert!(avec.contains_key("domaines") && !sans.contains_key("domaines"));
        let parcours = |d: &Dict| d["parcours"].as_object().unwrap().len();
        assert!(parcours(&avec) > parcours(&sans)); // les parcours de lanceurs de sorts disparaissent
        assert!(!avec.contains_key("implants"));
    }

    #[test]
    fn les_rangs_et_la_monnaie_de_la_fantasy() {
        let fantasy = charger()
            .unwrap()
            .composer("Fantasy", true, "Valombre", &Composition::default())
            .unwrap();
        assert_eq!(fantasy["monnaie"], "couronnes");
        assert_eq!(fantasy["rangs"], json!({})); // pas encore de rangs : « établi » par défaut
    }

    // --- Fidélité au Python : empreintes SHA-256 relevées avec la 0.3 ---

    #[test]
    fn le_filtre_donne_le_meme_json_que_la_0_3() {
        let b = charger().unwrap();
        for (genre, magie, attendu) in [
            (
                "Fantasy",
                false,
                "39177aa99d3855cb8c7da44f04c848b77812e7567e3065a60b19db95ce6753b7",
            ),
            (
                "Fantasy",
                true,
                "c1903f30154387576f7a6ae6202b5f1e2429958f394b90159b1e92146bc30ac4",
            ),
            (
                "Dark fantasy",
                false,
                "2971e2ac182074a07a1a6c2e5cb0ddf8f62664043d447e1f2f14d75203bfb4a4",
            ),
            (
                "Dark fantasy",
                true,
                "20b25f86ccaa7460efeccc9cd2682114e155f284df7b5e102ea8ca15f2e63e57",
            ),
            (
                "Horreur",
                false,
                "8626de1ff402a4d0070c6e05dd5a411d8c81a76660d21b924bd6cf1d1bc1c85a",
            ),
            (
                "Horreur",
                true,
                "01b39c4025fbcf80a5a82fac202b99623bb91e93b312fef6ec11fae387ba2108",
            ),
            (
                "Contemporain",
                false,
                "e0d9cae66fc11b7c755e38c2882946d79a1bee52ba44ca5f4ccc033686445b17",
            ),
            (
                "Contemporain",
                true,
                "e0d9cae66fc11b7c755e38c2882946d79a1bee52ba44ca5f4ccc033686445b17",
            ),
            (
                "Militaire",
                false,
                "d433d2bcdad80b82e1eec19407c704b1d2581da2b28a331739a0d46bd4f6e034",
            ),
            (
                "Militaire",
                true,
                "d433d2bcdad80b82e1eec19407c704b1d2581da2b28a331739a0d46bd4f6e034",
            ),
            (
                "Science-fiction",
                false,
                "100abb6385a773444087a765f2798d01a156102970db4130144c34a5452a2275",
            ),
            (
                "Science-fiction",
                true,
                "22847071a58d53d0131ffdd65094c4e195c6d33f9aa4d319851c2a9f5aad3199",
            ),
            (
                "Cyberpunk",
                false,
                "2dccea852e8975a896b435c78b2a21cee17995b106d8cd1b5387216c78450f96",
            ),
            (
                "Cyberpunk",
                true,
                "2dccea852e8975a896b435c78b2a21cee17995b106d8cd1b5387216c78450f96",
            ),
            (
                "Post-apo",
                false,
                "35b4c44546e1663e80db442c8df75cd5fa0de361432cb4140ba0f95a6009442c",
            ),
            (
                "Post-apo",
                true,
                "63b83253127ece067ef2926a9cc2ab6aad70b8efbb7dc78c2f4df0bb9f02a48f",
            ),
        ] {
            let filtre = b.filtrer(genre, magie).unwrap();
            assert_eq!(empreinte(&filtre.vers_json()), attendu, "{genre} {magie}");
        }
    }

    #[test]
    fn la_composition_donne_le_meme_json_que_la_0_3() {
        let b = charger().unwrap();
        for (genre, magie, attendu) in [
            (
                "Fantasy",
                false,
                "d1808dc3bee3027806780d7a8b5a586b59e397736722c669c61a385e15719d62",
            ),
            (
                "Fantasy",
                true,
                "17e75a9b123cae0a343dd93735e38f6770f70b8471380007b2a837a36a4ad897",
            ),
            (
                "Dark fantasy",
                false,
                "e68fc13710157febc69970da4e2aa0ea69887a3b8edf96df5987ad4818ab4357",
            ),
            (
                "Dark fantasy",
                true,
                "be388895b9df3855781efe500d70dad3e55a4a69aa926bafa428c42e5fba34df",
            ),
            (
                "Horreur",
                false,
                "24b8a3f3e935bc72083fd2f959dc070b02f36ca08e5615289e31cb46a69c069c",
            ),
            (
                "Horreur",
                true,
                "6fb916056f8c25ba2a32d7e1b447a183c0c067c404d0a984e2e3f5fed884dea4",
            ),
            (
                "Contemporain",
                false,
                "79a1fb2aa251fa6f9e8d638388160e51ad00fc00be398e0eb2ae3b26f6954dd1",
            ),
            (
                "Contemporain",
                true,
                "2ead8e8de1fc7d07058e405e4c63b2f2e6e2273b032a30638ae4ccba0d79dc62",
            ),
            (
                "Militaire",
                false,
                "6d8b98e3b7f4b3dc016c754a3ce48fcee0abf8b8588161c64fa509d0cdedb61a",
            ),
            (
                "Militaire",
                true,
                "03f139a476471f082ce002b614d512b934d6d0d3a7791f1f90e078a5c92d6de5",
            ),
            (
                "Science-fiction",
                false,
                "5f751e11e582d044d48fd8b4a0bd5dc688881183c44b87e28c050690352df411",
            ),
            (
                "Science-fiction",
                true,
                "0ea2466efcf8d6c83019f8c410ee756c2be35ec7ca855e03830f42db71463676",
            ),
            (
                "Cyberpunk",
                false,
                "4d34ae52e7383c47872e428abffef6c58905a6c493491e4aafa99668ed0a6f97",
            ),
            (
                "Cyberpunk",
                true,
                "c4ad32250e0350a8c09c80f27f73921fd11dbb76a0051a34723ac4d61cf281e8",
            ),
            (
                "Post-apo",
                false,
                "be445fb9e3c54ae8bed6021027c77054a82701419dfd5698660905b36f69789d",
            ),
            (
                "Post-apo",
                true,
                "65b99159f3566cb1670c945d30d174a3cddc8a9b4191e07d6630d22a5ec076ef",
            ),
        ] {
            let (_, composition) = par_defaut(b, genre, "Un cadre.");
            let donnees = b.composer(genre, magie, "Test", &composition).unwrap();
            assert_eq!(empreinte(&donnees), attendu, "{genre} {magie}");
        }
    }

    #[test]
    fn le_tri_par_epoque_donne_le_meme_json_que_la_0_3() {
        const VIDE: &str = "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a"; // {}
        let b = charger().unwrap();
        for (genre, annee, calibres, retraits) in [
            ("Fantasy", None, VIDE, ""),
            (
                "Fantasy",
                Some(-500),
                VIDE,
                "025212fee2073bd80e519c710adc6eb625617abc67c58a41936a867df9979a03",
            ),
            ("Fantasy", Some(1500), VIDE, VIDE),
            ("Fantasy", Some(2300), VIDE, VIDE),
            (
                "Dark fantasy",
                Some(-500),
                VIDE,
                "025212fee2073bd80e519c710adc6eb625617abc67c58a41936a867df9979a03",
            ),
            ("Dark fantasy", Some(1925), VIDE, VIDE),
            (
                "Horreur",
                None,
                "e6f405b5f02047a23596d6138b91e3fe37fad675cba83c9b6bf78605110e2631",
                "",
            ),
            (
                "Horreur",
                Some(-500),
                VIDE,
                "4b9edfec7053cf377d58d4e09e1d2b5b0971119a16aaa7a159780ea99343b2e8",
            ),
            (
                "Horreur",
                Some(1500),
                VIDE,
                "829d9cd84d9dcd8ac760a35af2169531e1057ead2fe42c88f4efd57a8f632bac",
            ),
            (
                "Horreur",
                Some(1850),
                "c782ece93280a369bfdb6a9ee301f740e11cf32036e2b27a041926ef25acca25",
                "c0f612fd4c3c806e3edbc83a425f1988b880b1492caaa5db273be988ce0cc78c",
            ),
            (
                "Horreur",
                Some(1925),
                "da72f024c47a3453b1712af5a6cf363fcb327991c4df26044ba32ff114a8da8d",
                "66759b09a92b67789f3a07fb2f2e4e471bd746951cfe0feb36ba3092da99ca6c",
            ),
            (
                "Horreur",
                Some(1968),
                "217f919af71aff0eb5184d20431487f600e9d36dd0f9753b8b36afcf98f69936",
                "f709676325253312e58e7e4bc2fc897b1d235dec5e648454aa3cb728f4620cdd",
            ),
            (
                "Horreur",
                Some(2000),
                "23a99aa44d97767eb956e24e05b9e438f2a83d55ee380f75533553180eb61fd5",
                "4340e4b6d1bc437a7875a6dedb7ef88e21c158452f302f48e25dc01ef1ef9d26",
            ),
            (
                "Horreur",
                Some(2091),
                "e6f405b5f02047a23596d6138b91e3fe37fad675cba83c9b6bf78605110e2631",
                VIDE,
            ),
            (
                "Contemporain",
                Some(-500),
                VIDE,
                "82100f87ad2f1f9bb354b1a80e80677c391a72d640d7b30fb8e1d8c342b8d8b8",
            ),
            (
                "Contemporain",
                Some(1500),
                VIDE,
                "5d5333e05aef6b3e397f06cc90deb33b02f539c92a8ad9d417911f34b9803476",
            ),
            (
                "Contemporain",
                Some(1850),
                "c782ece93280a369bfdb6a9ee301f740e11cf32036e2b27a041926ef25acca25",
                "eba9ad7b68780ca819e4a02cbdcd058bcbfcf765b9e29174200c312b5b707a04",
            ),
            (
                "Contemporain",
                Some(1925),
                "da72f024c47a3453b1712af5a6cf363fcb327991c4df26044ba32ff114a8da8d",
                "79b6815c3b50da5266c81374888f25240017c278d3e634d3924a4c207c33a4e5",
            ),
            (
                "Contemporain",
                Some(1968),
                "217f919af71aff0eb5184d20431487f600e9d36dd0f9753b8b36afcf98f69936",
                "47b2936c82f33d23a63f6a35a04d50c83668b1035530fd5dbfe0351e4c5367c7",
            ),
            (
                "Contemporain",
                Some(2000),
                "23a99aa44d97767eb956e24e05b9e438f2a83d55ee380f75533553180eb61fd5",
                "ad2dbe056ec56aed250840c9a6c89ea1792044e18b4f2f9152b0d7a98f410148",
            ),
            (
                "Militaire",
                None,
                "e6f405b5f02047a23596d6138b91e3fe37fad675cba83c9b6bf78605110e2631",
                "",
            ),
            (
                "Militaire",
                Some(-500),
                VIDE,
                "c8290efb0ca5238452f1eec0117c7bcc31c279a0ef0d6977de7bc20a4cee619f",
            ),
            (
                "Militaire",
                Some(1500),
                VIDE,
                "9c7296049658642189912d58e4eed9221a44c6073de72d21c66fcd4167ed517b",
            ),
            (
                "Militaire",
                Some(1850),
                "c782ece93280a369bfdb6a9ee301f740e11cf32036e2b27a041926ef25acca25",
                "a6ee18b81b0ade5c2deabbdf28362826b6815ae53f2075352df4b72ee5ae7a58",
            ),
            (
                "Militaire",
                Some(1925),
                "da72f024c47a3453b1712af5a6cf363fcb327991c4df26044ba32ff114a8da8d",
                "03cd47c9205d0ac8d85a4947c1ae0f37520a7f6f9ee17b891e99dc89a90e6252",
            ),
            (
                "Militaire",
                Some(1968),
                "217f919af71aff0eb5184d20431487f600e9d36dd0f9753b8b36afcf98f69936",
                "806ab354137f34439292771b5e807e4d0c85c713c6c8f9f1cbe92b1e9699b32c",
            ),
            (
                "Militaire",
                Some(2000),
                "23a99aa44d97767eb956e24e05b9e438f2a83d55ee380f75533553180eb61fd5",
                "fa0ef2b0dfdead2d99bfd51c194cf4b228c3a5887a518d826c91fa32d616e14c",
            ),
            (
                "Science-fiction",
                None,
                "b922fac047f3a95e1783acad9f9f2268baccf5821040f52d4049ac8311599c29",
                "",
            ),
            (
                "Science-fiction",
                Some(1850),
                VIDE,
                "9f8a4ed2f6ef6b8f0cb78e8e9a1c0935ada99254c35ee7f0de76f5baadfa5534",
            ),
            (
                "Science-fiction",
                Some(1925),
                "363f9d22765dd44e6bea7e2ef5a7e7050a812c5200faaf984994dfc89874de7e",
                "4ead1dd0f1b1dac5a280b31e8b71cfb1250502baae6a69ca91824308d3d0ebe1",
            ),
            (
                "Science-fiction",
                Some(2000),
                "363f9d22765dd44e6bea7e2ef5a7e7050a812c5200faaf984994dfc89874de7e",
                "cc69eb26457d4e07adc4f6891b6fb6afd6bc740ca880016f020257ae07366010",
            ),
            (
                "Science-fiction",
                Some(2091),
                "b922fac047f3a95e1783acad9f9f2268baccf5821040f52d4049ac8311599c29",
                VIDE,
            ),
            (
                "Cyberpunk",
                None,
                "8f40aead21626792668fb21d09c0b0bff466ce82e8722594a6aa7abf2f053acd",
                "",
            ),
            (
                "Cyberpunk",
                Some(-500),
                VIDE,
                "4302116f10f68e343968dafae51dbdc73db9d8a1545183c475a1317819413301",
            ),
            (
                "Cyberpunk",
                Some(1500),
                VIDE,
                "26e631b48521b60bc2b0bd000243ec89451d91c5e2ece3f3b487f44c95de0f1e",
            ),
            (
                "Cyberpunk",
                Some(1850),
                "c782ece93280a369bfdb6a9ee301f740e11cf32036e2b27a041926ef25acca25",
                "3319d9ea7cbb27c7381a6a5eaaaa402ad000e8d370af1befbe17b3e2315eb29f",
            ),
            (
                "Cyberpunk",
                Some(1925),
                "7e784ebc32d8211ba98a80e0086543615b3ba7b326f762f05b186fbb7a224960",
                "d15578151edf80ec501c1d554a9b0d798253b6b6de5230045850e3aecf7be79b",
            ),
            (
                "Cyberpunk",
                Some(1968),
                "3693dd737bde5736b7fb9a8d1eab874298a7be4de8c2112f3458ea52710ec7f9",
                "ec3643cc5fc0ba214f9ec4841b153ba561baf74e4e4860b8f0c9b30f4fe3af27",
            ),
            (
                "Cyberpunk",
                Some(2000),
                "48c87ca00d563d1b2fe0ef8d891312a68f0c4abbd44ea571cf0c7a8e94f12d3f",
                "ee87c07518a7f6083f240e97cef3606228407f88915b80b52c1d8d519ff828c4",
            ),
            (
                "Cyberpunk",
                Some(2300),
                "8f40aead21626792668fb21d09c0b0bff466ce82e8722594a6aa7abf2f053acd",
                VIDE,
            ),
            (
                "Post-apo",
                None,
                "e6f405b5f02047a23596d6138b91e3fe37fad675cba83c9b6bf78605110e2631",
                "",
            ),
            (
                "Post-apo",
                Some(1925),
                "da72f024c47a3453b1712af5a6cf363fcb327991c4df26044ba32ff114a8da8d",
                "66759b09a92b67789f3a07fb2f2e4e471bd746951cfe0feb36ba3092da99ca6c",
            ),
            (
                "Post-apo",
                Some(2091),
                "e6f405b5f02047a23596d6138b91e3fe37fad675cba83c9b6bf78605110e2631",
                VIDE,
            ),
        ] {
            let (magie, composition) = par_defaut(b, genre, "Un cadre.");
            let donnees = b.composer(genre, magie, "Test", &composition).unwrap();
            assert_eq!(
                empreinte(&calibres_par_epoque(&donnees, annee)),
                calibres,
                "{genre} {annee:?}"
            );
            if let Some(annee) = annee {
                assert_eq!(
                    empreinte(&retraits_par_epoque(&donnees, annee)),
                    retraits,
                    "{genre} {annee}"
                );
            }
        }
    }

    #[test]
    fn les_objets_en_plus_s_ajoutent_aux_listes_comme_en_0_3() {
        let b = charger().unwrap();
        let mut en_plus = Dict::new();
        en_plus.insert("armes".into(), json!([{"nom": "Arme bis"}]));
        en_plus.insert("nouveautes".into(), json!([1, 2]));
        let composition = Composition {
            en_plus,
            ..Composition::default()
        };
        let donnees = b.composer("Cyberpunk", false, "Osaka", &composition).unwrap();
        assert_eq!(
            empreinte(&donnees),
            "1a3f1df4dcb062eecaca47a80a45145db3062ebd5b39a2e4dbac43644ed78c23"
        );
    }

    /// Toutes les fautes des tests ci-dessus, et quelques autres, d'un coup : la liste complète des erreurs, dans
    /// son ordre, relevée avec la 0.3.
    #[test]
    fn les_erreurs_sont_celles_de_la_0_3() {
        let erreurs = erreurs_avec(|bi| {
            let competences = bi.parcours[0]["competences"].as_array_mut().unwrap();
            competences.truncate(7);
            let cyber = bi
                .parcours
                .iter_mut()
                .find(|p| texte(p, "genre") == "Cyberpunk")
                .unwrap();
            cyber.insert("magie".into(), json!(true));
            let solo = entree(&mut bi.parcours, "Solo");
            solo["equipement"]["armures"] = json!(["Armure tactique"]);
            solo["equipement"]["implants"] = json!(["Sandevistan"]);
            solo["equipement"]["armes"] = json!(["Épée longue", "Sabre d'or"]);
            solo.insert("rang".into(), json!("riche"));
            entree(&mut bi.armes, "Pistolet lourd").insert("degats".into(), json!("4d10"));
            entree(&mut bi.armes, "Grenade à fragmentation").insert("degats".into(), json!("6d6"));
            entree(&mut bi.vehicules, "Moto sportive").insert("blindage".into(), json!(6));
            entree(&mut bi.vehicules, "Citadine").insert(
                "armes_montees".into(),
                json!([{"tourelle": "légère", "arme": "Canon de char"}]),
            );
            let monture = json!({"tourelle": "légère", "arme": "Fusil d'assaut"});
            entree(&mut bi.vehicules, "Berline")
                .insert("armes_montees".into(), json!([monture.clone(), monture]));
            let gilet = json!({"nom": "Gilet Kiroshi", "type": "armure", "base": "Gilet balistique",
                               "fabricant": "Kiroshi", "qualite": "personnalisé", "modifications": [],
                               "genres": ["Cyberpunk"]});
            bi.modeles.push(gilet.as_object().unwrap().clone());
            entree(&mut bi.modeles, "Pistolet lourd Arasaka")
                .insert("modifications".into(), json!(["Nouveau calibre"]));
            let mut bis = bi.modification("Viseur holographique").unwrap().clone();
            bis.insert("nom".into(), json!("Viseur bis"));
            bi.modifications.push(bis);
            entree(&mut bi.modeles, "Fusil de précision Tsunami « Nekomata »").insert(
                "modifications".into(),
                json!(["Pointeur laser", "Viseur holographique", "Viseur bis"]),
            );
            entree(&mut bi.implants, "Optiques Kiroshi").insert("gamme".into(), json!("avancée"));
            entree(&mut bi.implants, "Neuroport").insert("systeme".into(), json!("Rate"));
            entree(&mut bi.armes, "Pistolet lourd")["calibres"]
                .as_array_mut()
                .unwrap()
                .reverse();
            entree(&mut bi.armes, "Pistolet compact")
                .insert("calibres".into(), json!([{"nom": ".25 ACP", "apparition": 1950}]));
            entree(&mut bi.armes, "Revolver lourd")
                .insert("calibres".into(), json!([{"nom": "", "apparition": 1850}]));
            bi.genres["Cyberpunk"]["reglages"]["curseur"] = json!("épique");
            bi.genres["Horreur"]["reglages"]["chocs_banals"] = json!(["PANIQUE"]);
            bi.armes[0].insert("genres".into(), json!(["Western", "l'Ouest"]));
            for modele in [
                json!({"nom": "Modèle d'or", "type": "arme", "base": "Pistolet d'or", "qualite": "unique",
                       "modifications": [], "genres": ["Cyberpunk"]}),
                json!({"nom": "Modèle flou", "type": "char", "base": "X", "qualite": "unique",
                       "modifications": [], "genres": ["Cyberpunk"]}),
            ] {
                bi.modeles.push(modele.as_object().unwrap().clone());
            }
            let bizarre = json!({"nom": "Mod bizarre", "pour": "armures", "effet": "précision", "valeur": 3,
                                 "genres": ["tous"]});
            bi.modifications.push(bizarre.as_object().unwrap().clone());
            bi.fabricants[0].insert("reputation".into(), json!(""));
            entree(&mut bi.vehicules, "Char").insert("apparition".into(), json!(1900));
        });
        let attendu = [
            "Poing américain : genre inconnu ['Western', \"l'Ouest\"].",
            "Horreur : choc inconnu « PANIQUE ».",
            "Cyberpunk : curseur inconnu « épique ».",
            "Pistolet lourd : Les dégâts vont de 1d4 à 2d6+2 (moyenne de 2.5 à 9, 14 au plus), pas 4d10.",
            "Pistolet lourd : Au-delà de 1d10, une arme se tient à deux mains : 4d10 sans « deux mains ».",
            "Grenade à fragmentation : Dégâts 6d6 hors des bornes d'une arme de zone.",
            "Mod bizarre : l'effet « précision » ne va pas sur des armures.",
            "Mod bizarre : une modification de précision vaut 5.",
            "Arasaka : il lui faut une réputation.",
            "Neuroport : système inconnu « Rate ».",
            "Optiques Kiroshi : en gamme avancée, le bonus vaut +5.",
            "Moto sportive : En gabarit léger, le blindage va de 0 à 2.",
            "Citadine : « Canon de char » demande une tourelle lourde.",
            "Citadine : « Canon de char » manque en Contemporain, Horreur, Post-apo.",
            "Berline : 2 armes montées, pour 1 points d'emport au plus.",
            "Pistolet lourd Arasaka : il manque la modification d'usine « Rechargeur rapide ».",
            "Pistolet lourd Arasaka : Les dégâts vont de 1d4 à 2d6+2 (moyenne de 2.5 à 9, 14 au plus), pas 4d10.",
            "Pistolet lourd Arasaka : Au-delà de 1d10, une arme se tient à deux mains : 4d10 sans « deux mains ».",
            "Fusil de précision Tsunami « Nekomata » : Plafond : +10 au jet au plus.",
            "Fusil de précision Tsunami « Nekomata » : les modifications dépassent le plafond (7.5).",
            "Gilet Kiroshi : Kiroshi ne fabrique pas de armures.",
            "Modèle d'or : \"Introuvable dans la bibliothèque : arme « Pistolet d'or ».\"",
            "Modèle flou : 'char'",
            "Solo (Cyberpunk) : rang de revenu inconnu « riche » (précaire, établi, aisé).",
            "Solo (Cyberpunk) : 8 compétences distinctes attendues.",
            "Solo (Cyberpunk) : un parcours de magie contient la Magie.",
            "Solo (Cyberpunk) : parcours de magie dans un genre sans magie.",
            "Solo (Cyberpunk) : « Épée longue » n'existe pas dans ce genre.",
            "Solo (Cyberpunk) : \"Introuvable dans la bibliothèque : arme « Sabre d'or ».\"",
            "Solo (Cyberpunk) : « Armure tactique » protège plus de 3 : interdit à la création.",
            "Solo (Cyberpunk) : « Sandevistan » n'est pas de gamme standard.",
            "Pistolet compact (1906) n'a aucun calibre à son apparition.",
            "Pistolet lourd : les calibres se rangent du plus ancien au plus récent.",
            "Pistolet lourd (1911) n'a aucun calibre à son apparition.",
            "Revolver lourd : chaque calibre a un nom et une année.",
            "Berline (1910) porte « Fusil d'assaut », plus récent (1944).",
            "Berline (1910) porte « Fusil d'assaut », plus récent (1944).",
            "Char (1900) porte « Canon de char », plus récent (1916).",
            "Char (1900) porte « Mitrailleuse légère », plus récent (1914).",
        ];
        assert_eq!(erreurs, attendu);
    }

    // --- Les aides qui reproduisent Python ---

    #[test]
    fn les_messages_reprennent_le_repr_de_python() {
        assert_eq!(repr_texte("Arme « X »."), "'Arme « X ».'");
        assert_eq!(repr_texte("l'arme"), "\"l'arme\"");
        assert_eq!(repr_texte("l'\"arme\""), "'l\\'\"arme\"'");
        assert_eq!(repr_liste(&[&json!("Western"), &json!(3)]), "['Western', 3]");
        let erreurs = erreurs_avec(|b| {
            b.armes[0].insert("genres".into(), json!(["Western"]));
            entree(&mut b.modeles, "Pistolet lourd Arasaka").insert("base".into(), json!("Pistolet d'or"));
        });
        assert!(contient(&erreurs, "genre inconnu ['Western']."));
        assert!(contient(
            &erreurs,
            "Pistolet lourd Arasaka : \"Introuvable dans la bibliothèque : arme « Pistolet d'or ».\""
        ));
    }

    #[test]
    fn la_bibliotheque_reste_en_memoire() {
        assert!(std::ptr::eq(charger().unwrap(), charger().unwrap()));
        assert!(charger().unwrap().arme("Sabre laser du futur").is_err());
        assert_eq!(
            categorie_implant(charger().unwrap().implant("Neuroport").unwrap()),
            "implants neuro"
        );
    }
}
