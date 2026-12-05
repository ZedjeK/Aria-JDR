//! Les véhicules et les montures (REGLES.md 12.1, 12.2, 12.5 et 12.6).
//!
//! Le catalogue décrit des modèles ([`Vehicule`]) ; un véhicule en jeu ([`Engin`]) garde sa structure du moment, sa
//! nitro et sa dernière réparation. La poursuite vit dans [`crate::poursuite`], les armes montées et les drones dans
//! 12.7.
//!
//! Le JSON est celui de la 0.3 : [`vehicule_vers_json`] et [`vehicule_depuis_json`] pour un modèle (univers,
//! bibliothèque), [`Engin::vers_json`] et [`Engin::depuis_json`] pour le véhicule du personnage dans la sauvegarde.
//!
//! Celui qui conduit, répare ou subit un accident est un [`Pilote`] : un personnage, et plus tard un combattant
//! (avec son armure) quand le combat sera porté. Les dégâts d'un accident passent par une fonction `blesser` donnée
//! par l'appelant (la blessure grave et l'agonie du combat) ; sans elle, ils sont seulement retirés des PV.

use std::collections::BTreeSet;

use indexmap::IndexMap;
use serde::Deserialize;
use serde::de::Error as _;
use serde_json::{Map, Value};
use thiserror::Error;

use crate::des::Des;
use crate::equipement::{Arme, Qualite};
use crate::personnage::{Dict, Personnage};
use crate::resolution::{Degre, Difficulte, Resultat, tester};
use crate::soins::Soigneur;
use crate::temps::Moment;

pub const VITESSES: [&str; 4] = ["lente", "moyenne", "rapide", "très rapide"];
pub const MANIABILITES: [i32; 3] = [-10, 0, 10];
pub const TYPES: [&str; 4] = ["terrestre", "aérien", "nautique", "spatial"];

/// Les bornes d'un gabarit (12.1 et 12.7) : structure, blindage, points d'emport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gabarit {
    pub nom: &'static str,
    pub structure: (i32, i32),
    pub blindage: (i32, i32),
    pub emports: i32,
}

/// Les gabarits, dans l'ordre du Python.
pub const GABARITS: [Gabarit; 5] = [
    Gabarit {
        nom: "léger",
        structure: (10, 20),
        blindage: (0, 2),
        emports: 0,
    },
    Gabarit {
        nom: "moyen",
        structure: (20, 40),
        blindage: (2, 4),
        emports: 1,
    },
    Gabarit {
        nom: "lourd",
        structure: (40, 60),
        blindage: (4, 8),
        emports: 2,
    },
    Gabarit {
        nom: "militaire",
        structure: (60, 100),
        blindage: (8, 12),
        emports: 3,
    },
    Gabarit {
        nom: "drone",
        structure: (5, 10),
        blindage: (0, 1),
        emports: 1,
    },
];

/// Le gabarit de ce nom, s'il existe.
pub fn gabarit(nom: &str) -> Option<&'static Gabarit> {
    GABARITS.iter().find(|g| g.nom == nom)
}

// Les modifications (12.6) et leur plafond total
pub const MOTEUR: &str = "moteur";
pub const CHASSIS: &str = "châssis";
pub const RENFORT: &str = "renfort";
pub const BLINDAGE: &str = "blindage";
pub const PROPRIETE: &str = "propriété";
pub const SUPPORT: &str = "support d'arme";
pub const NITRO: &str = "nitro";
pub const UTILITAIRE: &str = "utilitaire";
pub const DEFENSIF: &str = "défensif";
pub const EFFETS: [&str; 9] = [
    MOTEUR, CHASSIS, RENFORT, BLINDAGE, PROPRIETE, SUPPORT, NITRO, UTILITAIRE, DEFENSIF,
];
pub const EFFETS_MONTURE: [&str; 5] = [MOTEUR, CHASSIS, RENFORT, BLINDAGE, PROPRIETE];
/// La valeur imposée de chaque effet qui en a une.
pub const VALEURS: [(&str, i32); 6] = [
    (MOTEUR, 1),
    (CHASSIS, 5),
    (RENFORT, 5),
    (BLINDAGE, 1),
    (SUPPORT, 1),
    (NITRO, 10),
];
/// Le plafond total de chaque effet, dans l'ordre du dict Python (l'ordre des messages d'erreur).
pub const PLAFONDS: [(&str, i32); 6] = [
    (MOTEUR, 1),
    (CHASSIS, 10),
    (RENFORT, 10),
    (BLINDAGE, 2),
    (PROPRIETE, 1),
    (SUPPORT, 1),
];
// Le défaut d'un véhicule usé
pub const MOTEUR_FATIGUE: &str = "moteur fatigué";
pub const DIRECTION_MOLLE: &str = "direction molle";
pub const ROUILLE: &str = "carrosserie rouillée";
pub const CAPRICIEUX: &str = "capricieux";
pub const DEFAUTS: [&str; 4] = [MOTEUR_FATIGUE, DIRECTION_MOLLE, ROUILLE, CAPRICIEUX];
/// Des dés : (nombre, faces), « 2d6 » s'écrit (2, 6).
pub type Lancer = (u32, u32);
/// L'accident (12.5), selon la vitesse : dégâts à chaque occupant, dégâts à la structure.
pub const ACCIDENT: [(&str, Lancer, Lancer); 4] = [
    ("lente", (1, 4), (1, 6)),
    ("moyenne", (1, 6), (2, 6)),
    ("rapide", (2, 6), (3, 6)),
    ("très rapide", (3, 6), (4, 6)),
];
pub const REPARER: &str = "Artisanat";
pub const SOIGNER_MONTURE: &str = "Survie";
pub const PILOTAGE: &str = "Pilotage";
pub const DRESSAGE: &str = "dressage de guerre";
pub const TOUT_TERRAIN: &str = "tout-terrain";
// L'armement (12.7)
pub const LEGERE: &str = "légère";
pub const LOURDE: &str = "lourde";
pub const SANS_TOURELLE_LOURDE: [&str; 3] = ["léger", "moyen", "drone"];
pub const LANCE_FUMIGENES: &str = "Lance-fumigènes";
pub const LEURRES: &str = "Leurres";
pub const BLINDAGE_IEM: &str = "Blindage IEM de véhicule";
pub const BAIE_A_DRONES: &str = "Baie à drones";
pub const SYSTEMES: [&str; 4] = [LANCE_FUMIGENES, LEURRES, BLINDAGE_IEM, BAIE_A_DRONES];
pub const SCORE_DRONE_AUTONOME: i32 = 40;
/// À partir de ce blindage, le véhicule est blindé : couvert lourd, pneus intouchables (12.4).
pub const BLINDE: i32 = 4;
/// L'éperonnage (12.4), selon le gabarit de l'attaquant.
pub const EPERONNAGE: [(&str, &str); 5] = [
    ("léger", "1d6"),
    ("moyen", "2d6"),
    ("lourd", "3d6"),
    ("militaire", "4d6"),
    ("drone", "1d6"),
];

/// Le nombre de d6 de la réparation, selon le degré : la table de la Médecine, doublée (12.5).
fn des_de_reparation(degre: Degre) -> Option<u32> {
    match degre {
        Degre::Critique => Some(4),
        Degre::Majeure => Some(2),
        Degre::Reussite | Degre::Complication => Some(1),
        Degre::Echec | Degre::Maladresse => None,
    }
}

/// `nombre`d`faces`, comme `Des.jet` du Python : un dé après l'autre.
fn lancer_des(des: &mut Des, (nombre, faces): Lancer) -> i32 {
    // Quelques dés à 6 faces au plus : la somme tient dans un i32.
    (0..nombre).map(|_| des.lancer(faces) as i32).sum()
}

/// Ce que les règles des véhicules ne permettent pas.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct VehiculeImpossible(pub String);

/// Une modification de véhicule (12.6).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModVehicule {
    pub nom: String,
    pub effet: String,
    pub valeur: i32,
    /// Pour l'effet « propriété ».
    pub propriete: Option<String>,
    pub description: String,
    pub electronique: bool,
}

impl ModVehicule {
    /// Une modification sans propriété ni description, non électronique.
    pub fn nouvelle(nom: &str, effet: &str, valeur: i32) -> Self {
        Self {
            nom: nom.to_string(),
            effet: effet.to_string(),
            valeur,
            propriete: None,
            description: String::new(),
            electronique: false,
        }
    }
}

/// Un modèle de véhicule ou de monture, tel que le catalogue le décrit.
#[derive(Debug, Clone, PartialEq)]
pub struct Vehicule {
    pub nom: String,
    /// Terrestre, aérien, nautique ou spatial (`type` dans le JSON).
    pub type_: String,
    pub gabarit: String,
    pub vitesse: String,
    pub maniabilite: i32,
    pub structure: i32,
    pub blindage: i32,
    pub places: i32,
    pub proprietes: BTreeSet<String>,
    /// REGLES.md 12.7 : `{"tourelle": …, "arme": …}`.
    pub armes_montees: Vec<Dict>,
    pub systemes: Vec<String>,
    pub qualite: Qualite,
    pub modifications: Vec<ModVehicule>,
    pub defaut: Option<String>,
    pub fabricant: Option<String>,
    pub electronique: bool,
    pub monture: bool,
    pub categorie: String,
    /// Un drone : ce qu'il fait.
    pub effet: String,
    pub drones: Option<Dict>,
    pub utilitaires: Vec<String>,
    /// Un drone : ce qu'il porte en lui (charge, impulsion IEM).
    pub arme_integree: Option<String>,
    /// Un drone qui se détruit en frappant.
    pub kamikaze: bool,
}

impl Vehicule {
    /// Un modèle d'origine à une place, sans propriété, arme, système ni modification ; le reste se complète avec
    /// `Vehicule { places: 4, ..Vehicule::nouveau(…) }`.
    pub fn nouveau(
        nom: &str,
        type_: &str,
        gabarit: &str,
        vitesse: &str,
        maniabilite: i32,
        structure: i32,
        blindage: i32,
    ) -> Self {
        Self {
            nom: nom.to_string(),
            type_: type_.to_string(),
            gabarit: gabarit.to_string(),
            vitesse: vitesse.to_string(),
            maniabilite,
            structure,
            blindage,
            places: 1,
            proprietes: BTreeSet::new(),
            armes_montees: Vec::new(),
            systemes: Vec::new(),
            qualite: Qualite::Origine,
            modifications: Vec::new(),
            defaut: None,
            fabricant: None,
            electronique: false,
            monture: false,
            categorie: String::new(),
            effet: String::new(),
            drones: None,
            utilitaires: Vec::new(),
            arme_integree: None,
            kamikaze: false,
        }
    }

    fn somme(&self, effet: &str) -> i32 {
        let plafond = PLAFONDS.iter().find(|(e, _)| *e == effet).map_or(99, |(_, p)| *p);
        let total: i32 = self
            .modifications
            .iter()
            .filter(|m| m.effet == effet)
            .map(|m| m.valeur)
            .sum();
        plafond.min(total)
    }

    fn defaut_est(&self, defaut: &str) -> bool {
        self.defaut.as_deref() == Some(defaut)
    }

    /// La vitesse en crans : 0 (lente) à 3 (très rapide), modifications et défaut compris.
    pub fn cran(&self) -> i32 {
        // Une vitesse inconnue (refusée par `verifier_vehicule`) compte comme lente.
        let base = VITESSES.iter().position(|v| *v == self.vitesse).unwrap_or(0) as i32;
        let cran = base + self.somme(MOTEUR) - i32::from(self.defaut_est(MOTEUR_FATIGUE));
        cran.clamp(0, VITESSES.len() as i32 - 1)
    }

    /// La maniabilité, modifications de châssis et direction molle comprises.
    pub fn maniabilite_totale(&self) -> i32 {
        self.maniabilite + self.somme(CHASSIS) - if self.defaut_est(DIRECTION_MOLLE) { 5 } else { 0 }
    }

    /// La structure maximale, renforts et rouille compris.
    pub fn structure_max(&self) -> i32 {
        self.structure + self.somme(RENFORT) - if self.defaut_est(ROUILLE) { 5 } else { 0 }
    }

    /// Le blindage, modifications comprises.
    pub fn blindage_total(&self) -> i32 {
        self.blindage + self.somme(BLINDAGE)
    }

    /// Les propriétés du modèle et celles qu'apportent ses modifications.
    pub fn proprietes_totales(&self) -> BTreeSet<String> {
        let mut toutes = self.proprietes.clone();
        toutes.extend(
            self.modifications
                .iter()
                .filter(|m| m.effet == PROPRIETE)
                .filter_map(|m| m.propriete.clone())
                .filter(|p| !p.is_empty()),
        );
        toutes
    }

    /// Vrai si le véhicule a cette propriété, de base ou grâce à une modification.
    pub fn a_la_propriete(&self, propriete: &str) -> bool {
        self.proprietes_totales().contains(propriete)
    }

    /// Vrai si une modification lui donne une nitro.
    pub fn nitro(&self) -> bool {
        self.modifications.iter().any(|m| m.effet == NITRO)
    }

    /// Les points d'emport du gabarit, plus un support d'arme (12.6).
    pub fn emports(&self) -> i32 {
        gabarit(&self.gabarit).map_or(0, |g| g.emports) + self.somme(SUPPORT)
    }

    pub fn drone(&self) -> bool {
        self.gabarit == "drone"
    }

    /// Blindé : couvert lourd, pneus intouchables (12.4).
    pub fn blinde(&self) -> bool {
        self.blindage_total() >= BLINDE
    }

    /// Vrai si le véhicule a ce système défensif.
    pub fn a(&self, systeme: &str) -> bool {
        self.systemes.iter().any(|s| s == systeme)
    }
}

/// Une valeur du JSON telle que Python l'écrit dans un f-string (`None` pour une clé absente).
fn texte_python(valeur: Option<&Value>) -> String {
    match valeur {
        None | Some(Value::Null) => "None".to_string(),
        Some(Value::String(texte)) => texte.clone(),
        Some(Value::Bool(vrai)) => if *vrai { "True" } else { "False" }.to_string(),
        Some(autre) => autre.to_string(),
    }
}

/// Les points d'emport, les tourelles et les systèmes défensifs (12.7).
pub fn verifier_armement(v: &Vehicule, armes: &IndexMap<String, Arme>) -> Vec<String> {
    let mut erreurs = Vec::new();
    if gabarit(&v.gabarit).is_some() && v.armes_montees.len() as i64 > i64::from(v.emports()) {
        erreurs.push(format!(
            "{} armes montées, pour {} points d'emport au plus.",
            v.armes_montees.len(),
            v.emports()
        ));
    }
    for monte in &v.armes_montees {
        let arme = monte
            .get("arme")
            .and_then(Value::as_str)
            .and_then(|nom| armes.get(nom));
        let tourelle = monte.get("tourelle");
        let tourelle_texte = tourelle.and_then(Value::as_str);
        match arme {
            None => erreurs.push(format!(
                "Arme montée inconnue « {} ».",
                texte_python(monte.get("arme"))
            )),
            Some(_) if !matches!(tourelle_texte, Some(LEGERE | LOURDE)) => erreurs.push(format!(
                "Tourelle inconnue « {} » : légère ou lourde.",
                texte_python(tourelle)
            )),
            Some(arme) if arme.corps_a_corps() => {
                erreurs.push(format!(
                    "« {} » : une tourelle porte une arme à distance.",
                    arme.nom
                ));
            }
            Some(arme)
                if (arme.zone.as_deref().is_some_and(|z| !z.is_empty()) || arme.montee)
                    && tourelle_texte != Some(LOURDE) =>
            {
                erreurs.push(format!("« {} » demande une tourelle lourde.", arme.nom));
            }
            Some(_)
                if tourelle_texte == Some(LOURDE) && SANS_TOURELLE_LOURDE.contains(&v.gabarit.as_str()) =>
            {
                erreurs.push(format!("Pas de tourelle lourde en gabarit {}.", v.gabarit));
            }
            Some(_) => {}
        }
    }
    for systeme in &v.systemes {
        if !SYSTEMES.contains(&systeme.as_str()) {
            erreurs.push(format!("Système défensif inconnu « {systeme} »."));
        }
    }
    if v.drones.as_ref().is_some_and(|d| !d.is_empty()) && !v.a(BAIE_A_DRONES) {
        erreurs.push("Des drones à bord demandent une baie à drones.".to_string());
    }
    let integree = v.arme_integree.as_deref().filter(|a| !a.is_empty());
    if let Some(nom) = integree
        && !armes.contains_key(nom)
    {
        erreurs.push(format!("Arme intégrée inconnue « {nom} »."));
    }
    if (integree.is_some() || v.kamikaze) && !v.drone() {
        erreurs.push("Seul un drone a une arme intégrée.".to_string());
    }
    erreurs
}

/// Les bornes de 12.1 (avant les modifications) et les règles de qualité de 12.6.
pub fn verifier_vehicule(v: &Vehicule, generee: bool) -> Vec<String> {
    let Some(g) = gabarit(&v.gabarit) else {
        return vec![format!("Gabarit inconnu « {} ».", v.gabarit)];
    };
    let mut erreurs = Vec::new();
    let ((s_min, s_max), (b_min, b_max)) = (g.structure, g.blindage);
    if !(s_min..=s_max).contains(&v.structure) {
        erreurs.push(format!(
            "En gabarit {}, la structure va de {s_min} à {s_max}.",
            v.gabarit
        ));
    }
    if !(b_min..=b_max).contains(&v.blindage) {
        erreurs.push(format!(
            "En gabarit {}, le blindage va de {b_min} à {b_max}.",
            v.gabarit
        ));
    }
    if !VITESSES.contains(&v.vitesse.as_str()) {
        erreurs.push(format!("Vitesse inconnue « {} ».", v.vitesse));
    }
    if !MANIABILITES.contains(&v.maniabilite) {
        erreurs.push("La maniabilité vaut −10, 0 ou +10.".to_string());
    }
    if !TYPES.contains(&v.type_.as_str()) {
        erreurs.push(format!("Type inconnu « {} ».", v.type_));
    }
    let Some(emplacements) = v.qualite.emplacements() else {
        // Légendaire : hors échelle.
        if generee {
            erreurs
                .push("Un véhicule légendaire s'écrit à la main : il ne peut pas être généré.".to_string());
        }
        return erreurs;
    };
    if v.qualite == Qualite::Use {
        if !v.defaut.as_deref().is_some_and(|d| DEFAUTS.contains(&d)) {
            erreurs.push(format!(
                "Un véhicule usé a un défaut, parmi : {}.",
                DEFAUTS.join(", ")
            ));
        }
    } else if v.defaut.is_some() {
        erreurs.push("Seul un véhicule usé a un défaut.".to_string());
    }
    let mods = &v.modifications;
    if mods.len() > emplacements {
        erreurs.push(format!(
            "Un véhicule {} a {emplacements} emplacement(s) de modification, pas {}.",
            v.qualite.valeur(),
            mods.len()
        ));
    }
    let noms: BTreeSet<&str> = mods.iter().map(|m| m.nom.as_str()).collect();
    if noms.len() != mods.len() {
        erreurs.push("Une modification ne se pose qu'une fois par véhicule.".to_string());
    }
    let permis: &[&str] = if v.monture { &EFFETS_MONTURE } else { &EFFETS };
    for m in mods {
        let imposee = VALEURS
            .iter()
            .find(|(e, _)| *e == m.effet)
            .map(|(_, valeur)| *valeur);
        if !permis.contains(&m.effet.as_str()) {
            erreurs.push(format!(
                "« {} » : l'effet « {} » ne va pas sur {}.",
                m.nom,
                m.effet,
                if v.monture { "une monture" } else { "un véhicule" }
            ));
        } else if let Some(valeur) = imposee
            && m.valeur != valeur
        {
            erreurs.push(format!(
                "« {} » : une modification {} vaut {valeur}.",
                m.nom, m.effet
            ));
        }
    }
    for (effet, plafond) in PLAFONDS {
        let total: i32 = mods
            .iter()
            .filter(|m| m.effet == effet)
            .map(|m| if effet == PROPRIETE { 1 } else { m.valeur })
            .sum();
        if total > plafond {
            erreurs.push(format!("Plafond : {effet} {plafond} au plus."));
        }
    }
    erreurs
}

// --- Le véhicule en jeu -----------------------------------------------------------------------

pub const INTACT: &str = "intact";
pub const ENDOMMAGE: &str = "endommagé";
pub const EPAVE: &str = "épave";
pub const MOURANTE: &str = "mourante";

/// Un véhicule (ou une monture) en jeu : sa structure du moment, sa nitro, sa dernière réparation.
#[derive(Debug, Clone, PartialEq)]
pub struct Engin {
    pub modele: Vehicule,
    pub structure: i32,
    pub nitro_utilisee: bool,
    pub derniere_reparation: Option<Moment>,
    /// Des pneus crevés, un moteur touché (12.4).
    pub vitesse_perdue: i32,
    /// Fumigènes et leurres : une fois par scène.
    pub systemes_utilises: BTreeSet<String>,
    /// Les rounds où une IEM lui coupe l'électronique (7.10).
    pub coupe: i32,
}

/// Le véhicule sauvegardé dans la partie (`Engin.vers_dict` de la 0.3).
#[derive(Deserialize)]
struct EnginLu {
    nom: String,
    #[serde(default)]
    structure: Option<i32>,
    #[serde(default)]
    nitro_utilisee: Option<bool>,
    #[serde(default)]
    derniere_reparation: Option<Moment>,
    #[serde(default)]
    vitesse_perdue: Option<i32>,
}

impl Engin {
    /// Un véhicule neuf : sa structure maximale.
    pub fn nouveau(modele: Vehicule) -> Self {
        let structure = modele.structure_max();
        Self::avec_structure(modele, structure)
    }

    /// Un véhicule à cette structure.
    pub fn avec_structure(modele: Vehicule, structure: i32) -> Self {
        Self {
            modele,
            structure,
            nitro_utilisee: false,
            derniere_reparation: None,
            vitesse_perdue: 0,
            systemes_utilises: BTreeSet::new(),
            coupe: 0,
        }
    }

    pub fn nom(&self) -> &str {
        &self.modele.nom
    }

    /// Intact, endommagé (la moitié de la structure ou moins), épave (ou mourante, pour une monture).
    pub fn etat(&self) -> &'static str {
        if self.structure <= 0 {
            return if self.modele.monture { MOURANTE } else { EPAVE };
        }
        if self.structure * 2 <= self.modele.structure_max() {
            ENDOMMAGE
        } else {
            INTACT
        }
    }

    /// La vitesse du moment : endommagé, un cran de moins (12.5).
    pub fn cran(&self) -> i32 {
        let malus = i32::from(self.etat() == ENDOMMAGE) + self.vitesse_perdue + i32::from(self.coupe != 0);
        0.max(self.modele.cran() - malus)
    }

    /// La vitesse du moment, en toutes lettres.
    pub fn vitesse(&self) -> &'static str {
        VITESSES
            .get(usize::try_from(self.cran()).unwrap_or(0))
            .copied()
            .unwrap_or(VITESSES[VITESSES.len() - 1])
    }

    /// La maniabilité du moment : endommagé, −10.
    pub fn maniabilite(&self) -> i32 {
        self.modele.maniabilite_totale() - if self.etat() == ENDOMMAGE { 10 } else { 0 }
    }

    /// Retire des dégâts à la structure, moins le blindage ; renvoie ce qui a été retiré.
    pub fn encaisser(&mut self, degats: i32, blindage: bool) -> i32 {
        let perte = 0.max(degats - if blindage { self.modele.blindage_total() } else { 0 });
        self.structure = 0.max(self.structure - perte);
        perte
    }

    /// La nitro, les fumigènes et les leurres reviennent à chaque scène.
    pub fn nouvelle_scene(&mut self) {
        self.nitro_utilisee = false;
        self.systemes_utilises.clear();
        self.coupe = 0;
    }

    /// Déclenche un système défensif, une fois par scène.
    pub fn utiliser(&mut self, systeme: &str) -> Result<(), VehiculeImpossible> {
        if !self.modele.a(systeme) {
            return Err(VehiculeImpossible(format!(
                "{} n'a pas de {}.",
                self.nom(),
                systeme.to_lowercase()
            )));
        }
        if self.systemes_utilises.contains(systeme) {
            return Err(VehiculeImpossible(format!(
                "{systeme} : déjà utilisé dans cette scène."
            )));
        }
        self.systemes_utilises.insert(systeme.to_string());
        Ok(())
    }

    /// Le véhicule tel que la partie le sauvegarde (`Engin.vers_dict` de la 0.3).
    pub fn vers_json(&self) -> Value {
        let mut d = Map::new();
        d.insert("nom".into(), Value::from(self.nom()));
        d.insert("structure".into(), Value::from(self.structure));
        if self.vitesse_perdue != 0 {
            d.insert("vitesse_perdue".into(), Value::from(self.vitesse_perdue));
        }
        if self.nitro_utilisee {
            d.insert("nitro_utilisee".into(), Value::Bool(true));
        }
        if let Some(moment) = self.derniere_reparation {
            let mut m = Map::new();
            m.insert("jour".into(), Value::from(moment.jour));
            m.insert("periode".into(), Value::from(moment.periode.valeur()));
            d.insert("derniere_reparation".into(), Value::Object(m));
        }
        Value::Object(d)
    }

    /// Relit le véhicule sauvegardé (`engin_depuis_dict` de la 0.3) ; son modèle vient du catalogue.
    pub fn depuis_json(d: &Value, catalogue: &IndexMap<String, Vehicule>) -> Result<Self, serde_json::Error> {
        let lu = EnginLu::deserialize(d)?;
        let modele = catalogue
            .get(&lu.nom)
            .cloned()
            .ok_or_else(|| serde_json::Error::custom(format!("Véhicule inconnu « {} ».", lu.nom)))?;
        let mut engin = match lu.structure {
            Some(structure) => Self::avec_structure(modele, structure),
            None => Self::nouveau(modele),
        };
        engin.nitro_utilisee = lu.nitro_utilisee.unwrap_or(false);
        engin.derniere_reparation = lu.derniere_reparation;
        engin.vitesse_perdue = lu.vitesse_perdue.unwrap_or(0);
        Ok(engin)
    }
}

/// Celui qui conduit, ou qui subit un accident : un personnage, ou un combattant (avec son armure).
///
/// `nom`, `valeur` et `cocher` viennent de [`Soigneur`] : la compétence avec ses malus, et la coche pour la
/// progression (`cocher_pour` du Python).
pub trait Pilote: Soigneur {
    /// La protection de son armure ; une fiche seule n'en a pas.
    fn protection(&self) -> i32 {
        0
    }

    /// Les dégâts d'un accident, quand personne ne dit comment blesser : seulement retirés des PV.
    fn perdre_pv(&mut self, degats: i32);
}

impl Pilote for Personnage {
    fn perdre_pv(&mut self, degats: i32) {
        self.pv = 0.max(self.pv - degats);
    }
}

/// Comment un accident blesse un occupant (`blesser(victime, degats)` du Python) : la blessure grave et l'agonie
/// du combat. Les dés sont passés en premier, puisque l'appelant les prête déjà au moteur.
pub type Blesser<'a, P, B> = dyn FnMut(&mut Des, &mut P, i32) -> B + 'a;

/// La compétence du conducteur, plus la maniabilité du véhicule (à pied : l'Athlétisme, sans rien). Une compétence
/// qu'il n'a pas vaut 0.
pub fn valeur_pilotage<P: Soigneur + ?Sized>(fiche: &P, engin: Option<&Engin>, competence: &str) -> i32 {
    let valeur = fiche
        .valeur(if engin.is_some() {
            competence
        } else {
            "Athlétisme"
        })
        .unwrap_or(0);
    valeur + engin.map_or(0, Engin::maniabilite)
}

/// Ce qu'a donné une manœuvre risquée.
#[derive(Debug, Clone, PartialEq)]
pub struct RapportConduite<B> {
    pub conducteur: String,
    pub vehicule: String,
    pub test: Resultat,
    pub accident: Option<RapportAccident<B>>,
    /// Un véhicule capricieux : le moteur cale.
    pub cale: bool,
}

/// Une manœuvre risquée (12.2) : Pilotage plus la maniabilité. Maladresse : l'accident, ou, pour un véhicule
/// capricieux, le moteur qui cale.
///
/// L'accident touche le conducteur, puis ses `passagers` (en Python, `occupants or [conducteur]`).
pub fn piloter<P: Pilote + ?Sized, B>(
    des: &mut Des,
    conducteur: &mut P,
    engin: &mut Engin,
    difficulte: Difficulte,
    passagers: &mut [&mut P],
    blesser: Option<&mut Blesser<'_, P, B>>,
) -> Result<RapportConduite<B>, VehiculeImpossible> {
    let etat = engin.etat();
    if etat == EPAVE || etat == MOURANTE {
        return Err(VehiculeImpossible(format!(
            "{} ne peut plus avancer ({etat}).",
            engin.nom()
        )));
    }
    let test = tester(
        des,
        valeur_pilotage(conducteur, Some(&*engin), PILOTAGE),
        difficulte,
        false,
        0,
    );
    conducteur.cocher(PILOTAGE, &test);
    let mut rapport = RapportConduite {
        conducteur: conducteur.nom().to_string(),
        vehicule: engin.nom().to_string(),
        test,
        accident: None,
        cale: false,
    };
    if test.degre == Degre::Maladresse {
        if engin.modele.defaut_est(CAPRICIEUX) {
            rapport.cale = true;
        } else {
            let mut occupants: Vec<&mut P> = Vec::with_capacity(passagers.len() + 1);
            occupants.push(conducteur);
            occupants.extend(passagers.iter_mut().map(|p| &mut **p));
            rapport.accident = Some(accident(des, engin, &mut occupants, blesser));
        }
    }
    Ok(rapport)
}

/// Ce qu'un accident a fait à un occupant.
#[derive(Debug, Clone, PartialEq)]
pub struct Occupant<B> {
    pub qui: String,
    pub degats: i32,
    /// Ce qu'a rendu `blesser`, s'il y en avait un.
    pub blessure: Option<B>,
}

/// Ce qu'a donné un accident.
#[derive(Debug, Clone, PartialEq)]
pub struct RapportAccident<B> {
    pub vehicule: String,
    pub vitesse: &'static str,
    pub structure_perdue: i32,
    pub etat: &'static str,
    pub occupants: Vec<Occupant<B>>,
}

/// L'accident (12.5) : des dégâts à chaque occupant (l'armure protège) et à la structure. Sur un véhicule léger,
/// les occupants prennent 1d6 de plus.
///
/// `blesser(des, victime, degats)` applique les dégâts ; sans lui, ils sont seulement retirés des PV.
pub fn accident<P: Pilote + ?Sized, B>(
    des: &mut Des,
    engin: &mut Engin,
    occupants: &mut [&mut P],
    mut blesser: Option<&mut Blesser<'_, P, B>>,
) -> RapportAccident<B> {
    let vitesse = engin.vitesse();
    let (formule_occupant, formule_structure) = ACCIDENT
        .iter()
        .find(|(v, _, _)| *v == vitesse)
        .map_or(((1, 4), (1, 6)), |(_, o, s)| (*o, *s));
    let perte = engin.encaisser(lancer_des(des, formule_structure), false);
    let mut rapport = RapportAccident {
        vehicule: engin.nom().to_string(),
        vitesse,
        structure_perdue: perte,
        etat: engin.etat(),
        occupants: Vec::new(),
    };
    let leger = engin.modele.gabarit == "léger";
    for occupant in occupants.iter_mut() {
        let mut degats = lancer_des(des, formule_occupant);
        if leger {
            degats += des.lancer(6) as i32;
        }
        let degats = 0.max(degats - occupant.protection());
        let blessure = match blesser.as_deref_mut() {
            Some(blesser) => Some(blesser(des, &mut **occupant, degats)),
            None => {
                occupant.perdre_pv(degats);
                None
            }
        };
        rapport.occupants.push(Occupant {
            qui: occupant.nom().to_string(),
            degats,
            blessure,
        });
    }
    rapport
}

/// Ce qu'a donné une réparation.
#[derive(Debug, Clone, PartialEq)]
pub struct RapportReparation {
    pub reparateur: String,
    pub vehicule: String,
    pub test: Resultat,
    pub structure_rendue: i32,
    pub structure: i32,
}

/// Réparer (Artisanat), ou soigner une monture (Survie) : la table de la Médecine doublée, une fois par véhicule et
/// par demi-journée. Une épave ne se répare qu'en atelier.
pub fn reparer<S: Soigneur + ?Sized>(
    des: &mut Des,
    reparateur: &mut S,
    engin: &mut Engin,
    moment: Moment,
    atelier: bool,
) -> Result<RapportReparation, VehiculeImpossible> {
    let monture = engin.modele.monture;
    if engin.derniere_reparation == Some(moment) {
        return Err(VehiculeImpossible(format!(
            "{} a déjà été {} cette demi-journée.",
            engin.nom(),
            if monture { "soigné" } else { "réparé" }
        )));
    }
    if engin.structure >= engin.modele.structure_max() && engin.vitesse_perdue == 0 {
        return Err(VehiculeImpossible(format!(
            "{} n'a rien à {}.",
            engin.nom(),
            if monture { "soigner" } else { "réparer" }
        )));
    }
    if engin.etat() == EPAVE && !atelier {
        return Err(VehiculeImpossible(format!(
            "{} est une épave : seul un atelier peut la réparer.",
            engin.nom()
        )));
    }
    let competence = if monture { SOIGNER_MONTURE } else { REPARER };
    let difficulte = if atelier && !monture {
        Difficulte::Facile
    } else {
        Difficulte::Normale
    };
    let valeur = reparateur.valeur(competence).unwrap_or(0);
    let test = tester(des, valeur, difficulte, false, 0);
    reparateur.cocher(competence, &test);
    engin.derniere_reparation = Some(moment);
    let gain = if test.degre == Degre::Maladresse {
        -(des.lancer(6) as i32)
    } else {
        des_de_reparation(test.degre).map_or(0, |nombre| lancer_des(des, (nombre, 6)))
    };
    let avant = engin.structure;
    engin.structure = 0.max(engin.modele.structure_max().min(engin.structure + gain));
    if test.reussi() {
        engin.vitesse_perdue = 0; // les pneus changés, le moteur remis en état
    }
    Ok(RapportReparation {
        reparateur: reparateur.nom().to_string(),
        vehicule: engin.nom().to_string(),
        test,
        structure_rendue: engin.structure - avant,
        structure: engin.structure,
    })
}

// --- Lecture depuis un univers ou la bibliothèque ----------------------------------------------

/// Une modification de véhicule telle que l'écrivent un univers ou la bibliothèque.
#[derive(Deserialize)]
struct ModLue {
    nom: String,
    effet: String,
    #[serde(default)]
    valeur: Option<i32>,
    #[serde(default)]
    propriete: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    electronique: Option<bool>,
}

/// Relit une modification de véhicule (`mod_vehicule_depuis_dict`).
pub fn mod_vehicule_depuis_json(d: &Value) -> Result<ModVehicule, serde_json::Error> {
    let lue = ModLue::deserialize(d)?;
    Ok(ModVehicule {
        nom: lue.nom,
        effet: lue.effet,
        valeur: lue.valeur.unwrap_or(0),
        propriete: lue.propriete,
        description: lue.description.unwrap_or_default(),
        electronique: lue.electronique.unwrap_or(false),
    })
}

fn une_place() -> i32 {
    1
}

/// Un modèle tel que l'écrivent un univers ou la bibliothèque.
#[derive(Deserialize)]
struct VehiculeLu {
    nom: String,
    #[serde(rename = "type")]
    type_: String,
    gabarit: String,
    vitesse: String,
    maniabilite: i32,
    structure: i32,
    blindage: i32,
    #[serde(default = "une_place")]
    places: i32,
    #[serde(default)]
    proprietes: BTreeSet<String>,
    #[serde(default)]
    armes_montees: Vec<Dict>,
    #[serde(default)]
    systemes: Vec<String>,
    #[serde(default)]
    qualite: Qualite,
    #[serde(default)]
    modifications: Vec<Value>,
    #[serde(default)]
    defaut: Option<String>,
    #[serde(default)]
    fabricant: Option<String>,
    #[serde(default)]
    electronique: bool,
    #[serde(default)]
    monture: bool,
    #[serde(default)]
    categorie: String,
    #[serde(default)]
    effet: String,
    #[serde(default)]
    drones: Option<Dict>,
    #[serde(default)]
    utilitaires: Vec<String>,
    #[serde(default)]
    arme_integree: Option<String>,
    #[serde(default)]
    kamikaze: bool,
}

/// Relit un modèle (`vehicule_depuis_dict`). `modifications` : le catalogue, pour lire des modifications données
/// par leur nom.
pub fn vehicule_depuis_json(d: &Value, modifications: Option<&Dict>) -> Result<Vehicule, serde_json::Error> {
    let lu = VehiculeLu::deserialize(d)?;
    let mut mods = Vec::with_capacity(lu.modifications.len());
    for m in &lu.modifications {
        let fiche = match m {
            Value::Object(_) => m,
            Value::String(nom) => modifications.and_then(|c| c.get(nom)).ok_or_else(|| {
                serde_json::Error::custom(format!("Modification de véhicule inconnue « {nom} »."))
            })?,
            autre => {
                return Err(serde_json::Error::custom(format!(
                    "Modification de véhicule illisible : {autre}."
                )));
            }
        };
        mods.push(mod_vehicule_depuis_json(fiche)?);
    }
    Ok(Vehicule {
        nom: lu.nom,
        type_: lu.type_,
        gabarit: lu.gabarit,
        vitesse: lu.vitesse,
        maniabilite: lu.maniabilite,
        structure: lu.structure,
        blindage: lu.blindage,
        places: lu.places,
        proprietes: lu.proprietes,
        armes_montees: lu.armes_montees,
        systemes: lu.systemes,
        qualite: lu.qualite,
        modifications: mods,
        defaut: lu.defaut,
        fabricant: lu.fabricant,
        electronique: lu.electronique,
        monture: lu.monture,
        categorie: lu.categorie,
        effet: lu.effet,
        drones: lu.drones,
        utilitaires: lu.utilitaires,
        arme_integree: lu.arme_integree,
        kamikaze: lu.kamikaze,
    })
}

/// Une modification en JSON : le nom toujours, les autres clés seulement si elles ne sont pas vides.
fn mod_vehicule_vers_json(m: &ModVehicule) -> Value {
    let mut d = Map::new();
    d.insert("nom".into(), Value::from(m.nom.as_str()));
    if !m.effet.is_empty() {
        d.insert("effet".into(), Value::from(m.effet.as_str()));
    }
    if m.valeur != 0 {
        d.insert("valeur".into(), Value::from(m.valeur));
    }
    if let Some(propriete) = m.propriete.as_deref().filter(|p| !p.is_empty()) {
        d.insert("propriete".into(), Value::from(propriete));
    }
    if !m.description.is_empty() {
        d.insert("description".into(), Value::from(m.description.as_str()));
    }
    if m.electronique {
        d.insert("electronique".into(), Value::Bool(true));
    }
    Value::Object(d)
}

/// Un modèle en JSON (`vehicule_vers_dict`), dans l'ordre des clés de la 0.3.
pub fn vehicule_vers_json(v: &Vehicule) -> Value {
    let mut d = Map::new();
    d.insert("nom".into(), Value::from(v.nom.as_str()));
    d.insert("type".into(), Value::from(v.type_.as_str()));
    d.insert("gabarit".into(), Value::from(v.gabarit.as_str()));
    d.insert("vitesse".into(), Value::from(v.vitesse.as_str()));
    d.insert("maniabilite".into(), Value::from(v.maniabilite));
    d.insert("structure".into(), Value::from(v.structure));
    d.insert("blindage".into(), Value::from(v.blindage));
    d.insert("places".into(), Value::from(v.places));
    d.insert(
        "proprietes".into(),
        Value::Array(v.proprietes.iter().map(|p| Value::from(p.as_str())).collect()),
    );
    d.insert(
        "armes_montees".into(),
        Value::Array(v.armes_montees.iter().cloned().map(Value::Object).collect()),
    );
    d.insert(
        "systemes".into(),
        Value::Array(v.systemes.iter().map(|s| Value::from(s.as_str())).collect()),
    );
    d.insert("categorie".into(), Value::from(v.categorie.as_str()));
    if v.qualite != Qualite::Origine {
        d.insert("qualite".into(), Value::from(v.qualite.valeur()));
    }
    if !v.modifications.is_empty() {
        d.insert(
            "modifications".into(),
            Value::Array(v.modifications.iter().map(mod_vehicule_vers_json).collect()),
        );
    }
    if !v.utilitaires.is_empty() {
        d.insert(
            "utilitaires".into(),
            Value::Array(v.utilitaires.iter().map(|u| Value::from(u.as_str())).collect()),
        );
    }
    let texte = |t: &Option<String>| t.as_deref().filter(|t| !t.is_empty()).map(Value::from);
    let facultatives = [
        ("defaut", texte(&v.defaut)),
        ("fabricant", texte(&v.fabricant)),
        ("electronique", v.electronique.then_some(Value::Bool(true))),
        ("monture", v.monture.then_some(Value::Bool(true))),
        (
            "effet",
            (!v.effet.is_empty()).then(|| Value::from(v.effet.as_str())),
        ),
        (
            "drones",
            v.drones.clone().filter(|d| !d.is_empty()).map(Value::Object),
        ),
        ("arme_integree", texte(&v.arme_integree)),
        ("kamikaze", v.kamikaze.then_some(Value::Bool(true))),
    ];
    for (cle, valeur) in facultatives {
        if let Some(valeur) = valeur {
            d.insert(cle.into(), valeur);
        }
    }
    Value::Object(d)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::equipement::{ARMES_A_DISTANCE, CORPS_A_CORPS, Munitions, Portee, Propriete, Recharge};
    use crate::personnage::{CompetenceInconnue, creer_personnage};
    use crate::progression::tests::netrunner;
    use crate::temps::Periode;

    /// La fiche simplifiée d'un PNJ dans un combattant, telle que les tests Python la construisent
    /// (`Combattant(FichePnj(nom, combat=45, pv_max_base=10, competences=…), "pnj")`) : une compétence absente vaut
    /// `combat` pour le combat, 25 sinon ; un PNJ ne coche rien ; son armure le protège.
    #[derive(Debug, Clone)]
    pub(crate) struct PnjDeTest {
        pub nom: String,
        pub combat: i32,
        pub competences: IndexMap<String, i32>,
        pub pv: i32,
        pub protection: i32,
    }

    impl Soigneur for PnjDeTest {
        fn nom(&self) -> &str {
            &self.nom
        }

        fn valeur(&self, competence: &str) -> Result<i32, CompetenceInconnue> {
            // La Perception (25) et toute autre compétence valent 25, comme `competence_defaut`.
            Ok(self.competences.get(competence).copied().unwrap_or(
                if [CORPS_A_CORPS, ARMES_A_DISTANCE, "Esquive"].contains(&competence) {
                    self.combat
                } else {
                    25
                },
            ))
        }
    }

    impl Pilote for PnjDeTest {
        fn protection(&self) -> i32 {
            self.protection
        }

        fn perdre_pv(&mut self, degats: i32) {
            self.pv = 0.max(self.pv - degats);
        }
    }

    /// Un PNJ avec ces compétences, combat 45, 10 PV.
    pub(crate) fn pnj(nom: &str, competences: &[(&str, i32)]) -> PnjDeTest {
        PnjDeTest {
            nom: nom.to_string(),
            combat: 45,
            competences: competences.iter().map(|(c, v)| (c.to_string(), *v)).collect(),
            pv: 10,
            protection: 0,
        }
    }

    /// `pilote()` des tests Python : Pilotage 50.
    pub(crate) fn pilote(nom: &str) -> PnjDeTest {
        pnj(nom, &[("Pilotage", 50)])
    }

    pub(crate) fn voiture() -> Vehicule {
        Vehicule {
            places: 4,
            ..Vehicule::nouveau("Voiture", "terrestre", "moyen", "rapide", 0, 30, 2)
        }
    }

    pub(crate) fn moto() -> Vehicule {
        Vehicule {
            places: 2,
            ..Vehicule::nouveau("Moto", "terrestre", "léger", "très rapide", 10, 15, 1)
        }
    }

    pub(crate) fn cheval() -> Vehicule {
        Vehicule {
            places: 2,
            monture: true,
            ..Vehicule::nouveau("Cheval", "terrestre", "léger", "rapide", 10, 15, 0)
        }
    }

    fn turbo() -> ModVehicule {
        ModVehicule::nouvelle("Turbo", "moteur", 1)
    }

    fn suspensions() -> ModVehicule {
        ModVehicule::nouvelle("Suspensions sport", "châssis", 5)
    }

    pub(crate) fn kit_nitro() -> ModVehicule {
        ModVehicule::nouvelle("Kit nitro", "nitro", 10)
    }

    pub(crate) fn pneus() -> ModVehicule {
        ModVehicule {
            propriete: Some("tout-terrain".into()),
            ..ModVehicule::nouvelle("Pneus tout-terrain", "propriété", 0)
        }
    }

    const MATIN: Moment = Moment {
        jour: 1,
        periode: Periode::Matin,
    };

    fn avec(v: Vehicule, qualite: Qualite, modifications: Vec<ModVehicule>) -> Vehicule {
        Vehicule {
            qualite,
            modifications,
            ..v
        }
    }

    fn use_avec(v: Vehicule, defaut: &str) -> Vehicule {
        Vehicule {
            qualite: Qualite::Use,
            defaut: Some(defaut.into()),
            ..v
        }
    }

    // --- La fiche et la qualité -----------------------------------------------------------------

    #[test]
    fn les_bornes_du_gabarit() {
        for v in [voiture(), moto(), cheval()] {
            assert_eq!(verifier_vehicule(&v, false), Vec::<String>::new());
        }
        let erreurs = verifier_vehicule(
            &Vehicule::nouveau("Char-scooter", "terrestre", "léger", "lente", 5, 80, 9),
            false,
        );
        assert!(erreurs.iter().any(|e| e.contains("structure va de 10 à 20")));
        assert!(erreurs.iter().any(|e| e.contains("blindage va de 0 à 2")));
        assert!(erreurs.iter().any(|e| e.contains("maniabilité")));
    }

    #[test]
    fn qualite_et_modifications() {
        let cas: Vec<(Vehicule, Option<&str>)> = vec![
            (
                avec(voiture(), Qualite::Personnalise, vec![turbo(), suspensions()]),
                None,
            ),
            (
                avec(voiture(), Qualite::Origine, vec![turbo(), suspensions()]),
                Some("1 emplacement"),
            ),
            (
                avec(
                    voiture(),
                    Qualite::Unique,
                    vec![turbo(), ModVehicule::nouvelle("Reprog", "moteur", 1)],
                ),
                Some("Plafond"),
            ),
            (
                avec(voiture(), Qualite::Personnalise, vec![turbo(), turbo()]),
                Some("une fois"),
            ),
            (
                Vehicule {
                    qualite: Qualite::Use,
                    ..voiture()
                },
                Some("défaut"),
            ),
            (use_avec(voiture(), "capricieux"), None),
            (
                Vehicule {
                    defaut: Some("capricieux".into()),
                    ..voiture()
                },
                Some("Seul un véhicule usé"),
            ),
            (
                avec(cheval(), Qualite::Origine, vec![kit_nitro()]),
                Some("ne va pas sur une monture"),
            ),
            (
                avec(
                    voiture(),
                    Qualite::Origine,
                    vec![ModVehicule::nouvelle("Turbo fou", "moteur", 2)],
                ),
                Some("vaut 1"),
            ),
        ];
        for (vehicule, erreur) in cas {
            let erreurs = verifier_vehicule(&vehicule, false);
            match erreur {
                None => assert_eq!(erreurs, Vec::<String>::new()),
                Some(attendue) => assert!(erreurs.iter().any(|e| e.contains(attendue)), "{erreurs:?}"),
            }
        }
    }

    /// Les messages relevés avec le vrai Python (`verifier_vehicule`), mot pour mot et dans le même ordre.
    #[test]
    fn les_messages_de_la_fiche_mot_pour_mot() {
        let mods = |liste: &[(&str, &str, i32, Option<&str>)]| -> Vec<ModVehicule> {
            liste
                .iter()
                .map(|(nom, effet, valeur, propriete)| ModVehicule {
                    propriete: propriete.map(str::to_string),
                    ..ModVehicule::nouvelle(nom, effet, *valeur)
                })
                .collect()
        };
        let cas: Vec<(Vehicule, bool, Vec<&str>)> = vec![
            (
                Vehicule::nouveau("Char-scooter", "terrestre", "léger", "lente", 5, 80, 9),
                false,
                vec![
                    "En gabarit léger, la structure va de 10 à 20.",
                    "En gabarit léger, le blindage va de 0 à 2.",
                    "La maniabilité vaut −10, 0 ou +10.",
                ],
            ),
            (
                Vehicule::nouveau("X", "sous-marin", "titan", "lente", 0, 10, 0),
                false,
                vec!["Gabarit inconnu « titan »."],
            ),
            (
                Vehicule {
                    qualite: Qualite::Use,
                    modifications: mods(&[("A", "nitro", 10, None), ("A", "moteur", 1, None)]),
                    ..Vehicule::nouveau("X", "sous-marin", "léger", "supersonique", 0, 10, 0)
                },
                false,
                vec![
                    "Vitesse inconnue « supersonique ».",
                    "Type inconnu « sous-marin ».",
                    "Un véhicule usé a un défaut, parmi : moteur fatigué, direction molle, carrosserie rouillée, \
                     capricieux.",
                    "Un véhicule usé a 0 emplacement(s) de modification, pas 2.",
                    "Une modification ne se pose qu'une fois par véhicule.",
                ],
            ),
            (
                Vehicule {
                    qualite: Qualite::Legendaire,
                    ..Vehicule::nouveau("X", "terrestre", "léger", "lente", 0, 10, 0)
                },
                true,
                vec!["Un véhicule légendaire s'écrit à la main : il ne peut pas être généré."],
            ),
            (
                Vehicule {
                    monture: true,
                    qualite: Qualite::Unique,
                    modifications: mods(&[
                        ("N", "nitro", 10, None),
                        ("B", "blindage", 3, None),
                        ("P", "propriété", 0, Some("x")),
                        ("Q", "propriété", 0, Some("y")),
                    ]),
                    ..Vehicule::nouveau("C", "terrestre", "léger", "lente", 0, 10, 0)
                },
                false,
                vec![
                    "Un véhicule unique a 3 emplacement(s) de modification, pas 4.",
                    "« N » : l'effet « nitro » ne va pas sur une monture.",
                    "« B » : une modification blindage vaut 1.",
                    "Plafond : blindage 2 au plus.",
                    "Plafond : propriété 1 au plus.",
                ],
            ),
        ];
        for (vehicule, generee, attendu) in cas {
            assert_eq!(verifier_vehicule(&vehicule, generee), attendu);
        }
    }

    #[test]
    fn les_modifications_et_les_defauts_changent_la_fiche() {
        let turbo = avec(voiture(), Qualite::Personnalise, vec![turbo(), suspensions()]);
        assert_eq!((turbo.cran(), turbo.maniabilite_totale()), (3, 5));
        assert_eq!(use_avec(voiture(), "moteur fatigué").cran(), 1);
        assert_eq!(use_avec(voiture(), "carrosserie rouillée").structure_max(), 25);
        let pneus = avec(voiture(), Qualite::Origine, vec![pneus()]);
        assert!(pneus.proprietes_totales().contains("tout-terrain"));
    }

    // --- L'état, l'accident, la réparation --------------------------------------------------------

    #[test]
    fn endommage_puis_epave() {
        let mut e = Engin::nouveau(voiture());
        assert_eq!((e.etat(), e.vitesse(), e.maniabilite()), (INTACT, "rapide", 0));
        assert_eq!(e.encaisser(17, true), 15); // le blindage en arrête 2
        assert_eq!(
            (e.etat(), e.vitesse(), e.maniabilite()),
            (ENDOMMAGE, "moyenne", -10)
        );
        e.encaisser(50, true);
        assert!(e.etat() == EPAVE && e.structure == 0);
        assert_eq!(Engin::avec_structure(cheval(), 0).etat(), MOURANTE);
    }

    #[test]
    fn accident_d_une_moto() {
        let mut e = Engin::nouveau(moto());
        // Le blouson (protection 1) que le test Python lui fait porter.
        let mut occupant = PnjDeTest {
            protection: 1,
            ..pilote("Pilote")
        };
        // Très rapide : 4d6 de structure (4), 3d6 aux occupants, +1d6 sur un véhicule léger (4), moins l'armure.
        let mut des = Des::truques(&[1, 1, 1, 1, 1, 1, 1, 1]);
        let r = accident::<_, ()>(&mut des, &mut e, &mut [&mut occupant], None);
        assert_eq!(
            (r.vitesse, r.structure_perdue, e.structure),
            ("très rapide", 4, 11)
        );
        assert_eq!(r.occupants[0].degats, 3);
        assert_eq!(occupant.pv, 7);
    }

    #[test]
    fn un_accident_blesse_par_la_fonction_donnee() {
        let mut e = Engin::nouveau(voiture());
        let (mut a, mut b) = (pilote("Conductrice"), pilote("Passager"));
        // Rapide : 3d6 à la structure (6), 2d6 à chaque occupant (2, puis 4) ; `blesser` lance un dé de plus.
        let mut des = Des::truques(&[2, 2, 2, 1, 1, 5, 2, 2, 3]);
        let mut vus = Vec::new();
        let mut blesser = |des: &mut Des, victime: &mut PnjDeTest, degats: i32| {
            vus.push(victime.nom.clone());
            victime.pv -= degats;
            des.lancer(6)
        };
        let r = accident(&mut des, &mut e, &mut [&mut a, &mut b], Some(&mut blesser));
        assert_eq!(r.structure_perdue, 6);
        assert_eq!(
            r.occupants
                .iter()
                .map(|o| (o.qui.as_str(), o.degats, o.blessure))
                .collect::<Vec<_>>(),
            [("Conductrice", 2, Some(5)), ("Passager", 4, Some(3))]
        );
        assert_eq!((a.pv, b.pv), (8, 6));
        assert_eq!(vus, ["Conductrice", "Passager"]);
    }

    #[test]
    fn piloter_et_la_maladresse() {
        let mut conducteur = pilote("Pilote");
        let r = piloter::<_, ()>(
            &mut Des::truques(&[40]),
            &mut conducteur,
            &mut Engin::nouveau(moto()),
            Difficulte::Difficile,
            &mut [],
            None,
        )
        .unwrap();
        assert!(r.test.valeur == 50 + 10 - 20 && r.accident.is_none());
        let r = piloter::<_, ()>(
            &mut Des::truques(&[100, 1, 1, 1, 1, 1, 1, 1, 1]),
            &mut conducteur,
            &mut Engin::nouveau(moto()),
            Difficulte::Normale,
            &mut [],
            None,
        )
        .unwrap();
        assert!(r.accident.is_some());
        let mut capricieuse = Engin::nouveau(use_avec(voiture(), "capricieux"));
        let r = piloter::<_, ()>(
            &mut Des::truques(&[100]),
            &mut conducteur,
            &mut capricieuse,
            Difficulte::Normale,
            &mut [],
            None,
        )
        .unwrap();
        assert!(r.cale && r.accident.is_none());
        let erreur = piloter::<_, ()>(
            &mut Des::truques(&[]),
            &mut conducteur,
            &mut Engin::avec_structure(voiture(), 0),
            Difficulte::Normale,
            &mut [],
            None,
        )
        .unwrap_err();
        assert!(erreur.0.contains("épave"));
    }

    #[test]
    fn reparer() {
        let mut mecano = pnj("Mécano", &[("Artisanat", 50)]);
        let mut e = Engin::avec_structure(voiture(), 10);
        // En atelier : Facile (70). 50 : réussite, 1d6 = 4.
        let r = super::reparer(&mut Des::truques(&[50, 4]), &mut mecano, &mut e, MATIN, true).unwrap();
        assert_eq!((r.test.valeur, r.structure_rendue, e.structure), (70, 4, 14));
        let erreur = super::reparer(&mut Des::truques(&[]), &mut mecano, &mut e, MATIN, false).unwrap_err();
        assert!(erreur.0.contains("déjà"));
        let mut epave = Engin::avec_structure(voiture(), 0);
        let erreur =
            super::reparer(&mut Des::truques(&[]), &mut mecano, &mut epave, MATIN, false).unwrap_err();
        assert!(erreur.0.contains("atelier"));
        // Une maladresse fait perdre 1d6
        let apres_midi = Moment::new(1, Periode::ApresMidi);
        let r = super::reparer(
            &mut Des::truques(&[100, 3]),
            &mut mecano,
            &mut e,
            apres_midi,
            false,
        )
        .unwrap();
        assert_eq!(r.structure_rendue, -3);
    }

    #[test]
    fn une_monture_se_soigne_avec_la_survie() {
        let mut palefrenier = pnj("Palefrenier", &[("Survie", 60)]);
        let mut cheval = Engin::avec_structure(cheval(), 5);
        let r = super::reparer(
            &mut Des::truques(&[20, 2, 3]),
            &mut palefrenier,
            &mut cheval,
            MATIN,
            true,
        )
        .unwrap();
        assert_eq!(r.test.valeur, 60); // pas d'atelier pour une monture : Normale
        assert_eq!(r.structure_rendue, 5); // réussite majeure : 2d6
    }

    #[test]
    fn rien_a_reparer_et_les_pneus_changes() {
        let mut mecano = pnj("Mécano", &[("Artisanat", 50)]);
        let mut neuve = Engin::nouveau(voiture());
        let erreur =
            super::reparer(&mut Des::truques(&[]), &mut mecano, &mut neuve, MATIN, false).unwrap_err();
        assert_eq!(erreur.0, "Voiture n'a rien à réparer.");
        neuve.vitesse_perdue = 1;
        let r = super::reparer(&mut Des::truques(&[30, 2]), &mut mecano, &mut neuve, MATIN, false).unwrap();
        assert!(r.test.reussi() && neuve.vitesse_perdue == 0 && r.structure_rendue == 0);
    }

    #[test]
    fn un_personnage_pilote_coche_et_perd_ses_pv() {
        let mut kaito = creer_personnage(&netrunner()).unwrap();
        let pv = kaito.pv;
        let pilotage = kaito.valeur("Pilotage").unwrap();
        let r = piloter::<_, ()>(
            &mut Des::truques(&[5]),
            &mut kaito,
            &mut Engin::nouveau(moto()),
            Difficulte::Normale,
            &mut [],
            None,
        )
        .unwrap();
        assert_eq!(r.test.valeur, pilotage + 10);
        assert!(kaito.competences_cochees.contains("Pilotage"));
        // Une moto très rapide : 4d6 à la structure, 3d6 + 1d6 à Kaito, sans armure.
        let mut des = Des::truques(&[100, 1, 1, 1, 1, 2, 2, 2, 2]);
        let r = piloter::<_, ()>(
            &mut des,
            &mut kaito,
            &mut Engin::nouveau(moto()),
            Difficulte::Normale,
            &mut [],
            None,
        )
        .unwrap();
        assert_eq!(r.accident.unwrap().occupants[0].degats, 8);
        assert_eq!(kaito.pv, pv - 8);
    }

    // --- Les systèmes défensifs, une fois par scène -------------------------------------------------

    #[test]
    fn un_systeme_une_fois_par_scene() {
        let mut e = Engin::nouveau(Vehicule {
            systemes: vec![LANCE_FUMIGENES.into()],
            ..voiture()
        });
        e.utiliser(LANCE_FUMIGENES).unwrap();
        assert_eq!(
            e.utiliser(LANCE_FUMIGENES).unwrap_err().0,
            "Lance-fumigènes : déjà utilisé dans cette scène."
        );
        assert_eq!(e.utiliser(LEURRES).unwrap_err().0, "Voiture n'a pas de leurres.");
        e.nitro_utilisee = true;
        e.coupe = 1;
        e.nouvelle_scene();
        assert!(!e.nitro_utilisee && e.coupe == 0 && e.systemes_utilises.is_empty());
        e.utiliser(LANCE_FUMIGENES).unwrap();
    }

    // --- L'armement (test_armement.py) ------------------------------------------------------------

    fn pistolet() -> Arme {
        Arme {
            munitions: Some(Munitions::nouvelles(12, Recharge::Mineure)),
            ..Arme::nouvelle("Pistolet", ARMES_A_DISTANCE, "2d6", Portee::Courte)
        }
    }

    fn fusil() -> Arme {
        Arme {
            munitions: Some(Munitions::nouvelles(30, Recharge::Simple)),
            ..Arme::nouvelle("Fusil", ARMES_A_DISTANCE, "2d6+2", Portee::Longue)
        }
    }

    fn armes() -> IndexMap<String, Arme> {
        let mitrailleuse = Arme {
            munitions: Some(Munitions::nouvelles(100, Recharge::Simple)),
            proprietes: [Propriete::Perforante].into(),
            montee: true,
            ..Arme::nouvelle("Mitrailleuse lourde", ARMES_A_DISTANCE, "3d6", Portee::Longue)
        };
        let lance_roquettes = Arme {
            zone: Some("moyenne".into()),
            ..Arme::nouvelle("Lance-roquettes", ARMES_A_DISTANCE, "6d6", Portee::Longue)
        };
        let grenade = Arme {
            zone: Some("moyenne".into()),
            usage_unique: true,
            ..Arme::nouvelle("Grenade à fragmentation", ARMES_A_DISTANCE, "4d6", Portee::Courte)
        };
        [pistolet(), fusil(), mitrailleuse, lance_roquettes, grenade]
            .into_iter()
            .map(|a| (a.nom.clone(), a))
            .collect()
    }

    fn monte(tourelle: &str, arme: &str) -> Dict {
        let mut d = Dict::new();
        d.insert("tourelle".into(), Value::from(tourelle));
        d.insert("arme".into(), Value::from(arme));
        d
    }

    fn blinde() -> Vehicule {
        Vehicule {
            places: 8,
            electronique: true,
            armes_montees: vec![monte("lourde", "Mitrailleuse lourde"), monte("légère", "Fusil")],
            systemes: vec!["Lance-fumigènes".into()],
            ..Vehicule::nouveau("Blindé", "terrestre", "lourd", "moyenne", -10, 50, 6)
        }
    }

    fn drone() -> Vehicule {
        Vehicule {
            places: 0,
            electronique: true,
            armes_montees: vec![monte("légère", "Pistolet")],
            ..Vehicule::nouveau("Drone de combat", "aérien", "drone", "rapide", 10, 10, 1)
        }
    }

    #[test]
    fn l_armement_d_un_vehicule() {
        let mut drones = Dict::new();
        drones.insert("nombre".into(), Value::from(2));
        drones.insert("modele".into(), Value::from("Drone de combat"));
        let cas: Vec<(Vehicule, Option<&str>)> = vec![
            (blinde(), None),
            (drone(), None),
            (
                Vehicule {
                    armes_montees: vec![monte("lourde", "Mitrailleuse lourde")],
                    ..voiture()
                },
                Some("Pas de tourelle lourde"),
            ),
            (
                Vehicule {
                    armes_montees: vec![monte("légère", "Mitrailleuse lourde")],
                    ..voiture()
                },
                Some("tourelle lourde"),
            ),
            (
                Vehicule {
                    armes_montees: vec![monte("légère", "Fusil"); 2],
                    ..voiture()
                },
                Some("points d'emport"),
            ),
            (
                Vehicule {
                    modifications: vec![ModVehicule::nouvelle(
                        "Tourelle télécommandée",
                        "support d'arme",
                        1,
                    )],
                    armes_montees: vec![monte("légère", "Fusil"); 2],
                    ..voiture()
                },
                None,
            ),
            (
                Vehicule {
                    armes_montees: vec![monte("légère", "Pistolet")],
                    ..moto()
                },
                Some("points d'emport"),
            ),
            (
                Vehicule {
                    systemes: vec!["Bouclier d'énergie".into()],
                    ..blinde()
                },
                Some("Système défensif inconnu"),
            ),
            (
                Vehicule {
                    drones: Some(drones),
                    ..blinde()
                },
                Some("baie à drones"),
            ),
            (
                Vehicule {
                    arme_integree: Some("Grenade à fragmentation".into()),
                    ..voiture()
                },
                Some("Seul un drone"),
            ),
        ];
        let armes = armes();
        for (vehicule, erreur) in cas {
            let erreurs = verifier_armement(&vehicule, &armes);
            match erreur {
                None => assert_eq!(erreurs, Vec::<String>::new(), "{}", vehicule.nom),
                Some(attendue) => assert!(erreurs.iter().any(|e| e.contains(attendue)), "{erreurs:?}"),
            }
        }
    }

    #[test]
    fn les_messages_de_l_armement_mot_pour_mot() {
        let mut bizarre = monte("moyenne", "Pistolet");
        bizarre.remove("tourelle");
        let v = Vehicule {
            armes_montees: vec![
                monte("légère", "Canon à eau"),
                bizarre,
                monte("légère", "Couteau"),
            ],
            arme_integree: Some("Charge".into()),
            kamikaze: true,
            ..Vehicule::nouveau("Drone fou", "aérien", "drone", "rapide", 10, 10, 1)
        };
        let mut armes = armes();
        armes.insert(
            "Couteau".into(),
            Arme::nouvelle("Couteau", CORPS_A_CORPS, "1d4", Portee::Contact),
        );
        assert_eq!(
            verifier_armement(&v, &armes),
            [
                "3 armes montées, pour 1 points d'emport au plus.",
                "Arme montée inconnue « Canon à eau ».",
                "Tourelle inconnue « None » : légère ou lourde.",
                "« Couteau » : une tourelle porte une arme à distance.",
                "Arme intégrée inconnue « Charge ».",
            ]
        );
    }

    // --- Le JSON de la 0.3 -------------------------------------------------------------------------

    /// Relevé avec le vrai Python : `json.dumps(vehicule_vers_dict(v), ensure_ascii=False)` pour une voiture
    /// unique, rouillée… (voir `jsons_de_la_0_3`).
    const VOITURE_COMPLETE: &str = r#"{"nom": "Berline", "type": "terrestre", "gabarit": "moyen", "vitesse": "rapide", "maniabilite": 0, "structure": 30, "blindage": 2, "places": 4, "proprietes": ["amphibie", "tout-terrain"], "armes_montees": [{"tourelle": "légère", "arme": "Fusil"}], "systemes": ["Leurres"], "categorie": "voitures", "qualite": "unique", "modifications": [{"nom": "Turbo", "effet": "moteur", "valeur": 1}, {"nom": "Pneus", "effet": "propriété", "propriete": "tout-terrain", "description": "Crantés", "electronique": true}], "utilitaires": ["treuil"], "fabricant": "Arasaka", "electronique": true, "drones": {"nombre": 1}}"#;
    const DRONE_JSON: &str = r#"{"nom": "Guêpe", "type": "aérien", "gabarit": "drone", "vitesse": "rapide", "maniabilite": 10, "structure": 5, "blindage": 0, "places": 0, "proprietes": [], "armes_montees": [], "systemes": [], "categorie": "", "qualite": "usé", "defaut": "capricieux", "effet": "explose", "arme_integree": "Charge", "kamikaze": true}"#;
    const ENGIN_SAUVE: &str = r#"{"nom": "Berline", "structure": 9, "vitesse_perdue": 1, "nitro_utilisee": true, "derniere_reparation": {"jour": 3, "periode": "après-midi"}}"#;

    /// Le JSON comme Python l'écrit (`json.dumps` : « , » et « : » suivis d'une espace).
    fn texte_python_de(valeur: &Value) -> String {
        let mut texte = String::new();
        ecrire(valeur, &mut texte);
        texte
    }

    fn ecrire(valeur: &Value, texte: &mut String) {
        match valeur {
            Value::Array(liste) => {
                texte.push('[');
                for (i, v) in liste.iter().enumerate() {
                    if i > 0 {
                        texte.push_str(", ");
                    }
                    ecrire(v, texte);
                }
                texte.push(']');
            }
            Value::Object(d) => {
                texte.push('{');
                for (i, (cle, v)) in d.iter().enumerate() {
                    if i > 0 {
                        texte.push_str(", ");
                    }
                    texte.push_str(&Value::from(cle.as_str()).to_string());
                    texte.push_str(": ");
                    ecrire(v, texte);
                }
                texte.push('}');
            }
            autre => texte.push_str(&autre.to_string()),
        }
    }

    #[test]
    fn jsons_de_la_0_3() {
        let mut drones = Dict::new();
        drones.insert("nombre".into(), Value::from(1));
        let berline = Vehicule {
            places: 4,
            proprietes: ["tout-terrain".to_string(), "amphibie".to_string()].into(),
            armes_montees: vec![monte("légère", "Fusil")],
            systemes: vec!["Leurres".into()],
            qualite: Qualite::Unique,
            modifications: vec![
                turbo(),
                ModVehicule {
                    propriete: Some("tout-terrain".into()),
                    description: "Crantés".into(),
                    electronique: true,
                    ..ModVehicule::nouvelle("Pneus", "propriété", 0)
                },
            ],
            fabricant: Some("Arasaka".into()),
            electronique: true,
            categorie: "voitures".into(),
            drones: Some(drones),
            utilitaires: vec!["treuil".into()],
            ..Vehicule::nouveau("Berline", "terrestre", "moyen", "rapide", 0, 30, 2)
        };
        assert_eq!(texte_python_de(&vehicule_vers_json(&berline)), VOITURE_COMPLETE);
        let guepe = Vehicule {
            places: 0,
            qualite: Qualite::Use,
            defaut: Some("capricieux".into()),
            effet: "explose".into(),
            arme_integree: Some("Charge".into()),
            kamikaze: true,
            ..Vehicule::nouveau("Guêpe", "aérien", "drone", "rapide", 10, 5, 0)
        };
        assert_eq!(texte_python_de(&vehicule_vers_json(&guepe)), DRONE_JSON);
        // Relus, ils se réécrivent à l'identique.
        for (texte, modele) in [(VOITURE_COMPLETE, &berline), (DRONE_JSON, &guepe)] {
            let relu = vehicule_depuis_json(&serde_json::from_str(texte).unwrap(), None).unwrap();
            assert_eq!(&relu, modele);
        }
        // Le véhicule du personnage, dans la sauvegarde.
        let mut engin = Engin::avec_structure(berline.clone(), 9);
        engin.vitesse_perdue = 1;
        engin.nitro_utilisee = true;
        engin.derniere_reparation = Some(Moment::new(3, Periode::ApresMidi));
        assert_eq!(texte_python_de(&engin.vers_json()), ENGIN_SAUVE);
        let catalogue: IndexMap<String, Vehicule> = [("Berline".to_string(), berline.clone())].into();
        let relu = Engin::depuis_json(&serde_json::from_str(ENGIN_SAUVE).unwrap(), &catalogue).unwrap();
        assert_eq!(relu, engin);
        let neuf = Engin::nouveau(berline);
        assert_eq!(
            texte_python_de(&neuf.vers_json()),
            r#"{"nom": "Berline", "structure": 30}"#
        );
        let sans_structure = serde_json::json!({"nom": "Berline"});
        assert_eq!(Engin::depuis_json(&sans_structure, &catalogue).unwrap(), neuf);
        assert!(Engin::depuis_json(&serde_json::json!({"nom": "Char"}), &catalogue).is_err());
    }

    #[test]
    fn les_modifications_se_lisent_par_leur_nom() {
        let catalogue = serde_json::json!({
            "Turbo": {"nom": "Turbo", "effet": "moteur", "valeur": 1, "description": "Plus vite", "propriete": null}
        });
        let d = serde_json::json!({
            "nom": "Voiture", "type": "terrestre", "gabarit": "moyen", "vitesse": "rapide", "maniabilite": 0,
            "structure": 30, "blindage": 2, "qualite": "personnalisé",
            "modifications": ["Turbo", {"nom": "Kit nitro", "effet": "nitro", "valeur": 10}]
        });
        let v = vehicule_depuis_json(&d, catalogue.as_object()).unwrap();
        assert_eq!(v.places, 1);
        assert_eq!(
            v.modifications,
            [
                ModVehicule {
                    description: "Plus vite".into(),
                    ..turbo()
                },
                kit_nitro()
            ]
        );
        assert!(v.nitro() && v.cran() == 3);
        assert!(vehicule_depuis_json(&d, None).is_err());
    }
}
