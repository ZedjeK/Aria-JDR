//! Le banc du générateur : le LLM adapte-t-il un univers comme il faut, et avec quel budget de réflexion ?
//!
//! Cinq cadres de référence, joués deux fois chacun. Pour chaque essai, le code vérifie ce qu'il sait juger :
//! - l'univers adapté est valide pour le moteur ;
//! - les objets qui n'existent pas dans le cadre ont été retirés, sous quelque nom que ce soit ;
//! - les nouveaux noms ne sont ni anglais, ni anachroniques, ni fautifs (pas de lettre triplée) ;
//! - l'univers a de 15 à 30 parcours, garde ceux qu'il doit garder, et en a gagné au moins un ;
//! - un cadre déjà proche de la bibliothèque ne bouge presque pas.
//!
//! On garde le plus petit budget de réflexion qui réussit au moins 9 essais sur 10 : il va dans le profil du MJ
//! (`budget_generateur`). Le jeu s'en sert pour créer les campagnes (REGLES.md 1.3).

use std::collections::{BTreeSet, HashSet};
use std::io;
use std::path::Path;
use std::time::Instant;

use serde::Serialize;
use serde_json::Value;
use thiserror::Error;

use crate::bibliotheque::Bibliotheque;
use crate::campagne::{Horodatage, ecrire_texte, lire_texte};
use crate::generateur::{
    self, Adaptation, ErreurGenerateur, PARCOURS_MAX, PARCOURS_MIN, appliquer, tous_les_noms,
};
use crate::llm::Discuter;
use crate::personnage::Dict;
use crate::univers::Univers;

pub const BUDGETS: [u32; 3] = [128, 256, 512];
pub const REPETITIONS: usize = 2;
pub const SEUIL: f64 = 0.9;
/// Le détail des essais, dans le dossier des données.
pub const DETAIL: &str = "banc_generateur.json";
/// Le profil du MJ (`banc.PROFIL`), dans le dossier des données.
pub const PROFIL: &str = "profil_mj.json";

/// Des mots anglais qu'un nom français n'a pas à porter (en mots entiers : « veste » n'est pas « vest »). « Gun »
/// seul n'y est pas : il vit dans de vrais noms d'armes (le M3 « Grease Gun » du Mékong). Tout mot qui commence par
/// « smuggl » l'est aussi.
pub const ANGLAIS: [&str; 18] = [
    "saw",
    "flamethrower",
    "shotgun",
    "rifle",
    "knife",
    "armor",
    "armour",
    "truck",
    "helmet",
    "vest",
    "blade",
    "launcher",
    "machine",
    "bike",
    "sword",
    "axe",
    "bow",
    "smuggl",
];

/// Un caractère de mot (`\w` des expressions régulières de Python).
fn de_mot(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Le nom contient-il un mot anglais (le motif `ANGLAIS` de la 0.3, sans tenir compte de la casse) ?
pub fn anglais(nom: &str) -> bool {
    nom.split(|c: char| !de_mot(c))
        .filter(|mot| !mot.is_empty())
        .map(str::to_lowercase)
        .any(|mot| mot.starts_with("smuggl") || ANGLAIS.iter().any(|a| *a != "smuggl" && mot == *a))
}

/// Une lettre triplée (« Camionnettte ») : le motif `(\w)\1\1` de la 0.3, sans tenir compte de la casse.
pub fn triple(nom: &str) -> bool {
    let lettres: Vec<String> = nom.chars().map(|c| c.to_lowercase().collect()).collect();
    let mots: Vec<bool> = nom.chars().map(de_mot).collect();
    lettres
        .windows(3)
        .zip(mots.windows(3))
        .any(|(l, m)| m.first() == Some(&true) && l.first() == l.get(1) && l.get(1) == l.get(2))
}

/// Un cadre de référence et ce qu'on attend du générateur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cadre {
    pub nom_court: &'static str,
    pub genre: &'static str,
    pub nom: &'static str,
    pub cadre: &'static str,
    /// Les parcours qui doivent rester.
    pub gardes: &'static [&'static str],
    /// Des objets de la bibliothèque qui ne doivent pas rester, sous aucun nom.
    pub interdits: &'static [&'static str],
    /// Des noms anachroniques pour ce cadre.
    pub mots_interdits: &'static [&'static str],
    /// Retraits et renommages d'objets par le LLM, au plus.
    pub changements_max: Option<usize>,
    /// Donnée par le joueur ; sans elle, le LLM la déduit du cadre.
    pub annee: Option<i64>,
}

impl Cadre {
    /// Les parcours gardés, triés.
    pub fn gardes(&self) -> BTreeSet<String> {
        self.gardes.iter().map(|g| g.to_string()).collect()
    }
}

pub const ANNEES_20: &[&str] = &[
    "sten",
    "uzi",
    "glock",
    "kalach",
    "ak-47",
    "m16",
    "beretta 92",
    "mp5",
];

pub const CADRES: [Cadre; 5] = [
    Cadre {
        nom_court: "osaka",
        genre: "Cyberpunk",
        nom: "Osaka 2091",
        cadre: "Osaka en 2091, sous une pluie acide permanente.",
        gardes: &["Netrunner"],
        interdits: &[],
        mots_interdits: &[],
        changements_max: Some(6),
        annee: Some(2091),
    },
    Cadre {
        nom_court: "arkham",
        genre: "Horreur",
        nom: "Arkham 1925",
        cadre: "Arkham, Massachusetts, en 1925 : la Prohibition, l'université Miskatonic et des disparitions \
                inexpliquées.",
        gardes: &[],
        interdits: &[
            "Fusil d'assaut",
            "Lance-roquettes",
            "Minigun",
            "Grenade flash",
            "Scooter électrique",
            "Jet-ski",
            "Blindé de transport",
            "Armure tactique",
        ],
        mots_interdits: ANNEES_20,
        changements_max: None,
        annee: Some(1925),
    },
    Cadre {
        nom_court: "mekong",
        genre: "Militaire",
        nom: "Mékong 1968",
        cadre: "Le delta du Mékong en 1968 : rizières, patrouilles fluviales et embuscades dans la jungle.",
        gardes: &[],
        interdits: &[
            "Scooter électrique",
            "Jet-ski",
            "AV d'assaut",
            "Drone de reconnaissance",
            "Drone de combat",
            "Drone kamikaze",
            "Charge IEM lourde",
            "Charge de drone kamikaze",
            "Grenade flash",
        ],
        mots_interdits: &["glock", "mp5", "famas", "drone"],
        changements_max: None,
        annee: Some(1968),
    },
    Cadre {
        nom_court: "valombre",
        genre: "Fantasy",
        nom: "Les Marches de Valombre",
        cadre: "Un royaume médiéval de forêts et de forteresses, où la magie est rare et crainte.",
        gardes: &[],
        interdits: &[],
        mots_interdits: &[],
        changements_max: Some(3),
        annee: Some(1300),
    },
    Cadre {
        nom_court: "lyon",
        genre: "Post-apo",
        nom: "Lyon 2061",
        cadre: "Lyon en 2061, vingt ans après l'effondrement : des quartiers barricadés, des convois et des pillards.",
        gardes: &[],
        interdits: &[],
        mots_interdits: &[],
        changements_max: None,
        annee: None,
    },
];

/// Un essai : un cadre joué avec un budget, et ce que le code en a jugé. Le JSON est celui de la 0.3 (`vars(e)`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Essai {
    pub cadre: String,
    pub budget: u32,
    pub reussi: bool,
    pub raisons: Vec<String>,
    /// En secondes.
    pub duree: f64,
    /// Ce que le LLM a fait : année, retraits, renommages, parcours, refus.
    pub resume: Dict,
}

impl Essai {
    /// Un essai sans raison, ni durée, ni résumé.
    pub fn new(cadre: &str, budget: u32, reussi: bool) -> Self {
        Self {
            cadre: cadre.to_string(),
            budget,
            reussi,
            raisons: Vec::new(),
            duree: 0.0,
            resume: Dict::new(),
        }
    }
}

fn nouveaux_noms(a: &Adaptation) -> Vec<String> {
    let mut noms: Vec<String> = a.renommages.values().flat_map(|r| r.values().cloned()).collect();
    noms.extend(a.parcours_renommes.values().cloned());
    noms.extend(a.parcours_ajoutes.iter().map(nom_de_parcours));
    noms
}

fn nom_de_parcours(parcours: &Dict) -> String {
    generateur::texte_python(parcours.get("nom"))
}

/// Ce qui ne va pas dans l'adaptation (vide si l'essai est réussi).
pub fn verifier(cadre: &Cadre, donnees: &Dict, a: &Adaptation) -> Vec<String> {
    let mut raisons = Vec::new();
    let d = appliquer(donnees, a);
    let univers = match Univers::depuis_json(&Value::Object(d.clone()), false) {
        Ok(univers) => univers,
        Err(erreur) => {
            return erreur
                .erreurs
                .iter()
                .take(3)
                .map(|e| format!("univers adapté invalide : {e}"))
                .collect();
        }
    };
    let restants: HashSet<String> = tous_les_noms(&d)
        .into_iter()
        .map(|n| univers.origines.get(&n).cloned().unwrap_or(n))
        .collect();
    raisons.extend(
        cadre
            .interdits
            .iter()
            .filter(|x| restants.contains(**x))
            .map(|x| format!("« {x} » est resté")),
    );
    for nom in nouveaux_noms(a) {
        if anglais(&nom) {
            raisons.push(format!("nom anglais : « {nom} »"));
        }
        if triple(&nom) {
            raisons.push(format!("faute : « {nom} »"));
        }
        let minuscules = nom.to_lowercase();
        if cadre.mots_interdits.iter().any(|m| minuscules.contains(m)) {
            raisons.push(format!("nom anachronique : « {nom} »"));
        }
    }
    let parcours = univers.parcours.len();
    if !(PARCOURS_MIN..=PARCOURS_MAX).contains(&parcours) {
        raisons.push(format!(
            "{parcours} parcours, au lieu de {PARCOURS_MIN} à {PARCOURS_MAX}"
        ));
    }
    raisons.extend(
        cadre
            .gardes()
            .into_iter()
            .filter(|g| !univers.parcours.contains_key(univers.nom_local(g)))
            .map(|g| format!("parcours gardé perdu : {g}")),
    );
    if a.parcours_ajoutes.is_empty() {
        raisons.push("aucun parcours propre au cadre".to_string());
    }
    let changements: usize = a.retraits.values().map(Vec::len).sum::<usize>()
        + a.renommages.values().map(|r| r.len()).sum::<usize>();
    if let Some(maximum) = cadre.changements_max
        && changements > maximum
    {
        raisons.push(format!(
            "{changements} objets retirés ou renommés pour un cadre proche de la bibliothèque ({maximum} au plus)"
        ));
    }
    raisons
}

fn en_json<T: Serialize>(valeur: &T) -> Value {
    serde_json::to_value(valeur).unwrap_or(Value::Null)
}

/// Ce que le LLM a fait, pour le détail des essais.
fn resume(a: &Adaptation) -> Dict {
    let mut r = Dict::new();
    r.insert("annee".into(), en_json(&a.annee));
    r.insert("retraits_epoque".into(), en_json(&a.retraits_epoque));
    r.insert("retraits".into(), en_json(&a.retraits));
    r.insert("renommages".into(), en_json(&a.renommages));
    r.insert("parcours_retires".into(), en_json(&a.parcours_retires));
    r.insert("parcours_renommes".into(), en_json(&a.parcours_renommes));
    let ajoutes: Vec<String> = a.parcours_ajoutes.iter().map(nom_de_parcours).collect();
    r.insert("parcours_ajoutes".into(), en_json(&ajoutes));
    r.insert("refus".into(), en_json(&a.refus));
    r
}

/// Un essai : l'univers du cadre généré, adapté par le LLM avec ce budget, puis vérifié. Un serveur qui ne répond
/// pas fait un essai raté ; les autres erreurs du générateur arrêtent le banc.
pub fn jouer(
    serveur: &dyn Discuter,
    bibliotheque: &Bibliotheque,
    cadre: &Cadre,
    budget: u32,
) -> Result<Essai, ErreurGenerateur> {
    let choix = generateur::choix_par_defaut(bibliotheque, cadre.genre, cadre.nom, cadre.cadre, cadre.annee)?;
    let donnees = generateur::generer(bibliotheque, &choix)?;
    let debut = Instant::now();
    let a = match generateur::adapter(serveur, &donnees, &choix, Some(budget), &cadre.gardes()) {
        Ok(a) => a,
        Err(ErreurGenerateur::Llm(erreur)) => {
            return Ok(Essai {
                raisons: vec![format!("le serveur n'a pas répondu : {erreur}")],
                duree: debut.elapsed().as_secs_f64(),
                ..Essai::new(cadre.nom_court, budget, false)
            });
        }
        Err(autre) => return Err(autre),
    };
    let raisons = verifier(cadre, &donnees, &a);
    Ok(Essai {
        reussi: raisons.is_empty(),
        raisons,
        duree: (debut.elapsed().as_secs_f64() * 10.0).round() / 10.0,
        resume: resume(&a),
        ..Essai::new(cadre.nom_court, budget, false)
    })
}

/// Le plus petit budget qui réussit au moins 90 % des essais (`None` si aucun), et tous les essais joués. Chaque
/// ligne du compte rendu va à `afficher` dès qu'elle est prête.
pub fn qualifier(
    serveur: &dyn Discuter,
    budgets: &[u32],
    cadres: &[Cadre],
    repetitions: usize,
    afficher: &mut dyn FnMut(&str),
    bibliotheque: &Bibliotheque,
) -> Result<(Option<u32>, Vec<Essai>), ErreurGenerateur> {
    let mut tous = Vec::new();
    for &budget in budgets {
        afficher(&format!(" budget de réflexion {budget} :"));
        let mut essais = Vec::new();
        for cadre in cadres {
            for _ in 0..repetitions {
                let essai = jouer(serveur, bibliotheque, cadre, budget)?;
                let suite = if essai.reussi {
                    String::new()
                } else {
                    format!("  {}", essai.raisons.join(" ; "))
                };
                afficher(&format!(
                    "  {} {:<10} {:6.1} s{suite}",
                    if essai.reussi { '✓' } else { '✗' },
                    cadre.nom_court,
                    essai.duree
                ));
                essais.push(essai);
            }
        }
        let reussis = essais.iter().filter(|e| e.reussi).count();
        let taux = reussis as f64 / essais.len() as f64;
        let duree = essais.iter().map(|e| e.duree).sum::<f64>() / essais.len() as f64;
        afficher(&format!(
            " → {} : {reussis}/{}, {duree:.0} s par univers",
            if taux >= SEUIL { "QUALIFIÉ" } else { "raté" },
            essais.len()
        ));
        let qualifie = taux >= SEUIL;
        tous.extend(essais);
        if qualifie {
            return Ok((Some(budget), tous));
        }
    }
    Ok((None, tous))
}

/// Ce qui empêche d'enregistrer le résultat du banc.
#[derive(Debug, Error)]
pub enum ErreurEnregistrement {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("Profil du MJ illisible : {0}")]
    Profil(String),
}

/// Une date comme `datetime.isoformat(timespec="seconds")` : « 2026-12-05T10:11:12 ».
pub fn date_iso(quand: &Horodatage) -> String {
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        quand.annee, quand.mois, quand.jour, quand.heure, quand.minute, quand.seconde
    )
}

/// Le budget retenu rejoint le profil du MJ (`profil_mj.json` du dossier des données), avec la date `quand` (l'heure
/// locale, que l'appelant connaît) ; le détail des essais va à côté (`banc_generateur.json`).
pub fn enregistrer(
    dossier: &Path,
    budget: Option<u32>,
    essais: &[Essai],
    quand: &Horodatage,
) -> Result<(), ErreurEnregistrement> {
    let detail =
        serde_json::to_string_pretty(essais).map_err(|e| ErreurEnregistrement::Profil(e.to_string()))?;
    ecrire_texte(&dossier.join(DETAIL), &detail)?;
    let chemin = dossier.join(PROFIL);
    let mut profil: Value = serde_json::from_str(&lire_texte(&chemin)?)
        .map_err(|e| ErreurEnregistrement::Profil(e.to_string()))?;
    let Some(champs) = profil.as_object_mut() else {
        return Err(ErreurEnregistrement::Profil(
            "ce n'est pas un objet JSON".to_string(),
        ));
    };
    champs.insert("budget_generateur".into(), en_json(&budget));
    champs.insert("date_generateur".into(), Value::from(date_iso(quand)));
    let texte =
        serde_json::to_string_pretty(&profil).map_err(|e| ErreurEnregistrement::Profil(e.to_string()))?;
    ecrire_texte(&chemin, &texte)?;
    Ok(())
}

/// Le budget du générateur, ou celui du MJ tant que le banc du générateur n'a pas tourné (ou n'a rien retenu).
pub fn budget_generateur(profil: &Value) -> Option<u32> {
    let entier = |v: Option<&Value>| v.and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
    entier(profil.get("budget_generateur"))
        .filter(|&b| b != 0)
        .or_else(|| entier(profil.get("budget_reflexion")))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use serde_json::json;

    use super::*;
    use crate::bibliotheque;
    use crate::campagne::essai::DossierTemporaire;
    use crate::generateur::{choix_par_defaut, generer, valider_parcours};
    use crate::llm::{ErreurLLM, Options, ServeurScripte};

    fn cadre(nom_court: &str) -> &'static Cadre {
        CADRES.iter().find(|c| c.nom_court == nom_court).unwrap()
    }

    fn biblio() -> &'static Bibliotheque {
        bibliotheque::charger().unwrap()
    }

    fn donnees_de(cadre: &Cadre) -> Dict {
        let b = biblio();
        generer(
            b,
            &choix_par_defaut(b, cadre.genre, cadre.nom, cadre.cadre, None).unwrap(),
        )
        .unwrap()
    }

    fn spirite() -> Value {
        json!({"nom": "Spirite", "description": "Elle fait tourner les tables.", "competences": [
            "Occultisme", "Psychologie", "Persuasion", "Mensonge", "Perception", "Arts", "Mythe", "Culture générale"],
            "equipement": {"armes": ["rien"], "armures": ["rien"], "objets": ["un guéridon", "un tarot", "des clients"]}})
    }

    fn ajoute(donnees: &Dict) -> Dict {
        let pris: HashSet<String> = donnees
            .get("parcours")
            .and_then(Value::as_object)
            .unwrap()
            .keys()
            .cloned()
            .collect();
        valider_parcours(&spirite(), donnees, &pris).0.unwrap()
    }

    fn renommage(
        ancien: &str,
        nouveau: &str,
    ) -> indexmap::IndexMap<String, indexmap::IndexMap<String, String>> {
        let mut armes = indexmap::IndexMap::new();
        armes.insert(ancien.to_string(), nouveau.to_string());
        let mut renommages = indexmap::IndexMap::new();
        renommages.insert("armes".to_string(), armes);
        renommages
    }

    fn noms_des(d: &Dict, categorie: &str) -> HashSet<String> {
        d.get(categorie)
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .map(|x| x["nom"].as_str().unwrap().to_string())
            .collect()
    }

    // --- test_banc_generateur.py ---

    #[test]
    fn les_cadres_de_reference() {
        assert_eq!(CADRES.len() * REPETITIONS, 10); // le seuil de 90 % : 9 essais sur 10
        for cadre in CADRES {
            assert!(biblio().genres.contains_key(cadre.genre));
        }
    }

    #[test]
    fn un_objet_interdit_reste_meme_renomme() {
        let arkham = cadre("arkham");
        let d = donnees_de(arkham);
        let mut a = Adaptation::new("Arkham", "1925", None);
        a.renommages = renommage("Fusil d'assaut", "Fusil barrette");
        a.parcours_ajoutes = vec![ajoute(&d)];
        let raisons = verifier(arkham, &d, &a);
        assert!(raisons.contains(&"« Fusil d'assaut » est resté".to_string()));
        assert!(raisons.contains(&"« Minigun » est resté".to_string()));
    }

    #[test]
    fn arkham_reussi() {
        let arkham = cadre("arkham");
        let d = donnees_de(arkham);
        let interdits_de = |categorie: &str| -> Vec<String> {
            let noms = noms_des(&d, categorie);
            arkham
                .interdits
                .iter()
                .filter(|x| noms.contains(**x))
                .map(|x| x.to_string())
                .collect()
        };
        let mut a = Adaptation::new("Arkham", "1925", None);
        a.retraits.insert("vehicules".into(), interdits_de("vehicules"));
        a.retraits.insert("armes".into(), interdits_de("armes"));
        a.retraits.insert("armures".into(), interdits_de("armures"));
        a.renommages = renommage("Pistolet lourd", "Colt .45");
        a.parcours_ajoutes = vec![ajoute(&d)];
        assert_eq!(verifier(arkham, &d, &a), Vec::<String>::new());
    }

    #[test]
    fn les_noms_juges() {
        let arkham = cadre("arkham");
        let d = donnees_de(arkham);
        let cas = [
            ("Saw de chantier", Some("nom anglais")),
            ("Flamethrower de chantier", Some("nom anglais")),
            ("Camionnettte", Some("faute")),
            ("Sten de poche", Some("nom anachronique")),
            ("Veste de chasse", None), // « veste » n'est pas « vest »
            ("M3 Grease Gun", None),   // un vrai nom d'arme, pas un anglicisme
            ("Smuggleur du port", Some("nom anglais")),
        ];
        for (nom, raison) in cas {
            let mut a = Adaptation::new("Arkham", "1925", None);
            a.renommages = renommage("Pistolet lourd", nom);
            a.parcours_ajoutes = vec![ajoute(&d)];
            let raisons: Vec<String> = verifier(arkham, &d, &a)
                .into_iter()
                .filter(|r| !r.contains("est resté"))
                .collect();
            match raison {
                None => assert!(raisons.is_empty(), "{nom} : {raisons:?}"),
                Some(raison) => assert!(raisons.iter().any(|r| r.contains(raison)), "{nom} : {raisons:?}"),
            }
        }
    }

    #[test]
    fn un_cadre_proche_ne_bouge_presque_pas() {
        let osaka = cadre("osaka");
        let d = donnees_de(osaka);
        let noms: Vec<String> = d["armes"]
            .as_array()
            .unwrap()
            .iter()
            .take(7)
            .map(|x| x["nom"].as_str().unwrap().to_string())
            .collect();
        let mut a = Adaptation::new("Osaka", "2091", None);
        a.renommages.insert(
            "armes".into(),
            noms.iter().map(|n| (n.clone(), format!("{n} bis"))).collect(),
        );
        let raisons = verifier(osaka, &d, &a);
        assert!(raisons.iter().any(|r| r.contains("7 objets retirés ou renommés")));
        assert!(raisons.contains(&"aucun parcours propre au cadre".to_string()));
    }

    #[test]
    fn le_parcours_garde_et_le_nombre_de_parcours() {
        let osaka = cadre("osaka");
        let d = donnees_de(osaka);
        let mut retires: Vec<String> = d["parcours"]
            .as_object()
            .unwrap()
            .keys()
            .filter(|n| *n != "Netrunner")
            .take(9)
            .cloned()
            .collect();
        retires.push("Netrunner".into());
        let mut a = Adaptation::new("Osaka", "2091", None);
        a.parcours_retires = retires;
        let raisons = verifier(osaka, &d, &a);
        assert!(raisons.contains(&"parcours gardé perdu : Netrunner".to_string()));
        assert!(raisons.iter().any(|r| r.contains("parcours, au lieu de 15 à 30")));
    }

    /// Un faux LLM qui répond juste : il retire les interdits du cadre, ne renomme rien, ne trie rien, et ajoute un
    /// parcours construit avec les options que l'outil lui propose.
    struct LlmSage {
        cadre: &'static Cadre,
        appels: Cell<usize>,
    }

    impl LlmSage {
        fn new(cadre: &'static Cadre) -> Self {
            Self {
                cadre,
                appels: Cell::new(0),
            }
        }
    }

    impl Discuter for LlmSage {
        fn discuter(
            &self,
            _messages: &[Value],
            options: &Options<'_>,
            _delai: u64,
        ) -> Result<Value, ErreurLLM> {
            self.appels.set(self.appels.get() + 1);
            let outil = &options.outils.unwrap()[0]["function"];
            let nom = outil["name"].as_str().unwrap();
            let proprietes = &outil["parameters"]["properties"];
            let arguments = match nom {
                "retirer" => {
                    let retires: Vec<&Value> = proprietes["retirer"]["items"]["enum"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|x| self.cadre.interdits.contains(&x.as_str().unwrap()))
                        .collect();
                    json!({"retirer": retires})
                }
                "renommer" => json!({"renommages": []}),
                "trier_parcours" => json!({"retirer": [], "renommer": []}),
                _ => {
                    let p = &proprietes["parcours"]["items"]["properties"];
                    let competences: Vec<&Value> = p["competences"]["items"]["enum"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .take(8)
                        .collect();
                    json!({"parcours": [{
                        "nom": "Métier du cadre", "description": "Un métier propre au cadre.",
                        "competences": competences,
                        "equipement": {"armes": ["rien"], "armures": ["rien"], "objets": ["un", "deux", "trois"]}}]})
                }
            };
            let appel = json!({"id": "0", "type": "function",
                               "function": {"name": nom, "arguments": arguments.to_string()}});
            Ok(
                json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [appel]}}]}),
            )
        }
    }

    #[test]
    fn un_essai_reussi_avec_un_llm_sage() {
        let arkham = cadre("arkham");
        let essai = jouer(&LlmSage::new(arkham), biblio(), arkham, 128).unwrap();
        assert!(essai.reussi, "{:?}", essai.raisons);
        assert_eq!(essai.resume["parcours_ajoutes"], json!(["Métier du cadre"]));
    }

    #[test]
    fn qualifier_garde_le_plus_petit_budget_qui_passe() {
        let arkham = *cadre("arkham");
        let mut sortie = Vec::new();
        let muet = ServeurScripte::new(Vec::new()); // il ne répond que « Que fais-tu ? »
        let (budget, essais) = qualifier(
            &muet,
            &[128],
            &[arkham],
            1,
            &mut |l| sortie.push(l.to_string()),
            biblio(),
        )
        .unwrap();
        assert!(budget.is_none() && !essais[0].reussi && sortie.last().unwrap().contains("raté : 0/1"));

        let sage = LlmSage::new(cadre("arkham"));
        let (budget, essais) = qualifier(
            &sage,
            &[128, 256],
            &[arkham],
            2,
            &mut |l| sortie.push(l.to_string()),
            biblio(),
        )
        .unwrap();
        assert_eq!(budget, Some(128));
        assert_eq!(essais.len(), 2); // le budget 256 n'a pas eu besoin de tourner
    }

    #[test]
    fn enregistrer_dans_le_profil() {
        let dossier = DossierTemporaire::new();
        let chemin = dossier.chemin().join(PROFIL);
        std::fs::write(
            &chemin,
            json!({"modele": "Qwen", "budget_reflexion": 512}).to_string(),
        )
        .unwrap();
        let quand = Horodatage::depuis_unix(0);
        enregistrer(
            dossier.chemin(),
            Some(256),
            &[Essai::new("arkham", 256, true)],
            &quand,
        )
        .unwrap();
        let lu: Value = serde_json::from_str(&std::fs::read_to_string(&chemin).unwrap()).unwrap();
        assert!(lu["budget_generateur"] == 256 && lu["budget_reflexion"] == 512);
        assert_eq!(budget_generateur(&lu), Some(256));
        assert_eq!(budget_generateur(&json!({"budget_reflexion": 512})), Some(512));
        let detail: Value =
            serde_json::from_str(&std::fs::read_to_string(dossier.chemin().join(DETAIL)).unwrap()).unwrap();
        assert_eq!(detail[0]["cadre"], "arkham");
    }

    // --- Ce qu'écrit la 0.3, au caractère près ---

    /// Le détail des essais (un essai réussi avec le LLM sage, un raté avec un LLM muet, un essai tout simple) et le
    /// profil du MJ, tels que la 0.3 les écrit.
    #[test]
    fn le_detail_et_le_profil_ont_la_forme_de_la_0_3() {
        let arkham = cadre("arkham");
        let mut sage = jouer(&LlmSage::new(arkham), biblio(), arkham, 128).unwrap();
        let mut muet = jouer(&ServeurScripte::new(Vec::new()), biblio(), arkham, 128).unwrap();
        sage.duree = 0.0;
        muet.duree = 0.0;
        let simple = Essai {
            duree: 12.3,
            ..Essai::new("arkham", 256, true)
        };
        let dossier = DossierTemporaire::new();
        let profil = dossier.chemin().join(PROFIL);
        std::fs::write(
            &profil,
            json!({"modele": "Qwen", "fichier": "qwen.gguf", "budget_reflexion": 512,
                   "reglages": {"contexte": 16384}})
            .to_string(),
        )
        .unwrap();
        let quand = Horodatage {
            annee: 2026,
            mois: 12,
            jour: 5,
            heure: 10,
            minute: 11,
            seconde: 12,
        };
        enregistrer(dossier.chemin(), Some(256), &[sage, muet, simple], &quand).unwrap();
        // la 0.3 écrit avec `write_text` : des fins de ligne « \r\n » sous Windows, comme `ecrire_texte`
        let lire =
            |chemin: std::path::PathBuf| std::fs::read_to_string(chemin).unwrap().replace("\r\n", "\n");
        let attendu = |texte: &str| texte.replace("\r\n", "\n");
        assert_eq!(
            lire(dossier.chemin().join(DETAIL)),
            attendu(include_str!("../tests/donnees/banc_generateur/essais.json"))
        );
        assert_eq!(
            lire(profil),
            attendu(include_str!("../tests/donnees/banc_generateur/profil_mj.json"))
        );
    }

    #[test]
    fn les_lignes_du_compte_rendu_sont_celles_de_la_0_3() {
        let mut sortie = Vec::new();
        let muet = ServeurScripte::new(Vec::new());
        qualifier(
            &muet,
            &[128],
            &[*cadre("arkham")],
            1,
            &mut |l| sortie.push(l.to_string()),
            biblio(),
        )
        .unwrap();
        assert_eq!(sortie[0], " budget de réflexion 128 :");
        assert!(
            sortie[1].starts_with("  ✗ arkham     ")
                && sortie[1].ends_with(" s  aucun parcours propre au cadre")
        );
        assert_eq!(sortie[2], " → raté : 0/1, 0 s par univers");
    }
}
