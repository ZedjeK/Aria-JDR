//! Le personnage : caractéristiques, valeurs dérivées, compétences et création.
//!
//! Référence : REGLES.md, sections 3 (caractéristiques), 4 (compétences) et 5 (création). Les compétences sont
//! désignées par leur nom de socle (« Technologie »), jamais par leur nom d'univers (« Piratage ») : l'habillage ne
//! sert qu'à l'affichage.
//!
//! La fiche s'écrit en JSON comme celle du moteur Python de la 0.3 (mêmes champs, mêmes valeurs), pour que les
//! campagnes de la 0.3 se reprennent telles quelles. Les champs que la 0.3 gardait en dictionnaire libre (implants,
//! inventaire, missions, dettes, commandes) restent des objets JSON, lus par les modules qui s'en servent.

use std::collections::BTreeSet;

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;

use crate::sante_mentale::Trouble;
use crate::temps::Moment;

/// Un objet JSON, comme un `dict` de la 0.3.
pub type Dict = Map<String, Value>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Caracteristique {
    Force,
    Constitution,
    Dexterite,
    Intelligence,
    Volonte,
    Presence,
}

impl Caracteristique {
    pub const TOUTES: [Caracteristique; 6] = [
        Caracteristique::Force,
        Caracteristique::Constitution,
        Caracteristique::Dexterite,
        Caracteristique::Intelligence,
        Caracteristique::Volonte,
        Caracteristique::Presence,
    ];

    pub fn libelle(self) -> &'static str {
        match self {
            Caracteristique::Force => "Force",
            Caracteristique::Constitution => "Constitution",
            Caracteristique::Dexterite => "Dextérité",
            Caracteristique::Intelligence => "Intelligence",
            Caracteristique::Volonte => "Volonté",
            Caracteristique::Presence => "Présence",
        }
    }

    /// Le nom en minuscules, sans accent, tel qu'il s'écrit dans les sauvegardes (`dexterite`).
    pub fn valeur(self) -> &'static str {
        match self {
            Caracteristique::Force => "force",
            Caracteristique::Constitution => "constitution",
            Caracteristique::Dexterite => "dexterite",
            Caracteristique::Intelligence => "intelligence",
            Caracteristique::Volonte => "volonte",
            Caracteristique::Presence => "presence",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUTES.into_iter().find(|c| c.valeur() == valeur)
    }
}

// Règles de création (REGLES.md 5) et plafonds (REGLES.md 6).
pub const POINTS_CARACTERISTIQUES: i32 = 300;
pub const CARACTERISTIQUE_MIN_CREATION: i32 = 20;
pub const CARACTERISTIQUE_MAX_CREATION: i32 = 80;
pub const CARACTERISTIQUE_MAX: i32 = 90;
pub const NB_COMPETENCES_PARCOURS: usize = 8;
pub const POINTS_PARCOURS: i32 = 300;
pub const POINTS_PERSONNELS: i32 = 100;
pub const PLAFOND_CREATION: i32 = 75;
pub const PLAFOND_MAGIE_CREATION: i32 = 50;
pub const PLAFOND_COMPETENCE: i32 = 95;
pub const MAGIE: &str = "Magie";
pub const MALUS_BLESSURE_GRAVE: i32 = -20;

/// L'expérience de départ (REGLES.md 5) : ce qu'un personnage sait et possède en commençant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cran {
    pub nom: &'static str,
    pub points_personnels: i32,
    /// Le plafond d'une compétence à la création.
    pub plafond: i32,
    pub plafond_magie: i32,
    /// Les pièces d'équipement au-dessus du départ ordinaire.
    pub pieces: i32,
    /// Les paliers d'argent en plus.
    pub paliers: i32,
}

pub const DEBUTANT: &str = "débutant";
pub const AGUERRI: &str = "aguerri";
pub const VETERAN: &str = "vétéran";

pub const CRANS: [Cran; 3] = [
    Cran {
        nom: DEBUTANT,
        points_personnels: POINTS_PERSONNELS,
        plafond: PLAFOND_CREATION,
        plafond_magie: PLAFOND_MAGIE_CREATION,
        pieces: 0,
        paliers: 0,
    },
    Cran {
        nom: AGUERRI,
        points_personnels: 200,
        plafond: 85,
        plafond_magie: 60,
        pieces: 1,
        paliers: 1,
    },
    Cran {
        nom: VETERAN,
        points_personnels: 300,
        plafond: 90,
        plafond_magie: 65,
        pieces: 2,
        paliers: 2,
    },
];

/// Le cran qui porte ce nom.
pub fn cran(nom: &str) -> Option<&'static Cran> {
    CRANS.iter().find(|c| c.nom == nom)
}

/// L'état physique d'un personnage (REGLES.md 7.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Etat {
    #[default]
    Actif,
    Inconscient,
    /// À 0 PV : test de Constitution à chaque fin de round.
    Mourant,
    /// À 0 PV mais stabilisé : ne risque plus de mourir.
    Stable,
    Mort,
}

impl Etat {
    pub fn valeur(self) -> &'static str {
        match self {
            Etat::Actif => "actif",
            Etat::Inconscient => "inconscient",
            Etat::Mourant => "mourant",
            Etat::Stable => "stable",
            Etat::Mort => "mort",
        }
    }
}

/// La définition d'une compétence : son nom de socle, son domaine et sa base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefCompetence {
    pub nom: String,
    pub domaine: String,
    /// `None` : la base se calcule à partir des caractéristiques (Esquive).
    pub base: Option<i32>,
    pub description: String,
}

impl DefCompetence {
    pub fn new(nom: &str, domaine: &str, base: Option<i32>) -> Self {
        Self {
            nom: nom.to_string(),
            domaine: domaine.to_string(),
            base,
            description: String::new(),
        }
    }

    pub fn valeur_de_base(&self, caracteristiques: &IndexMap<Caracteristique, i32>) -> i32 {
        match self.base {
            Some(base) => base,
            // Esquive = Dextérité / 2.
            None => caracteristiques
                .get(&Caracteristique::Dexterite)
                .copied()
                .unwrap_or(0)
                .div_euclid(2),
        }
    }
}

/// Les 24 compétences du socle (REGLES.md 4.1) : nom, domaine, base.
const SOCLE_BRUT: [(&str, &str, Option<i32>); 24] = [
    ("Athlétisme", "Physique", Some(20)),
    ("Discrétion", "Physique", Some(20)),
    ("Esquive", "Physique", None),
    ("Corps à corps", "Combat", Some(25)),
    ("Armes à distance", "Combat", Some(20)),
    ("Perception", "Perception & enquête", Some(25)),
    ("Perspicacité", "Perception & enquête", Some(10)),
    ("Survie", "Perception & enquête", Some(10)),
    ("Investigation", "Perception & enquête", Some(10)),
    ("Persuasion", "Social & ruse", Some(10)),
    ("Intimidation", "Social & ruse", Some(15)),
    ("Tromperie", "Social & ruse", Some(5)),
    ("Escamotage", "Social & ruse", Some(5)),
    ("Arts", "Social & ruse", Some(5)),
    ("Commandement", "Social & ruse", Some(5)),
    ("Érudition", "Savoirs", Some(10)),
    ("Sciences", "Savoirs", Some(5)),
    ("Médecine", "Savoirs", Some(5)),
    ("Occultisme", "Savoirs", Some(5)),
    ("Artisanat", "Technique", Some(5)),
    ("Technologie", "Technique", Some(5)),
    ("Sécurité", "Technique", Some(5)),
    ("Pilotage", "Technique", Some(20)),
    (MAGIE, "Surnaturel", Some(0)),
];

/// Les 24 compétences du socle, dans l'ordre de REGLES.md 4.1.
pub fn socle() -> Vec<DefCompetence> {
    SOCLE_BRUT
        .iter()
        .map(|(nom, domaine, base)| DefCompetence::new(nom, domaine, *base))
        .collect()
}

/// La compétence du socle qui porte ce nom.
pub fn competence_du_socle(nom: &str) -> Option<DefCompetence> {
    SOCLE_BRUT
        .iter()
        .find(|(n, _, _)| *n == nom)
        .map(|(n, domaine, base)| DefCompetence::new(n, domaine, *base))
}

/// Les noms des compétences du socle.
pub fn noms_du_socle() -> impl Iterator<Item = &'static str> {
    SOCLE_BRUT.iter().map(|(nom, _, _)| *nom)
}

/// Une valeur actuelle absente de la fiche : elle démarre au maximum.
const ABSENT: i32 = i32::MIN;

fn absent() -> i32 {
    ABSENT
}

fn entier_ou_absent<'de, D: Deserializer<'de>>(d: D) -> Result<i32, D::Error> {
    Ok(Option::<i32>::deserialize(d)?.unwrap_or(ABSENT))
}

fn vrai() -> bool {
    true
}

fn modeste() -> String {
    "modeste".to_string()
}

fn debutant() -> String {
    DEBUTANT.to_string()
}

fn huit() -> i64 {
    8
}

/// Une fiche de personnage. Les valeurs dérivées se recalculent à partir des caractéristiques.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Personnage {
    pub nom: String,
    pub parcours: String,
    pub caracteristiques: IndexMap<Caracteristique, i32>,
    /// La valeur actuelle de chaque compétence connue.
    pub competences: IndexMap<String, i32>,
    pub motivation: String,
    pub lien: String,
    pub defaut: String,
    #[serde(default = "vrai")]
    pub magie_active: bool,
    /// Donné par le curseur de l'univers (REGLES.md 3.2).
    #[serde(default)]
    pub bonus_pv: i32,
    #[serde(default = "absent", deserialize_with = "entier_ou_absent")]
    pub pv: i32,
    #[serde(default = "absent", deserialize_with = "entier_ou_absent")]
    pub sm: i32,
    #[serde(default = "absent", deserialize_with = "entier_ou_absent")]
    pub pm: i32,
    #[serde(default)]
    pub etat: Etat,
    /// Tant qu'elle n'est pas guérie : PV max divisés par deux, −20 partout.
    #[serde(default)]
    pub blessure_grave: bool,
    #[serde(default)]
    pub points_destin: i32,
    /// Ses deux domaines de magie (REGLES.md 10.5).
    #[serde(default)]
    pub domaines: Vec<String>,
    /// Les implants posés (REGLES.md 11).
    #[serde(default)]
    pub implants: Vec<Dict>,
    /// Les objets racontés : sans bonus, mais ils ouvrent des actions.
    #[serde(default)]
    pub objets: Vec<String>,
    #[serde(default)]
    pub allure: String,
    /// « femme » ou « homme » ; vide s'il n'a pas été précisé.
    #[serde(default)]
    pub sexe: String,
    #[serde(default = "debutant")]
    pub cran: String,
    // L'argent (REGLES.md 13).
    #[serde(default)]
    pub argent: i64,
    #[serde(default = "modeste")]
    pub niveau_de_vie: String,
    #[serde(default = "vrai")]
    pub semaine_payee: bool,
    #[serde(default = "huit")]
    pub echeance: i64,
    /// Ce qu'il porte et ses munitions ; `None` : un personnage d'avant l'économie.
    #[serde(default)]
    pub inventaire: Option<Dict>,
    #[serde(default)]
    pub commandes: Vec<Dict>,
    #[serde(default)]
    pub derniere_detente: i64,
    #[serde(default)]
    pub missions: Dict,
    #[serde(default)]
    pub dettes: Vec<Dict>,
    #[serde(default)]
    pub lien_a_charge: bool,
    #[serde(default = "vrai")]
    pub charge_payee: bool,
    // Suivi des soins (REGLES.md 8).
    #[serde(default)]
    pub blessure_grave_soignee: bool,
    #[serde(default)]
    pub nuits_depuis_soin: i32,
    #[serde(default)]
    pub dernier_repos: Option<Moment>,
    #[serde(default)]
    pub dernier_soin_recu: Option<Moment>,
    #[serde(default)]
    pub soigneurs_en_echec: Vec<String>,
    #[serde(default)]
    pub moment_echecs_soin: Option<Moment>,
    #[serde(default)]
    pub dernier_soin_magique: Option<Moment>,
    #[serde(default)]
    pub lanceurs_en_echec: Vec<String>,
    #[serde(default)]
    pub moment_echecs_magie: Option<Moment>,
    // Suivi de la Santé mentale (REGLES.md 9).
    #[serde(default)]
    pub folie: bool,
    #[serde(default)]
    pub troubles: Vec<Trouble>,
    #[serde(default)]
    pub chocs_vecus: IndexMap<String, i32>,
    #[serde(default)]
    pub jour_sm: Option<i64>,
    #[serde(default)]
    pub sm_debut_jour: i32,
    #[serde(default)]
    pub perte_sm_jour: i32,
    #[serde(default)]
    pub trouble_aujourd_hui: bool,
    #[serde(default)]
    pub derniere_therapie: Option<Moment>,
    #[serde(default)]
    pub derniere_discussion: Option<i64>,
    // Progression (REGLES.md 6).
    #[serde(default)]
    pub competences_cochees: BTreeSet<String>,
    #[serde(default)]
    pub xp: i64,
}

/// Une compétence que le personnage ne connaît pas.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{personnage} ne connaît pas la compétence « {competence} ».")]
pub struct CompetenceInconnue {
    pub personnage: String,
    pub competence: String,
}

impl Personnage {
    /// Une fiche neuve, avec les champs de base ; tout le reste à sa valeur de départ, PV, SM et PM au maximum.
    #[allow(clippy::too_many_arguments)] // les sept champs de base de la fiche, comme Personnage(...) en Python
    pub fn nouveau(
        nom: &str,
        parcours: &str,
        caracteristiques: IndexMap<Caracteristique, i32>,
        competences: IndexMap<String, i32>,
        motivation: &str,
        lien: &str,
        defaut: &str,
    ) -> Self {
        let mut p = Self {
            nom: nom.to_string(),
            parcours: parcours.to_string(),
            caracteristiques,
            competences,
            motivation: motivation.to_string(),
            lien: lien.to_string(),
            defaut: defaut.to_string(),
            magie_active: true,
            bonus_pv: 0,
            pv: ABSENT,
            sm: ABSENT,
            pm: ABSENT,
            etat: Etat::Actif,
            blessure_grave: false,
            points_destin: 0,
            domaines: Vec::new(),
            implants: Vec::new(),
            objets: Vec::new(),
            allure: String::new(),
            sexe: String::new(),
            cran: debutant(),
            argent: 0,
            niveau_de_vie: modeste(),
            semaine_payee: true,
            echeance: 8,
            inventaire: None,
            commandes: Vec::new(),
            derniere_detente: 0,
            missions: Dict::new(),
            dettes: Vec::new(),
            lien_a_charge: false,
            charge_payee: true,
            blessure_grave_soignee: false,
            nuits_depuis_soin: 0,
            dernier_repos: None,
            dernier_soin_recu: None,
            soigneurs_en_echec: Vec::new(),
            moment_echecs_soin: None,
            dernier_soin_magique: None,
            lanceurs_en_echec: Vec::new(),
            moment_echecs_magie: None,
            folie: false,
            troubles: Vec::new(),
            chocs_vecus: IndexMap::new(),
            jour_sm: None,
            sm_debut_jour: 0,
            perte_sm_jour: 0,
            trouble_aujourd_hui: false,
            derniere_therapie: None,
            derniere_discussion: None,
            competences_cochees: BTreeSet::new(),
            xp: 0,
        };
        p.completer();
        p
    }

    /// Relit une fiche écrite en JSON (par ce moteur ou par la 0.3) ; PV, SM et PM absents démarrent au maximum.
    pub fn depuis_json(valeur: &Value) -> Result<Self, serde_json::Error> {
        let mut p: Self = Personnage::deserialize(valeur)?;
        p.completer();
        Ok(p)
    }

    /// La fiche en JSON, comme `personnage_vers_dict` de la 0.3.
    pub fn vers_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// Met au maximum les valeurs actuelles qui manquent, comme `__post_init__` en Python.
    pub fn completer(&mut self) {
        if self.pv == ABSENT {
            self.pv = self.pv_max();
        }
        if self.sm == ABSENT {
            self.sm = self.sm_max();
        }
        if self.pm == ABSENT {
            self.pm = self.pm_max();
        }
    }

    pub fn carac(&self, caracteristique: Caracteristique) -> i32 {
        self.caracteristiques.get(&caracteristique).copied().unwrap_or(0)
    }

    pub fn competence(&self, nom: &str) -> Result<i32, CompetenceInconnue> {
        self.competences
            .get(nom)
            .copied()
            .ok_or_else(|| CompetenceInconnue {
                personnage: self.nom.clone(),
                competence: nom.to_string(),
            })
    }

    /// La compétence avec le malus de blessure grave (−20 à toutes les actions) et le bonus des implants.
    pub fn valeur(&self, nom: &str) -> Result<i32, CompetenceInconnue> {
        let malus = if self.blessure_grave {
            MALUS_BLESSURE_GRAVE
        } else {
            0
        };
        Ok(self.competence(nom)? + self.bonus_implants(nom) + malus)
    }

    /// Le meilleur bonus d'implant pour cette compétence : ils ne se cumulent pas (REGLES.md 11.3).
    pub fn bonus_implants(&self, nom: &str) -> i32 {
        self.implants
            .iter()
            .filter(|p| p.get("competence").and_then(Value::as_str) == Some(nom))
            .map(|p| entier(p.get("bonus")))
            .max()
            .unwrap_or(0)
    }

    /// (Force + Constitution) / 10 + le bonus du curseur (REGLES.md 3.2), sans tenir compte des blessures.
    pub fn pv_max_base(&self) -> i32 {
        (self.carac(Caracteristique::Force) + self.carac(Caracteristique::Constitution)).div_euclid(10)
            + self.bonus_pv
    }

    /// Les PV max actuels : divisés par deux tant qu'une blessure grave n'est pas guérie.
    pub fn pv_max(&self) -> i32 {
        if self.blessure_grave {
            self.pv_max_base().div_euclid(2)
        } else {
            self.pv_max_base()
        }
    }

    /// La Volonté, et jamais plus de 99 − Mythe (compétence thématique de l'Horreur) ; chaque implant en retire son
    /// prix (REGLES.md 11.4).
    pub fn sm_max(&self) -> i32 {
        let humanite: i32 = self.implants.iter().map(|p| entier(p.get("sm"))).sum();
        let mythe = self.competences.get("Mythe").copied().unwrap_or(0);
        (self.carac(Caracteristique::Volonte).min(99 - mythe) - humanite).max(0)
    }

    /// Volonté / 5, ou 0 si l'univers n'a pas de magie.
    pub fn pm_max(&self) -> i32 {
        if self.magie_active {
            self.carac(Caracteristique::Volonte).div_euclid(5)
        } else {
            0
        }
    }
}

/// Un entier lu dans un objet JSON (0 s'il manque ou n'est pas un entier).
pub fn entier(valeur: Option<&Value>) -> i32 {
    valeur
        .and_then(Value::as_i64)
        .and_then(|v| i32::try_from(v).ok())
        .unwrap_or(0)
}

/// La création ne respecte pas les règles. `erreurs` liste tous les problèmes trouvés.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("Création invalide :\n- {}", .erreurs.join("\n- "))]
pub struct CreationInvalide {
    pub erreurs: Vec<String>,
}

/// Ce qu'il faut pour créer un personnage (REGLES.md 5).
#[derive(Debug, Clone, PartialEq)]
pub struct Creation {
    pub nom: String,
    pub caracteristiques: IndexMap<Caracteristique, i32>,
    pub parcours: String,
    pub competences_parcours: Vec<String>,
    pub points_parcours: IndexMap<String, i32>,
    pub points_personnels: IndexMap<String, i32>,
    pub motivation: String,
    pub lien: String,
    pub defaut: String,
    pub magie_active: bool,
    pub competences_thematiques: Vec<DefCompetence>,
    pub bonus_pv: i32,
    pub cran: String,
}

/// Crée un personnage en vérifiant toutes les règles de REGLES.md 5.
///
/// Rend `CreationInvalide` avec la liste complète des erreurs, pour pouvoir toutes les corriger d'un coup.
pub fn creer_personnage(c: &Creation) -> Result<Personnage, CreationInvalide> {
    let mut erreurs: Vec<String> = Vec::new();
    let depart = cran(&c.cran).unwrap_or(&CRANS[0]);

    for (texte, libelle) in [
        (&c.nom, "nom"),
        (&c.parcours, "parcours"),
        (&c.motivation, "motivation"),
        (&c.lien, "lien"),
        (&c.defaut, "défaut"),
    ] {
        if texte.trim().is_empty() {
            erreurs.push(format!("Le champ « {libelle} » est vide."));
        }
    }

    erreurs.extend(verifier_caracteristiques(&c.caracteristiques));

    // Les compétences que ce personnage peut avoir dans cet univers.
    let mut disponibles: IndexMap<String, DefCompetence> = socle()
        .into_iter()
        .filter(|d| c.magie_active || d.nom != MAGIE)
        .map(|d| (d.nom.clone(), d))
        .collect();
    for thematique in &c.competences_thematiques {
        disponibles.insert(thematique.nom.clone(), thematique.clone());
    }

    if c.competences_parcours.len() != NB_COMPETENCES_PARCOURS {
        erreurs.push(format!(
            "Un parcours donne {NB_COMPETENCES_PARCOURS} compétences, pas {}.",
            c.competences_parcours.len()
        ));
    }
    let distinctes: BTreeSet<&String> = c.competences_parcours.iter().collect();
    if distinctes.len() != c.competences_parcours.len() {
        erreurs.push("Le parcours contient une compétence en double.".to_string());
    }
    for nom in &c.competences_parcours {
        if !disponibles.contains_key(nom) {
            erreurs.push(format!(
                "Compétence de parcours inconnue ou absente de cet univers : « {nom} »."
            ));
        }
    }

    erreurs.extend(verifier_points(
        &c.points_parcours,
        POINTS_PARCOURS,
        "de parcours",
        &disponibles,
    ));
    for nom in c.points_parcours.keys() {
        if !c.competences_parcours.contains(nom) {
            erreurs.push(format!(
                "« {nom} » n'est pas une compétence du parcours : impossible d'y mettre des points de parcours."
            ));
        }
    }
    erreurs.extend(verifier_points(
        &c.points_personnels,
        depart.points_personnels,
        "personnels",
        &disponibles,
    ));

    if !erreurs.is_empty() {
        return Err(CreationInvalide { erreurs });
    }

    // Valeurs finales : base + points de parcours + points personnels, sous les plafonds.
    let mut competences = IndexMap::new();
    for (nom, definition) in &disponibles {
        let valeur = definition.valeur_de_base(&c.caracteristiques)
            + c.points_parcours.get(nom).copied().unwrap_or(0)
            + c.points_personnels.get(nom).copied().unwrap_or(0);
        let plafond = if nom == MAGIE {
            depart.plafond_magie
        } else {
            depart.plafond
        };
        if valeur > plafond {
            erreurs.push(format!(
                "« {nom} » atteint {valeur}, au-dessus du plafond de création ({plafond})."
            ));
        }
        competences.insert(nom.clone(), valeur);
    }
    if !erreurs.is_empty() {
        return Err(CreationInvalide { erreurs });
    }

    let mut perso = Personnage::nouveau(
        c.nom.trim(),
        c.parcours.trim(),
        c.caracteristiques.clone(),
        competences,
        c.motivation.trim(),
        c.lien.trim(),
        c.defaut.trim(),
    );
    perso.magie_active = c.magie_active;
    perso.bonus_pv = c.bonus_pv;
    perso.cran = c.cran.clone();
    perso.pv = perso.pv_max();
    perso.sm = perso.sm_max();
    perso.pm = perso.pm_max();
    Ok(perso)
}

fn verifier_caracteristiques(caracteristiques: &IndexMap<Caracteristique, i32>) -> Vec<String> {
    let manquantes: Vec<&str> = Caracteristique::TOUTES
        .iter()
        .filter(|c| !caracteristiques.contains_key(*c))
        .map(|c| c.libelle())
        .collect();
    if !manquantes.is_empty() {
        return vec![format!(
            "Caractéristiques manquantes : {}.",
            manquantes.join(", ")
        )];
    }
    let mut erreurs = Vec::new();
    for (carac, valeur) in caracteristiques {
        if !(CARACTERISTIQUE_MIN_CREATION..=CARACTERISTIQUE_MAX_CREATION).contains(valeur) {
            erreurs.push(format!(
                "{} à {valeur} : à la création, une caractéristique va de {CARACTERISTIQUE_MIN_CREATION} à \
                 {CARACTERISTIQUE_MAX_CREATION}.",
                carac.libelle()
            ));
        }
    }
    let total: i32 = caracteristiques.values().sum();
    if total != POINTS_CARACTERISTIQUES {
        erreurs.push(format!(
            "Les caractéristiques totalisent {total} points au lieu de {POINTS_CARACTERISTIQUES}."
        ));
    }
    erreurs
}

fn verifier_points(
    points: &IndexMap<String, i32>,
    attendu: i32,
    libelle: &str,
    disponibles: &IndexMap<String, DefCompetence>,
) -> Vec<String> {
    let mut erreurs = Vec::new();
    for (nom, valeur) in points {
        if !disponibles.contains_key(nom) {
            erreurs.push(format!(
                "Points {libelle} sur une compétence inconnue ou absente de cet univers : « {nom} »."
            ));
        }
        if *valeur < 0 {
            erreurs.push(format!("Points {libelle} négatifs sur « {nom} »."));
        }
    }
    let total: i32 = points.values().sum();
    if total != attendu {
        erreurs.push(format!(
            "Les points {libelle} totalisent {total} au lieu de {attendu}."
        ));
    }
    erreurs
}

#[cfg(test)]
mod tests {
    use super::*;
    use Caracteristique::*;

    fn caracs(valeurs: [(Caracteristique, i32); 6]) -> IndexMap<Caracteristique, i32> {
        valeurs.into_iter().collect()
    }

    fn points(valeurs: &[(&str, i32)]) -> IndexMap<String, i32> {
        valeurs.iter().map(|(n, v)| (n.to_string(), *v)).collect()
    }

    fn noms(valeurs: &[&str]) -> Vec<String> {
        valeurs.iter().map(|n| n.to_string()).collect()
    }

    /// L'exemple de REGLES.md 5, en noms de socle (Piratage = Technologie, etc.).
    fn netrunner() -> Creation {
        Creation {
            nom: "Kaito".into(),
            caracteristiques: caracs([
                (Force, 35),
                (Constitution, 45),
                (Dexterite, 60),
                (Intelligence, 75),
                (Volonte, 50),
                (Presence, 35),
            ]),
            parcours: "Netrunner".into(),
            competences_parcours: noms(&[
                "Technologie",
                "Investigation",
                "Sécurité",
                "Perception",
                "Discrétion",
                "Artisanat",
                "Tromperie",
                "Esquive",
            ]),
            points_parcours: points(&[
                ("Technologie", 70),
                ("Investigation", 45),
                ("Sécurité", 50),
                ("Perception", 25),
                ("Discrétion", 30),
                ("Artisanat", 40),
                ("Tromperie", 25),
                ("Esquive", 15),
            ]),
            points_personnels: points(&[
                ("Armes à distance", 30),
                ("Esquive", 5),
                ("Pilotage", 20),
                ("Perspicacité", 30),
                ("Athlétisme", 15),
            ]),
            motivation: "Effacer sa dette envers une corpo".into(),
            lien: "Sa petite sœur, sa seule famille".into(),
            defaut: "Fait trop confiance aux machines".into(),
            magie_active: false,
            competences_thematiques: Vec::new(),
            bonus_pv: 0,
            cran: DEBUTANT.into(),
        }
    }

    fn erreurs_de(c: &Creation) -> Vec<String> {
        creer_personnage(c).unwrap_err().erreurs
    }

    fn contient(erreurs: &[String], morceau: &str) -> bool {
        erreurs.iter().any(|e| e.contains(morceau))
    }

    #[test]
    fn socle_de_24_competences() {
        assert_eq!(socle().len(), 24);
        assert_eq!(competence_du_socle("Survie").unwrap().base, Some(10));
        assert_eq!(competence_du_socle("Esquive").unwrap().base, None);
    }

    #[test]
    fn exemple_du_netrunner() {
        let p = creer_personnage(&netrunner()).unwrap();
        for (nom, valeur) in [
            ("Technologie", 75),
            ("Investigation", 55),
            ("Sécurité", 55),
            ("Perception", 50),
            ("Discrétion", 50),
            ("Artisanat", 45),
            ("Tromperie", 30),
            ("Armes à distance", 50),
            ("Esquive", 50),
            ("Athlétisme", 35),
            ("Sciences", 5),
            ("Pilotage", 40),
            ("Perspicacité", 40),
            ("Corps à corps", 25),
        ] {
            assert_eq!(p.competence(nom).unwrap(), valeur, "{nom}");
        }
        assert_eq!((p.pv, p.pv_max()), (8, 8));
        assert_eq!((p.sm, p.sm_max()), (50, 50));
        assert_eq!((p.pm, p.pm_max()), (0, 0));
    }

    #[test]
    fn pas_de_magie_si_l_univers_la_desactive() {
        let p = creer_personnage(&netrunner()).unwrap();
        assert!(!p.competences.contains_key(MAGIE));
        assert!(p.competence(MAGIE).is_err());
    }

    #[test]
    fn points_de_magie_si_l_univers_l_active() {
        let p = creer_personnage(&Creation {
            magie_active: true,
            ..netrunner()
        })
        .unwrap();
        assert_eq!(p.competence(MAGIE).unwrap(), 0);
        assert_eq!(p.pm_max(), 10);
    }

    #[test]
    fn bonus_de_pv_du_curseur() {
        let mut p = creer_personnage(&Creation {
            bonus_pv: 25,
            ..netrunner()
        })
        .unwrap();
        assert_eq!((p.pv_max(), p.pv), (33, 33));
        p.blessure_grave = true;
        assert_eq!(p.pv_max(), 16);
    }

    #[test]
    fn pv_arrondis_a_l_inferieur() {
        let c = Creation {
            caracteristiques: caracs([
                (Force, 37),
                (Constitution, 44),
                (Dexterite, 59),
                (Intelligence, 75),
                (Volonte, 50),
                (Presence, 35),
            ]),
            ..netrunner()
        };
        assert_eq!(creer_personnage(&c).unwrap().pv_max(), 8);
    }

    #[test]
    fn caracteristiques_hors_bornes_et_total_faux() {
        let erreurs = erreurs_de(&Creation {
            caracteristiques: caracs([
                (Force, 85),
                (Constitution, 15),
                (Dexterite, 60),
                (Intelligence, 75),
                (Volonte, 50),
                (Presence, 36),
            ]),
            ..netrunner()
        });
        assert!(contient(&erreurs, "Force à 85"));
        assert!(contient(&erreurs, "Constitution à 15"));
        assert!(contient(&erreurs, "totalisent 321"));
    }

    #[test]
    fn caracteristique_manquante() {
        let mut c = netrunner();
        c.caracteristiques.shift_remove(&Presence);
        assert!(contient(&erreurs_de(&c), "manquantes : Présence"));
    }

    #[test]
    fn parcours_de_huit_competences_distinctes() {
        let c = Creation {
            competences_parcours: vec!["Technologie".into(); 8],
            ..netrunner()
        };
        assert!(contient(&erreurs_de(&c), "en double"));
        let c = Creation {
            competences_parcours: noms(&["Technologie", "Investigation"]),
            ..netrunner()
        };
        assert!(contient(&erreurs_de(&c), "8 compétences, pas 2"));
    }

    #[test]
    fn competence_inconnue_ou_absente_de_l_univers() {
        let c = Creation {
            competences_parcours: noms(&[
                "Piratage",
                "Investigation",
                "Sécurité",
                "Perception",
                "Discrétion",
                "Artisanat",
                "Tromperie",
                MAGIE,
            ]),
            ..netrunner()
        };
        let erreurs = erreurs_de(&c);
        assert!(contient(&erreurs, "« Piratage »"));
        assert!(contient(&erreurs, "« Magie »"));
    }

    #[test]
    fn total_et_place_des_points_de_parcours() {
        let mut c = netrunner();
        c.points_parcours.insert("Esquive".into(), 16);
        assert!(contient(&erreurs_de(&c), "totalisent 301 au lieu de 300"));
        let mut c = netrunner();
        c.points_parcours.insert("Esquive".into(), 5);
        c.points_parcours.insert("Médecine".into(), 10);
        assert!(contient(
            &erreurs_de(&c),
            "« Médecine » n'est pas une compétence du parcours"
        ));
    }

    #[test]
    fn points_personnels_justes_et_positifs() {
        let c = Creation {
            points_personnels: points(&[("Esquive", 90)]),
            ..netrunner()
        };
        assert!(
            erreurs_de(&c)
                .iter()
                .any(|e| e.contains("personnels") && e.contains("totalisent 90 au lieu de 100"))
        );
        let c = Creation {
            points_personnels: points(&[("Esquive", 120), ("Pilotage", -20)]),
            ..netrunner()
        };
        assert!(contient(&erreurs_de(&c), "négatifs"));
    }

    #[test]
    fn plafonds_de_creation() {
        let c = Creation {
            points_personnels: points(&[
                ("Technologie", 1),
                ("Armes à distance", 29),
                ("Esquive", 20),
                ("Pilotage", 20),
                ("Perspicacité", 30),
            ]),
            ..netrunner()
        };
        assert!(contient(&erreurs_de(&c), "« Technologie » atteint 76"));
        let c = Creation {
            magie_active: true,
            points_personnels: points(&[(MAGIE, 51), ("Esquive", 49)]),
            ..netrunner()
        };
        assert!(
            erreurs_de(&c)
                .iter()
                .any(|e| e.contains("« Magie » atteint 51") && e.contains("(50)"))
        );
    }

    #[test]
    fn champs_obligatoires_et_toutes_les_erreurs_d_un_coup() {
        let c = Creation {
            motivation: "  ".into(),
            lien: String::new(),
            ..netrunner()
        };
        let erreurs = erreurs_de(&c);
        assert!(contient(&erreurs, "motivation") && contient(&erreurs, "lien"));
        let c = Creation {
            nom: String::new(),
            competences_parcours: noms(&["Technologie"]),
            points_personnels: IndexMap::new(),
            ..netrunner()
        };
        assert!(erreurs_de(&c).len() >= 3);
    }

    #[test]
    fn competence_thematique_et_sante_mentale_plafonnee_par_le_mythe() {
        let c = Creation {
            parcours: "Professeur".into(),
            competences_parcours: noms(&[
                "Investigation",
                "Érudition",
                "Occultisme",
                "Perception",
                "Perspicacité",
                "Médecine",
                "Sciences",
                "Mythe",
            ]),
            points_parcours: points(&[
                ("Investigation", 50),
                ("Érudition", 50),
                ("Occultisme", 50),
                ("Perception", 25),
                ("Perspicacité", 40),
                ("Médecine", 30),
                ("Sciences", 25),
                ("Mythe", 30),
            ]),
            points_personnels: points(&[
                ("Esquive", 30),
                ("Corps à corps", 20),
                ("Persuasion", 30),
                ("Pilotage", 20),
            ]),
            caracteristiques: caracs([
                (Force, 40),
                (Constitution, 45),
                (Dexterite, 45),
                (Intelligence, 75),
                (Volonte, 75),
                (Presence, 20),
            ]),
            competences_thematiques: vec![DefCompetence::new("Mythe", "Thématique", Some(0))],
            magie_active: true,
            ..netrunner()
        };
        let p = creer_personnage(&c).unwrap();
        assert_eq!(p.competence("Mythe").unwrap(), 30);
        assert_eq!((p.sm_max(), p.sm), (69, 69));
    }

    #[test]
    fn une_fiche_python_se_relit_et_se_reecrit_a_l_identique() {
        let json = serde_json::json!({
            "nom": "Kaito", "parcours": "Netrunner",
            "caracteristiques": {"force": 35, "constitution": 45, "dexterite": 60, "intelligence": 75,
                                 "volonte": 50, "presence": 35},
            "competences": {"Esquive": 50, "Technologie": 75},
            "motivation": "m", "lien": "l", "defaut": "d",
            "pv": null, "etat": "mourant",
            "dernier_repos": {"jour": 2, "periode": "nuit"},
            "troubles": [{"type": "paranoïa", "seuil": 40, "origine": "le labo"}],
            "competences_cochees": ["Technologie", "Esquive"],
            "implants": [{"nom": "Réflexes", "competence": "Esquive", "bonus": 10, "sm": 4}]
        });
        let p = Personnage::depuis_json(&json).unwrap();
        assert_eq!(p.pv, 8);
        assert_eq!(p.sm, 46);
        assert_eq!(p.etat, Etat::Mourant);
        assert_eq!(p.valeur("Esquive").unwrap(), 60);
        assert_eq!(
            p.troubles[0].type_trouble,
            crate::sante_mentale::TypeTrouble::Paranoia
        );
        let ecrit = p.vers_json();
        assert_eq!(
            ecrit["competences_cochees"],
            serde_json::json!(["Esquive", "Technologie"])
        );
        assert_eq!(
            ecrit["dernier_repos"],
            serde_json::json!({"jour": 2, "periode": "nuit"})
        );
        assert_eq!(ecrit["caracteristiques"]["dexterite"], 60);
        assert_eq!(Personnage::depuis_json(&ecrit).unwrap(), p);
    }
}
