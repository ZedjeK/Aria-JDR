//! La création de personnage guidée (REGLES.md 5).
//!
//! Un brouillon se remplit étape par étape : caractéristiques, parcours, points de parcours, points personnels,
//! domaines de magie, équipement, puis le roleplay. Chaque étape a sa vérification et sa proposition. « Tout
//! proposer » : le code fait les chiffres (une répartition équilibrée, tirée du parcours), le LLM écrit la
//! personnalité par un outil, que le code vérifie aussi.
//!
//! Ce module ne parle à personne : le parcours guidé en texte ([`crate::creation_texte`]) et l'interface graphique
//! s'en servent.

use std::collections::{BTreeSet, HashSet};

use indexmap::IndexMap;
use serde_json::{Value, json};
use thiserror::Error;

use crate::campagne::blancs_resserres;
use crate::commerce::echantillon;
use crate::generateur::{arguments_de, chaine, interroger, texte_python};
use crate::hasard::Hasard;
use crate::llm::{Discuter, ErreurLLM};
use crate::personnage::{
    CRANS, Caracteristique, Cran, DEBUTANT, Dict, MAGIE, POINTS_CARACTERISTIQUES, POINTS_PARCOURS,
    Personnage, cran,
};
use crate::univers::{ChoixDepart, Depart, FicheCreation, Univers};

use Caracteristique as C;

pub const CARACTERISTIQUE_MIN: i32 = 20;
pub const CARACTERISTIQUE_MAX: i32 = 80;
/// À quelle caractéristique chaque compétence du socle fait le plus appel, pour répartir les points.
pub const AFFINITES: [(&str, Caracteristique); 24] = [
    ("Athlétisme", C::Force),
    ("Corps à corps", C::Force),
    ("Discrétion", C::Dexterite),
    ("Esquive", C::Dexterite),
    ("Armes à distance", C::Dexterite),
    ("Escamotage", C::Dexterite),
    ("Artisanat", C::Dexterite),
    ("Sécurité", C::Dexterite),
    ("Pilotage", C::Dexterite),
    ("Perception", C::Intelligence),
    ("Investigation", C::Intelligence),
    ("Érudition", C::Intelligence),
    ("Sciences", C::Intelligence),
    ("Médecine", C::Intelligence),
    ("Occultisme", C::Intelligence),
    ("Technologie", C::Intelligence),
    ("Perspicacité", C::Volonte),
    ("Magie", C::Volonte),
    ("Survie", C::Constitution),
    ("Persuasion", C::Presence),
    ("Intimidation", C::Presence),
    ("Tromperie", C::Presence),
    ("Arts", C::Presence),
    ("Commandement", C::Presence),
];
/// Chaque caractéristique part de là : 6 × 40 = 240, les 60 restants suivent le parcours.
pub const BASE_CARACTERISTIQUE: i32 = 40;
pub const PAS: i32 = 5;
/// Le cœur du métier d'abord.
pub const MODELE_PARCOURS: [i32; 8] = [60, 50, 45, 40, 35, 30, 25, 15];
pub const DEFENSES: [&str; 4] = ["Esquive", "Corps à corps", "Armes à distance", MAGIE];
/// Les champs du roleplay, et leur longueur maximum.
pub const ROLEPLAY_MAX: [(&str, usize); 5] = [
    ("nom", 40),
    ("motivation", 200),
    ("lien", 200),
    ("defaut", 200),
    ("allure", 300),
];
/// Tiré par le code s'il n'est pas choisi : laissé au LLM, c'est presque toujours un homme.
pub const SEXES: [&str; 2] = ["femme", "homme"];
pub const ESSAIS: usize = 2;
/// Le type de lien est tiré : laissé au LLM, c'est presque toujours une petite sœur.
pub const LIENS: [&str; 15] = [
    "son père ou sa mère",
    "un frère ou une sœur plus âgé",
    "un enfant dont le personnage a la charge",
    "une amitié d'enfance",
    "la personne qui lui a appris son métier",
    "un amour, présent ou perdu",
    "quelqu'un avec qui le personnage a longtemps travaillé",
    "une personne à qui le personnage doit la vie",
    "une personne que le personnage protège sans qu'elle le sache",
    "un rival que le personnage respecte",
    "un groupe : une bande, une famille choisie, une communauté",
    "un animal",
    "un lieu",
    "un objet qui lui vient de quelqu'un",
    "une promesse faite à quelqu'un",
];
/// Trois sont tirées : sans elles, les mêmes prénoms reviennent.
pub const INITIALES: &str = "ABCDEFGHIJKLMNOPRSTVY";

fn longueur_max(cle: &str) -> usize {
    ROLEPLAY_MAX
        .iter()
        .find(|(c, _)| *c == cle)
        .map_or(0, |(_, m)| *m)
}

/// Une étape du brouillon ne respecte pas les règles de création. `erreurs` les liste toutes.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{}", .erreurs.join("\n"))]
pub struct EtapeInvalide {
    pub erreurs: Vec<String>,
}

impl EtapeInvalide {
    /// L'erreur qui porte ces problèmes.
    pub fn new(erreurs: Vec<String>) -> Self {
        Self { erreurs }
    }
}

/// Ce qui peut arrêter « tout proposer » : une étape refusée, ou le serveur du LLM.
#[derive(Debug, Error)]
pub enum ErreurCreation {
    #[error(transparent)]
    Etape(#[from] EtapeInvalide),
    #[error(transparent)]
    Llm(#[from] ErreurLLM),
}

/// La valeur d'une étape du brouillon (le couple `etape, valeur` de `Brouillon.fixer` en Python).
#[derive(Debug, Clone, PartialEq)]
pub enum Etape {
    Caracteristiques(IndexMap<Caracteristique, i32>),
    Parcours(String),
    PointsParcours(IndexMap<String, i32>),
    PointsPersonnels(IndexMap<String, i32>),
    Domaines(Vec<String>),
    /// `arme`, `armure`, `implant`, `vehicule` (`null` : rien), `objets`, et `pieces` au-dessus du départ.
    Equipement(Dict),
    /// `nom`, `motivation`, `lien`, `defaut`, `allure`, `sexe`.
    Roleplay(IndexMap<String, String>),
}

/// Un personnage en cours de création, dans un univers.
#[derive(Debug, Clone, PartialEq)]
pub struct Brouillon<'a> {
    pub univers: &'a Univers,
    pub caracteristiques: IndexMap<Caracteristique, i32>,
    pub parcours: String,
    pub points_parcours: IndexMap<String, i32>,
    pub points_personnels: IndexMap<String, i32>,
    pub domaines: Vec<String>,
    /// arme, armure, implant, vehicule, objets (et pieces), comme le JSON de la 0.3.
    pub equipement: Dict,
    /// nom, motivation, lien, defaut, allure (et sexe).
    pub roleplay: IndexMap<String, String>,
    /// L'expérience de départ : elle fixe les points personnels, les plafonds et les pièces.
    pub cran: String,
}

fn cran_ou_debutant(nom: &str) -> &'static Cran {
    cran(nom).or_else(|| cran(DEBUTANT)).unwrap_or(&CRANS[0])
}

/// Le texte d'une case de l'équipement (`None` si elle manque ou vaut `null`).
fn case_texte<'d>(equipement: &'d Dict, case: &str) -> Option<&'d str> {
    equipement.get(case).and_then(Value::as_str)
}

/// Les textes d'une liste de l'équipement (les objets, les pièces).
fn textes(equipement: &Dict, cle: &str) -> Vec<String> {
    equipement
        .get(cle)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|v| texte_python(Some(v)))
        .collect()
}

/// Les choix de départ que porte un équipement.
fn choix_depart(equipement: &Dict) -> ChoixDepart {
    let case = |c: &str| case_texte(equipement, c).map(str::to_string);
    ChoixDepart {
        arme: case("arme"),
        armure: case("armure"),
        implant: case("implant"),
        vehicule: case("vehicule"),
        objets: textes(equipement, "objets"),
        pieces: textes(equipement, "pieces"),
        ..ChoixDepart::default()
    }
}

impl<'a> Brouillon<'a> {
    /// Un brouillon vide, au cran débutant.
    pub fn new(univers: &'a Univers) -> Self {
        Self::au_cran(univers, DEBUTANT)
    }

    /// Un brouillon vide, à l'expérience de départ donnée.
    pub fn au_cran(univers: &'a Univers, cran_de_depart: &str) -> Self {
        Self {
            univers,
            caracteristiques: IndexMap::new(),
            parcours: String::new(),
            points_parcours: IndexMap::new(),
            points_personnels: IndexMap::new(),
            domaines: Vec::new(),
            equipement: Dict::new(),
            roleplay: IndexMap::new(),
            cran: cran_de_depart.to_string(),
        }
    }

    // --- Ce que le brouillon sait déjà ---

    /// Les 8 compétences du parcours choisi.
    pub fn competences_parcours(&self) -> Vec<String> {
        self.univers
            .parcours
            .get(&self.parcours)
            .cloned()
            .unwrap_or_default()
    }

    /// La base d'une compétence, d'après les caractéristiques (toutes à 50 tant qu'elles ne sont pas fixées).
    pub fn base(&self, competence: &str) -> i32 {
        let disponibles = self.univers.competences_disponibles();
        let Some(definition) = disponibles.get(competence) else {
            return 0;
        };
        if self.caracteristiques.is_empty() {
            let moyennes: IndexMap<Caracteristique, i32> = C::TOUTES.into_iter().map(|c| (c, 50)).collect();
            definition.valeur_de_base(&moyennes)
        } else {
            definition.valeur_de_base(&self.caracteristiques)
        }
    }

    /// La valeur d'une compétence : sa base, plus les points de parcours et les points personnels.
    pub fn valeur(&self, competence: &str) -> i32 {
        self.base(competence)
            + self.points_parcours.get(competence).copied().unwrap_or(0)
            + self.points_personnels.get(competence).copied().unwrap_or(0)
    }

    /// Le plafond d'une compétence à la création, selon le cran.
    pub fn plafond(&self, competence: &str) -> i32 {
        let depart = cran_ou_debutant(&self.cran);
        if competence == MAGIE {
            depart.plafond_magie
        } else {
            depart.plafond
        }
    }

    /// Ce que la création signale sans l'interdire (REGLES.md 5).
    pub fn avertissements(&self) -> Vec<String> {
        let mut textes = Vec::new();
        let mut competences: HashSet<String> = self.competences_parcours().into_iter().collect();
        competences.extend(
            self.points_personnels
                .iter()
                .filter(|(_, v)| **v != 0)
                .map(|(c, _)| c.clone()),
        );
        if !DEFENSES.iter().any(|d| competences.contains(*d)) {
            textes.push(
                "Ni Corps à corps, ni Armes à distance, ni Esquive, ni Magie : sans compagnon pour le protéger, le \
                 premier combat peut lui être fatal."
                    .to_string(),
            );
        }
        if !self.equipement.is_empty()
            && case_texte(&self.equipement, "arme").is_none()
            && self.a_des_listes()
        {
            textes.push(
                "Aucune arme au départ : il devra en trouver une, ou compter sur ses compagnons.".to_string(),
            );
        }
        textes
    }

    /// Le parcours a-t-il des listes de départ dans cet univers ?
    fn a_des_listes(&self) -> bool {
        self.univers
            .equipements
            .get(&self.parcours)
            .is_some_and(|l| !l.is_empty())
    }

    // --- Les vérifications, étape par étape ---

    /// Les six caractéristiques, de 20 à 80, 300 points en tout.
    pub fn verifier_caracteristiques(&self, valeurs: &IndexMap<Caracteristique, i32>) -> Vec<String> {
        let mut erreurs = Vec::new();
        let toutes: BTreeSet<Caracteristique> = C::TOUTES.into_iter().collect();
        if valeurs.keys().copied().collect::<BTreeSet<_>>() != toutes {
            erreurs.push("Les six caractéristiques, chacune une fois.".to_string());
        }
        for (c, v) in valeurs {
            if !(CARACTERISTIQUE_MIN..=CARACTERISTIQUE_MAX).contains(v) {
                erreurs.push(format!(
                    "{} : de {CARACTERISTIQUE_MIN} à {CARACTERISTIQUE_MAX}.",
                    c.libelle()
                ));
            }
        }
        let somme: i32 = valeurs.values().sum();
        if somme != POINTS_CARACTERISTIQUES {
            erreurs.push(format!("{POINTS_CARACTERISTIQUES} points en tout, pas {somme}."));
        }
        erreurs
    }

    /// Le parcours existe-t-il dans cet univers ?
    pub fn verifier_parcours(&self, parcours: &str) -> Vec<String> {
        if self.univers.parcours.contains_key(parcours) {
            Vec::new()
        } else {
            vec![format!("Parcours inconnu dans cet univers : « {parcours} ».")]
        }
    }

    fn verifier_points(
        &self,
        points: &IndexMap<String, i32>,
        total: i32,
        permises: &HashSet<String>,
        autres: &IndexMap<String, i32>,
        quoi: &str,
    ) -> Vec<String> {
        let mut erreurs = Vec::new();
        for (c, v) in points {
            if !permises.contains(c) {
                erreurs.push(format!("« {c} » : pas de points de {quoi} ici."));
            } else if *v < 0 {
                erreurs.push(format!("« {c} » : pas de points négatifs."));
            } else if self.base(c) + autres.get(c).copied().unwrap_or(0) + v > self.plafond(c) {
                erreurs.push(format!("« {c} » dépasserait {} à la création.", self.plafond(c)));
            }
        }
        let somme: i32 = points.values().sum();
        if somme != total {
            erreurs.push(format!("{total} points de {quoi} en tout, pas {somme}."));
        }
        erreurs
    }

    /// Les 300 points de parcours, sur ses 8 compétences.
    pub fn verifier_points_parcours(&self, points: &IndexMap<String, i32>) -> Vec<String> {
        let permises = self.competences_parcours().into_iter().collect();
        self.verifier_points(
            points,
            POINTS_PARCOURS,
            &permises,
            &self.points_personnels,
            "parcours",
        )
    }

    /// Les points personnels du cran, sur n'importe quelles compétences de l'univers.
    pub fn verifier_points_personnels(&self, points: &IndexMap<String, i32>) -> Vec<String> {
        let permises = self.univers.competences_disponibles().into_keys().collect();
        self.verifier_points(
            points,
            cran_ou_debutant(&self.cran).points_personnels,
            &permises,
            &self.points_parcours,
            "personnels",
        )
    }

    /// Deux domaines différents de l'univers, s'il a de la magie.
    pub fn verifier_domaines(&self, domaines: &[String]) -> Vec<String> {
        if !(self.univers.magie_active && !self.univers.domaines.is_empty()) {
            return if domaines.is_empty() {
                Vec::new()
            } else {
                vec!["Pas de magie dans cet univers.".to_string()]
            };
        }
        let mut erreurs: Vec<String> = domaines
            .iter()
            .filter(|d| !self.univers.domaines.iter().any(|x| &x.nom == *d))
            .map(|d| format!("Domaine inconnu : « {d} »."))
            .collect();
        let distincts: HashSet<&String> = domaines.iter().collect();
        if distincts.len() != crate::magie::DOMAINES_PAR_PERSO {
            erreurs.push(format!(
                "{} domaines différents.",
                crate::magie::DOMAINES_PAR_PERSO
            ));
        }
        erreurs
    }

    /// L'équipement est-il pris dans les listes du parcours (et les pièces au-dessus, selon le cran) ?
    pub fn verifier_equipement(&self, equipement: &Dict) -> Vec<String> {
        if !self.a_des_listes() {
            return Vec::new(); // ce parcours n'a pas encore de listes dans cet univers : rien à choisir
        }
        let choix = choix_depart(equipement);
        let mut erreurs = self.univers.verifier_depart(&self.parcours, &choix);
        let pieces = equipement.get("pieces");
        if crate::commerce::vrai(pieces) || cran_ou_debutant(&self.cran).pieces != 0 {
            erreurs.extend(self.univers.verifier_pieces(
                &choix.pieces,
                &self.cran,
                choix.implant.as_deref(),
                "droit",
            ));
        }
        erreurs
    }

    /// Le nom, la motivation, le lien et le défaut (de 1 à leur maximum), l'allure (facultative), le sexe.
    pub fn verifier_roleplay(roleplay: &IndexMap<String, String>) -> Vec<String> {
        let mut erreurs = Vec::new();
        for cle in ["nom", "motivation", "lien", "defaut"] {
            let texte = blancs_resserres(roleplay.get(cle).map_or("", String::as_str));
            let maximum = longueur_max(cle);
            if !(1..=maximum).contains(&texte.chars().count()) {
                erreurs.push(format!("« {cle} » : de 1 à {maximum} caractères."));
            }
        }
        let allure_max = longueur_max("allure");
        if roleplay.get("allure").map_or(0, |a| a.chars().count()) > allure_max {
            erreurs.push(format!("« allure » : {allure_max} caractères au plus."));
        }
        let sexe = roleplay.get("sexe").map_or("", String::as_str);
        if !sexe.is_empty() && !SEXES.contains(&sexe) {
            erreurs.push(format!("« sexe » : {}.", SEXES.join(" ou ")));
        }
        erreurs
    }

    // --- Fixer une étape : vérifiée d'abord ---

    /// Fixe une étape après l'avoir vérifiée ([`EtapeInvalide`] sinon). Changer les caractéristiques ou le parcours
    /// efface ce qui en dépend.
    pub fn fixer(&mut self, etape: Etape) -> Result<(), EtapeInvalide> {
        let erreurs = match &etape {
            Etape::Caracteristiques(v) => self.verifier_caracteristiques(v),
            Etape::Parcours(v) => self.verifier_parcours(v),
            Etape::PointsParcours(v) => self.verifier_points_parcours(v),
            Etape::PointsPersonnels(v) => self.verifier_points_personnels(v),
            Etape::Domaines(v) => self.verifier_domaines(v),
            Etape::Equipement(v) => self.verifier_equipement(v),
            Etape::Roleplay(v) => Self::verifier_roleplay(v),
        };
        if !erreurs.is_empty() {
            return Err(EtapeInvalide::new(erreurs));
        }
        match etape {
            Etape::Caracteristiques(v) => {
                self.points_parcours.clear();
                self.points_personnels.clear();
                self.caracteristiques = v;
            }
            Etape::Parcours(v) => {
                if v != self.parcours {
                    self.points_parcours.clear();
                    self.points_personnels.clear();
                    self.equipement.clear();
                }
                self.parcours = v;
            }
            Etape::PointsParcours(v) => self.points_parcours = v,
            Etape::PointsPersonnels(v) => self.points_personnels = v,
            Etape::Domaines(v) => self.domaines = v,
            Etape::Equipement(v) => self.equipement = v,
            Etape::Roleplay(v) => {
                self.roleplay = v
                    .into_iter()
                    .map(|(k, texte)| (k, blancs_resserres(&texte)))
                    .collect();
            }
        }
        Ok(())
    }

    /// Le personnage, créé et vérifié par le moteur, et ce qu'il emporte en main.
    pub fn finaliser(&self) -> Result<(Personnage, Option<Depart>), EtapeInvalide> {
        let r = &self.roleplay;
        let champ = |cle: &str| {
            r.get(cle)
                .cloned()
                .ok_or_else(|| EtapeInvalide::new(vec![format!("'{cle}'")]))
        };
        let fiche = FicheCreation {
            nom: champ("nom")?,
            caracteristiques: self.caracteristiques.clone(),
            points_parcours: self.points_parcours.clone(),
            points_personnels: self.points_personnels.clone(),
            motivation: champ("motivation")?,
            lien: champ("lien")?,
            defaut: champ("defaut")?,
        };
        let mut perso = self
            .univers
            .creer_personnage(&self.parcours, &self.domaines, &self.cran, &fiche)
            .map_err(|e| EtapeInvalide::new(e.erreurs().to_vec()))?;
        perso.allure = r.get("allure").cloned().unwrap_or_default();
        perso.sexe = r.get("sexe").cloned().unwrap_or_default();
        let mut depart = None;
        if self.a_des_listes() {
            let choix = choix_depart(&self.equipement);
            depart = Some(
                self.univers
                    .equiper(&mut perso, &choix)
                    .map_err(|e| EtapeInvalide::new(e.erreurs))?,
            );
        }
        Ok((perso, depart))
    }
}

// --- Ce que le code propose : les chiffres ---------------------------------------------------------------

fn affinite(competence: &str) -> Caracteristique {
    AFFINITES
        .iter()
        .find(|(c, _)| *c == competence)
        .map_or(C::Intelligence, |(_, a)| *a)
}

/// 240 points à parts égales, puis 60 points vers les caractéristiques que demande le parcours, par pas de 5.
pub fn proposer_caracteristiques(b: &Brouillon) -> IndexMap<Caracteristique, i32> {
    let mut valeurs: IndexMap<Caracteristique, i32> =
        C::TOUTES.into_iter().map(|c| (c, BASE_CARACTERISTIQUE)).collect();
    let mut poids: IndexMap<Caracteristique, i32> = C::TOUTES.into_iter().map(|c| (c, 0)).collect();
    let competences = b.competences_parcours();
    let liste: Vec<&str> = if competences.is_empty() {
        AFFINITES.iter().map(|(c, _)| *c).collect()
    } else {
        competences.iter().map(String::as_str).collect()
    };
    for competence in liste {
        if let Some(p) = poids.get_mut(&affinite(competence)) {
            *p += 1;
        }
    }
    let mut reste = POINTS_CARACTERISTIQUES - valeurs.values().sum::<i32>();
    while reste > 0 {
        // la caractéristique la plus demandée, relativement à ce qu'elle a déjà reçu
        let mut choisie: Option<(Caracteristique, f64)> = None;
        for c in C::TOUTES {
            let valeur = valeurs.get(&c).copied().unwrap_or(0);
            if valeur + PAS > CARACTERISTIQUE_MAX {
                continue;
            }
            let rapport = f64::from(poids.get(&c).copied().unwrap_or(0))
                / (1.0 + f64::from(valeur - BASE_CARACTERISTIQUE) / f64::from(PAS));
            if choisie.is_none_or(|(_, meilleur)| rapport > meilleur) {
                choisie = Some((c, rapport));
            }
        }
        let Some((c, _)) = choisie else {
            break;
        };
        if let Some(v) = valeurs.get_mut(&c) {
            *v += PAS;
        }
        reste -= PAS;
    }
    valeurs
}

/// Donne à chaque compétence son montant sans dépasser son plafond ; ce qui déborde passe à la suivante, puis à
/// toutes celles qui ont encore de la place.
fn repartir(
    b: &Brouillon,
    competences: &[String],
    montants: &[i32],
    autres: &IndexMap<String, i32>,
) -> IndexMap<String, i32> {
    let mut points: IndexMap<String, i32> = IndexMap::new();
    let mut report = 0;
    let place: IndexMap<&str, i32> = competences
        .iter()
        .map(|c| {
            (
                c.as_str(),
                b.plafond(c) - b.base(c) - autres.get(c).copied().unwrap_or(0),
            )
        })
        .collect();
    let place_de = |c: &str| place.get(c).copied().unwrap_or(0);
    for (c, montant) in competences.iter().zip(montants) {
        let donne = (montant + report).min(place_de(c)).max(0);
        points.insert(c.clone(), donne);
        report = montant + report - donne;
    }
    for c in competences {
        if report <= 0 {
            break;
        }
        let deja = points.get(c).copied().unwrap_or(0);
        let donne = report.min(place_de(c) - deja);
        points.insert(c.clone(), deja + donne);
        report -= donne;
    }
    points.retain(|_, v| *v != 0);
    points
}

/// Les points de parcours, le cœur du métier d'abord (60, 50, 45…).
pub fn proposer_points_parcours(b: &Brouillon) -> IndexMap<String, i32> {
    repartir(
        b,
        &b.competences_parcours(),
        &MODELE_PARCOURS,
        &b.points_personnels,
    )
}

/// 30 en Esquive sans défense, 30 dans une arme sans compétence de combat, 20 en Perception, et le reste sur les
/// meilleures compétences du parcours qui ont encore de la place, puis sur les autres (un personnage aguerri ou
/// vétéran a plus de points que son métier ne peut en recevoir).
pub fn proposer_points_personnels(b: &Brouillon) -> IndexMap<String, i32> {
    let parcours = b.competences_parcours();
    let a = |c: &str| parcours.iter().any(|p| p == c);
    let mut voeux: Vec<(&str, i32)> = Vec::new();
    if !a("Esquive") {
        voeux.push(("Esquive", 30));
    }
    if !["Corps à corps", "Armes à distance", MAGIE].iter().any(|c| a(c)) {
        voeux.push(("Armes à distance", 30));
    }
    voeux.push(("Perception", 20));
    let deja: i32 = voeux.iter().map(|(_, m)| m).sum();
    let mut meilleures = parcours.clone();
    meilleures.sort_by_key(|c| -b.valeur(c));
    let mut competences: Vec<String> = voeux.iter().map(|(c, _)| c.to_string()).collect();
    competences.extend(
        meilleures
            .into_iter()
            .filter(|c| !voeux.iter().any(|(v, _)| v == c)),
    );
    let mut autres: Vec<String> = b
        .univers
        .competences_disponibles()
        .into_keys()
        .filter(|c| !competences.contains(c) && c != MAGIE)
        .collect();
    autres.sort();
    competences.extend(autres);
    let mut montants: Vec<i32> = voeux.iter().map(|(_, m)| *m).collect();
    montants.push(cran_ou_debutant(&b.cran).points_personnels - deja);
    montants.extend(std::iter::repeat_n(
        0,
        competences.len().saturating_sub(voeux.len() + 1),
    ));
    repartir(b, &competences, &montants, &b.points_parcours)
}

/// Deux domaines de magie au hasard, si l'univers en a.
pub fn proposer_domaines(b: &Brouillon, hasard: &mut Hasard) -> Vec<String> {
    if !(b.univers.magie_active && !b.univers.domaines.is_empty()) {
        return Vec::new();
    }
    let noms: Vec<String> = b.univers.domaines.iter().map(|d| d.nom.clone()).collect();
    echantillon(hasard, &noms, crate::magie::DOMAINES_PAR_PERSO)
}

/// Les options se valent toutes (REGLES.md 5) : une au hasard par case, et 2 objets racontés.
pub fn proposer_equipement(b: &Brouillon, hasard: &mut Hasard) -> Dict {
    let mut choix = Dict::new();
    let Some(listes) = b.univers.equipements.get(&b.parcours).filter(|l| !l.is_empty()) else {
        return choix;
    };
    for (case, cle) in [
        ("arme", "armes"),
        ("armure", "armures"),
        ("implant", "implants"),
        ("vehicule", "vehicules"),
    ] {
        let options = listes
            .get(cle)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        if let Some(option) = hasard.choisir(options) {
            choix.insert(case.into(), option.clone());
        }
    }
    let objets = listes
        .get("objets")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    choix.insert("objets".into(), Value::Array(echantillon(hasard, objets, 2)));
    if cran_ou_debutant(&b.cran).pieces != 0 {
        let implant = case_texte(&choix, "implant").map(str::to_string);
        let pieces = proposer_pieces(b, hasard, implant.as_deref());
        choix.insert(
            "pieces".into(),
            Value::from(pieces.into_iter().map(Value::from).collect::<Vec<_>>()),
        );
    }
    choix
}

/// Les pièces au-dessus du départ, tirées parmi celles de l'univers : une par sorte, que le corps accepte.
pub fn proposer_pieces(b: &Brouillon, hasard: &mut Hasard, implant: Option<&str>) -> Vec<String> {
    let possibles = b.univers.pieces_possibles();
    let sortes: Vec<&str> = possibles
        .values()
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let nombre = usize::try_from(cran_ou_debutant(&b.cran).pieces)
        .unwrap_or(0)
        .min(sortes.len());
    for _ in 0..50 {
        let tirees = echantillon(hasard, &sortes, nombre);
        let mut pieces = Vec::new();
        for sorte in tirees {
            let mut de_la_sorte: Vec<&String> = possibles
                .iter()
                .filter(|(_, s)| **s == sorte)
                .map(|(p, _)| p)
                .collect();
            de_la_sorte.sort();
            if let Some(piece) = hasard.choisir(&de_la_sorte) {
                pieces.push((*piece).clone());
            }
        }
        if b.univers
            .verifier_pieces(&pieces, &b.cran, implant, "droit")
            .is_empty()
        {
            return pieces;
        }
    }
    Vec::new()
}

/// « Tout proposer », côté code : tout sauf le roleplay. Le parcours est tiré au hasard s'il n'est pas choisi.
pub fn proposer_chiffres(
    b: &mut Brouillon,
    hasard: &mut Hasard,
    parcours: Option<&str>,
) -> Result<(), EtapeInvalide> {
    let parcours = match parcours.filter(|p| !p.is_empty()) {
        Some(p) => p.to_string(),
        None if !b.parcours.is_empty() => b.parcours.clone(),
        None => {
            let mut noms: Vec<&String> = b.univers.parcours.keys().collect();
            noms.sort();
            hasard.choisir(&noms).map(|p| (*p).clone()).unwrap_or_default()
        }
    };
    b.fixer(Etape::Parcours(parcours))?;
    b.fixer(Etape::Caracteristiques(proposer_caracteristiques(b)))?;
    b.fixer(Etape::PointsParcours(proposer_points_parcours(b)))?;
    b.fixer(Etape::PointsPersonnels(proposer_points_personnels(b)))?;
    b.fixer(Etape::Domaines(proposer_domaines(b, hasard)))?;
    b.fixer(Etape::Equipement(proposer_equipement(b, hasard)))?;
    Ok(())
}

// --- Ce que le LLM propose : la personnalité -------------------------------------------------------------

/// L'outil `proposer_personnage` : le nom et la personnalité, en texte libre que le code vérifie.
pub fn outil_personnage() -> Value {
    let requis: Vec<&str> = ROLEPLAY_MAX.iter().map(|(c, _)| *c).collect();
    json!({"type": "function", "function": {
    "name": "proposer_personnage",
    "description": "Donner au personnage un nom et une personnalité qui collent au cadre, à son métier et à \
                    son équipement.",
    "parameters": {"type": "object", "additionalProperties": false, "required": requis, "properties": {
        "nom": {"type": "string", "description": "Son nom, dans le style du cadre."},
        "motivation": {"type": "string", "description": "Ce que le personnage cherche, en une phrase."},
        "lien": {"type": "string",
                 "description": "Quelqu'un ou quelque chose qui compte à ses yeux, en une phrase."},
        "defaut": {"type": "string", "description": "Son défaut, en une phrase."},
        "allure": {"type": "string", "description": "Son apparence et son allure, en deux phrases."},
    }}}})
}

fn demande_personnalite(
    b: &Brouillon,
    erreurs: &[String],
    sexe: &str,
    initiales: &[char],
    lien: &str,
) -> Vec<Value> {
    let u = b.univers;
    let e = &b.equipement;
    let objets = textes(e, "objets").join(", ");
    let objets = if objets.is_empty() {
        "aucun".to_string()
    } else {
        objets
    };
    let equipement: Vec<String> = ["arme", "armure", "implant", "vehicule"]
        .iter()
        .filter(|c| crate::commerce::vrai(e.get(**c)))
        .map(|c| texte_python(e.get(*c)))
        .collect();
    let equipement = if equipement.is_empty() {
        "rien".to_string()
    } else {
        equipement.join(", ")
    };
    let initiales: Vec<String> = initiales.iter().map(char::to_string).collect();
    let mut texte = format!(
        "Univers : {} ({}). Cadre : {}\nLe personnage du joueur est {}, {} : {}\nÉquipement de départ : {equipement} \
         ; objets : {objets}.\nAppelle proposer_personnage avec son nom, sa motivation, son lien, son défaut et son \
         allure. Une phrase chacun (deux pour l'allure), en français, sans chiffres de jeu. Son lien : {lien}. \
         Surprends : évite la première silhouette qui te vient pour ce métier. Son prénom commence par l'une de ces \
         lettres, celle qui va le mieux au cadre : {}.",
        u.nom,
        u.genre,
        u.cadre,
        if sexe == "femme" { "une femme" } else { "un homme" },
        b.parcours,
        u.descriptions.get(&b.parcours).map_or("", String::as_str),
        initiales.join(", ")
    );
    if !erreurs.is_empty() {
        texte += &format!(
            "\nTa proposition précédente a des erreurs : {}",
            erreurs.join(" ; ")
        );
    }
    vec![
        json!({"role": "system", "content": "Tu aides un joueur à créer son personnage de jeu de rôle."}),
        json!({"role": "user", "content": texte}),
    ]
}

/// Le nom et la personnalité, par le LLM ; vérifiés par le code. `None` si le LLM n'y arrive pas : le joueur les
/// écrit lui-même. Sans `sexe` choisi (vide), le code tire au sort une femme ou un homme.
pub fn proposer_personnalite(
    serveur: &dyn Discuter,
    b: &Brouillon,
    budget: Option<u32>,
    hasard: &mut Hasard,
    sexe: &str,
) -> Result<Option<IndexMap<String, String>>, ErreurLLM> {
    let mut erreurs: Vec<String> = Vec::new();
    let sexe = if sexe.is_empty() {
        hasard.choisir(&SEXES).copied().unwrap_or(SEXES[1])
    } else {
        sexe
    };
    let lettres: Vec<char> = INITIALES.chars().collect();
    let mut initiales = echantillon(hasard, &lettres, 3);
    initiales.sort_unstable();
    let lien = hasard.choisir(&LIENS).copied().unwrap_or_default();
    let outil = outil_personnage();
    for _ in 0..ESSAIS {
        let messages = demande_personnalite(b, &erreurs, sexe, &initiales, lien);
        let reponse = interroger(serveur, &messages, &outil, budget)?;
        let arguments = match arguments_de(&reponse, "proposer_personnage") {
            None => {
                erreurs = vec!["tu n'as pas appelé l'outil proposer_personnage".to_string()];
                continue;
            }
            Some(None) => {
                erreurs = vec!["arguments illisibles".to_string()];
                continue;
            }
            Some(Some(arguments)) => arguments,
        };
        let mut roleplay: IndexMap<String, String> = ROLEPLAY_MAX
            .iter()
            .map(|(k, _)| (k.to_string(), blancs_resserres(&chaine(&arguments, k))))
            .collect();
        roleplay.insert("sexe".into(), sexe.to_string());
        erreurs = Brouillon::verifier_roleplay(&roleplay);
        if erreurs.is_empty() {
            return Ok(Some(roleplay));
        }
    }
    Ok(None)
}

/// Un brouillon complet : les chiffres par le code, la personnalité par le LLM (si un serveur répond).
pub fn tout_proposer<'a>(
    univers: &'a Univers,
    serveur: Option<&dyn Discuter>,
    budget: Option<u32>,
    hasard: &mut Hasard,
    parcours: Option<&str>,
    cran_de_depart: &str,
) -> Result<Brouillon<'a>, ErreurCreation> {
    let mut b = Brouillon::au_cran(univers, cran_de_depart);
    proposer_chiffres(&mut b, hasard, parcours)?;
    if let Some(serveur) = serveur
        && let Some(roleplay) = proposer_personnalite(serveur, &b, budget, hasard, "")?
    {
        b.fixer(Etape::Roleplay(roleplay))?;
    }
    Ok(b)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::generateur::tests::{bibliotheque, defaut, empreinte, outil, univers};
    use crate::llm::{Replique, ServeurScripte};
    use crate::personnage::{AGUERRI, VETERAN};
    use crate::univers::tests::cyberpunk;

    pub(crate) const ROLEPLAY: [(&str, &str); 5] = [
        ("nom", "Yuki Sato"),
        ("motivation", "Racheter la dette de sa mère."),
        ("lien", "Sa mère, malade."),
        ("defaut", "Ne sait pas dire non à un job."),
        ("allure", "Cheveux argentés, imper trop grand."),
    ];

    /// Le roleplay de Yuki, avec des changements.
    pub(crate) fn roleplay(changements: &[(&str, &str)]) -> IndexMap<String, String> {
        let mut r: IndexMap<String, String> = ROLEPLAY
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        for (k, v) in changements {
            r.insert(k.to_string(), v.to_string());
        }
        r
    }

    /// La réplique du LLM qui propose Yuki.
    pub(crate) fn personnalite(changements: &[(&str, &str)]) -> Replique {
        outil(
            "proposer_personnage",
            serde_json::to_value(roleplay(changements)).unwrap(),
        )
    }

    fn fantasy() -> Univers {
        univers(
            &crate::generateur::generer(
                bibliotheque(),
                &defaut("Fantasy", "Valombre", "Un royaume.", None),
            )
            .unwrap(),
        )
    }

    fn contient(erreur: &EtapeInvalide, morceau: &str) -> bool {
        erreur.to_string().contains(morceau)
    }

    fn parcours_tries(u: &Univers) -> Vec<String> {
        let mut noms: Vec<String> = u.parcours.keys().cloned().collect();
        noms.sort();
        noms
    }

    /// Un personnage proposé par le code et fixé avec le roleplay de la trame (sans allure).
    fn cree<'a>(
        univers: &'a Univers,
        cran_de_depart: &str,
        parcours: &str,
        graine: i128,
    ) -> (Brouillon<'a>, Personnage, Option<Depart>) {
        let mut b = Brouillon::au_cran(univers, cran_de_depart);
        proposer_chiffres(&mut b, &mut Hasard::avec_graine(graine), Some(parcours)).unwrap();
        b.fixer(Etape::Roleplay(roleplay_de_la_trame())).unwrap();
        let (perso, depart) = b.finaliser().unwrap();
        (b, perso, depart)
    }

    fn roleplay_de_la_trame() -> IndexMap<String, String> {
        let mut r = roleplay(&[]);
        r.shift_remove("allure");
        r
    }

    // --- test_creation.py : ce que le code propose ---

    #[test]
    fn tout_proposer_donne_un_personnage_valide() {
        let neo_tokyo = cyberpunk();
        for parcours in parcours_tries(&neo_tokyo) {
            let mut b = Brouillon::new(&neo_tokyo);
            proposer_chiffres(&mut b, &mut Hasard::avec_graine(3), Some(&parcours)).unwrap();
            b.fixer(Etape::Roleplay(roleplay(&[]))).unwrap();
            let (perso, _depart) = b.finaliser().unwrap();
            assert!(perso.parcours == parcours && perso.nom == "Yuki Sato" && perso.objets.len() == 2);
            assert_eq!(b.caracteristiques.values().sum::<i32>(), 300);
            assert_eq!(b.points_parcours.values().sum::<i32>(), 300);
            assert_eq!(b.points_personnels.values().sum::<i32>(), 100);
            // le code lui donne toujours une défense
            assert!(
                !b.avertissements().iter().any(|a| a.contains("Ni Corps à corps")),
                "{parcours}"
            );
        }
    }

    #[test]
    fn les_caracteristiques_suivent_le_parcours() {
        let neo_tokyo = cyberpunk();
        let solo = Brouillon {
            parcours: "Solo".into(),
            ..Brouillon::new(&neo_tokyo)
        };
        let netrunner = Brouillon {
            parcours: "Netrunner".into(),
            ..Brouillon::new(&neo_tokyo)
        };
        let (c_solo, c_net) = (
            proposer_caracteristiques(&solo),
            proposer_caracteristiques(&netrunner),
        );
        assert!(c_solo[&C::Force] > c_net[&C::Force] && c_net[&C::Intelligence] > c_solo[&C::Intelligence]);
        for valeurs in [&c_solo, &c_net] {
            assert_eq!(valeurs.values().sum::<i32>(), 300);
            assert!(valeurs.values().all(|v| (20..=80).contains(v)));
            assert!(valeurs[&C::Constitution] >= 40);
        }
    }

    #[test]
    fn la_magie_dans_un_univers_qui_l_a() {
        let fantasy = fantasy();
        let mage = fantasy
            .parcours
            .iter()
            .find(|(_, competences)| competences.iter().any(|c| c == MAGIE))
            .map(|(p, _)| p.clone())
            .unwrap();
        let mut b = Brouillon::new(&fantasy);
        proposer_chiffres(&mut b, &mut Hasard::avec_graine(5), Some(&mage)).unwrap();
        assert!(b.domaines.len() == 2 && b.valeur(MAGIE) <= 50);
        // les mêmes tirages que la 0.3
        assert_eq!(
            (mage.as_str(), b.domaines.clone()),
            ("Mage", vec!["Nécromancie".to_string(), "Guérison".to_string()])
        );
        b.fixer(Etape::Roleplay(roleplay(&[]))).unwrap();
        let (perso, depart) = b.finaliser().unwrap();
        assert!(perso.domaines == b.domaines && depart.is_none()); // pas encore de listes de départ en Fantasy
    }

    // --- test_creation.py : les vérifications ---

    #[test]
    fn les_etapes_sont_verifiees() {
        let neo_tokyo = cyberpunk();
        let mut b = Brouillon::new(&neo_tokyo);
        let e = b.fixer(Etape::Parcours("Astronaute".into())).unwrap_err();
        assert!(contient(&e, "Parcours inconnu"));
        b.fixer(Etape::Parcours("Netrunner".into())).unwrap();
        let toutes = |v: i32| C::TOUTES.into_iter().map(|c| (c, v)).collect::<IndexMap<_, _>>();
        let e = b.fixer(Etape::Caracteristiques(toutes(60))).unwrap_err();
        assert!(contient(&e, "300 points"));
        let fausses: IndexMap<C, i32> = [
            (C::Force, 90),
            (C::Constitution, 10),
            (C::Dexterite, 50),
            (C::Intelligence, 50),
            (C::Volonte, 50),
            (C::Presence, 50),
        ]
        .into_iter()
        .collect();
        let e = b.fixer(Etape::Caracteristiques(fausses)).unwrap_err();
        assert!(contient(&e, "de 20 à 80"));
        b.fixer(Etape::Caracteristiques(toutes(50))).unwrap();
        let points = |liste: &[(&str, i32)]| liste.iter().map(|(c, v)| (c.to_string(), *v)).collect();
        let e = b
            .fixer(Etape::PointsParcours(points(&[("Médecine", 300)])))
            .unwrap_err();
        assert!(contient(&e, "pas de points de parcours"));
        let e = b
            .fixer(Etape::PointsParcours(points(&[
                ("Technologie", 80),
                ("Investigation", 220),
            ])))
            .unwrap_err();
        assert!(contient(&e, "dépasserait 75"));
        let long = "x".repeat(41);
        let e = b.fixer(Etape::Roleplay(roleplay(&[("nom", &long)]))).unwrap_err();
        assert!(contient(&e, "de 1 à 40"));
    }

    #[test]
    fn changer_de_parcours_efface_ce_qui_en_depend() {
        let neo_tokyo = cyberpunk();
        let mut b = Brouillon::new(&neo_tokyo);
        proposer_chiffres(&mut b, &mut Hasard::avec_graine(1), Some("Solo")).unwrap();
        b.fixer(Etape::Parcours("Idol".into())).unwrap();
        assert!(b.points_parcours.is_empty() && b.equipement.is_empty());
    }

    #[test]
    fn l_avertissement_sans_defense() {
        let mut univers = cyberpunk();
        let sans_defense: Vec<String> = univers.parcours["Salaryman"]
            .iter()
            .map(|c| {
                if c == "Esquive" {
                    "Arts".to_string()
                } else {
                    c.clone()
                }
            })
            .collect();
        univers.parcours.insert("Salaryman".into(), sans_defense);
        let mut b = Brouillon {
            parcours: "Salaryman".into(),
            points_personnels: [("Perception".to_string(), 100)].into_iter().collect(), // tout mis ailleurs
            ..Brouillon::new(&univers)
        };
        assert!(b.avertissements().iter().any(|a| a.contains("Ni Corps à corps")));
        b.points_personnels = [("Esquive".to_string(), 30), ("Perception".to_string(), 70)]
            .into_iter()
            .collect();
        assert!(!b.avertissements().iter().any(|a| a.contains("Ni Corps à corps")));
    }

    // --- test_creation.py : la personnalité, par le LLM ---

    fn demande(serveur: &ServeurScripte, i: usize) -> String {
        serveur.recus.borrow()[i].0.last().unwrap()["content"]
            .as_str()
            .unwrap()
            .to_string()
    }

    #[test]
    fn le_llm_propose_la_personnalite() {
        let neo_tokyo = cyberpunk();
        let mut b = Brouillon::new(&neo_tokyo);
        let mut hasard = Hasard::avec_graine(2);
        proposer_chiffres(&mut b, &mut hasard, Some("Netrunner")).unwrap();
        // une relance : le nom manquait
        let serveur = ServeurScripte::new(vec![personnalite(&[("nom", "")]), personnalite(&[])]);
        let propose = proposer_personnalite(&serveur, &b, None, &mut hasard, "femme").unwrap();
        assert_eq!(propose, Some(roleplay(&[("sexe", "femme")])));
        let premiere = demande(&serveur, 0);
        assert!(premiere.contains("Netrunner") && premiere.contains(&neo_tokyo.nom));
        assert!(demande(&serveur, 1).contains("nom")); // la relance cite l'erreur
        let muet = ServeurScripte::new(vec![
            Replique::Texte("Hmm.".into()),
            Replique::Texte("Hmm.".into()),
        ]);
        assert_eq!(
            proposer_personnalite(&muet, &b, None, &mut hasard, "").unwrap(),
            None
        );
    }

    #[test]
    fn le_code_tire_une_femme_ou_un_homme() {
        let neo_tokyo = cyberpunk();
        let mut b = Brouillon::new(&neo_tokyo);
        proposer_chiffres(&mut b, &mut Hasard::avec_graine(2), Some("Netrunner")).unwrap();
        let mut hasard = Hasard::avec_graine(0);
        let (mut vus, mut initiales, mut liens) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        let mut premiers = Vec::new();
        for _ in 0..20 {
            let serveur = ServeurScripte::new(vec![personnalite(&[("nom", "")]), personnalite(&[])]);
            proposer_personnalite(&serveur, &b, None, &mut hasard, "").unwrap();
            let (premiere, relance) = (demande(&serveur, 0), demande(&serveur, 1));
            let sexe = ["une femme", "un homme"]
                .into_iter()
                .find(|s| premiere.contains(&format!("est {s},")))
                .unwrap();
            assert!(relance.contains(&format!("est {sexe},"))); // la relance garde le même tirage
            vus.insert(sexe);
            let lettres = premiere
                .split("au cadre : ")
                .nth(1)
                .unwrap()
                .split('.')
                .next()
                .unwrap()
                .to_string();
            assert!(lettres.split(", ").count() == 3 && relance.contains(&format!("au cadre : {lettres}.")));
            let lien = premiere
                .split("Son lien : ")
                .nth(1)
                .unwrap()
                .split(". Surprends")
                .next()
                .unwrap()
                .to_string();
            assert!(LIENS.contains(&lien.as_str()) && relance.contains(&format!("Son lien : {lien}. ")));
            premiers.push((sexe, lettres.clone(), lien.clone()));
            initiales.insert(lettres);
            liens.insert(lien);
        }
        assert!(vus.len() == 2 && initiales.len() > 10); // les initiales changent d'un tirage à l'autre
        assert!(liens.len() > 5); // le type de lien aussi
        // les mêmes tirages que la 0.3
        assert_eq!(
            premiers[..3],
            [
                (
                    "un homme",
                    "B, I, N".to_string(),
                    "une personne que le personnage protège sans qu'elle le sache".to_string()
                ),
                (
                    "un homme",
                    "J, M, P".to_string(),
                    "un amour, présent ou perdu".to_string()
                ),
                (
                    "une femme",
                    "E, J, R".to_string(),
                    "un enfant dont le personnage a la charge".to_string()
                ),
            ]
        );
    }

    #[test]
    fn tout_proposer_avec_et_sans_llm() {
        let neo_tokyo = cyberpunk();
        let serveur = ServeurScripte::new(vec![personnalite(&[])]);
        let avec = tout_proposer(
            &neo_tokyo,
            Some(&serveur),
            None,
            &mut Hasard::avec_graine(4),
            None,
            DEBUTANT,
        )
        .unwrap();
        assert_eq!(avec.roleplay["nom"], "Yuki Sato");
        let sans = tout_proposer(
            &neo_tokyo,
            None,
            None,
            &mut Hasard::avec_graine(4),
            None,
            DEBUTANT,
        )
        .unwrap();
        assert!(sans.roleplay.is_empty() && sans.parcours == avec.parcours);
        assert_eq!(sans.parcours, "Flic de la NeoPol"); // le même tirage que la 0.3
    }

    // --- Fidélité à la 0.3 : empreintes relevées avec le moteur Python ---

    #[test]
    fn tout_proposer_tire_comme_la_0_3() {
        let neo_tokyo = cyberpunk();
        for (cran_de_depart, attendu) in [
            (
                DEBUTANT,
                "c49cb1b82d89dcea913e9beeda2bdf03a93303d8b58bf163962330417458481e",
            ),
            (
                AGUERRI,
                "d099af2681335047f584c977d5d8d1a4910e1aae1e3c842a61e20b63169b409e",
            ),
            (
                VETERAN,
                "7377b73e61d3af69c26460de6d55de1bdf1937433389b875a6dc306a7156bdad",
            ),
        ] {
            let tous: Vec<Value> = parcours_tries(&neo_tokyo)
                .iter()
                .map(|parcours| {
                    let mut b = Brouillon::au_cran(&neo_tokyo, cran_de_depart);
                    proposer_chiffres(&mut b, &mut Hasard::avec_graine(3), Some(parcours)).unwrap();
                    let c: Dict = b
                        .caracteristiques
                        .iter()
                        .map(|(c, v)| (c.valeur().to_string(), Value::from(*v)))
                        .collect();
                    json!({"c": c, "pp": b.points_parcours, "pe": b.points_personnels, "e": b.equipement})
                })
                .collect();
            assert_eq!(empreinte(&tous), attendu, "{cran_de_depart}");
        }
    }

    #[test]
    fn la_demande_de_personnalite_est_celle_de_la_0_3() {
        let neo_tokyo = cyberpunk();
        let mut b = Brouillon::new(&neo_tokyo);
        proposer_chiffres(&mut b, &mut Hasard::avec_graine(2), Some("Netrunner")).unwrap();
        let serveur = ServeurScripte::new(vec![outil(
            "proposer_personnage",
            json!({"nom": "Yuki Sato", "motivation": "M.", "lien": "L.", "defaut": "D.", "allure": ""}),
        )]);
        proposer_personnalite(&serveur, &b, None, &mut Hasard::avec_graine(0), "").unwrap();
        assert_eq!(
            empreinte(&serveur.recus.borrow()[0].0),
            "3c2f38e92052ffa35e3ec31c7cba92036da3abb2e8c3b0953042805983ecfac8"
        );
        assert_eq!(
            empreinte(&outil_personnage()),
            "1b4d270318cd04429779a9bcc556942f1f6c9c09afa7a7dcc92dfc86dd1d642f"
        );
    }

    // --- test_trame.py : l'expérience de départ ---

    #[test]
    fn tout_proposer_a_chaque_cran() {
        let neo_tokyo = cyberpunk();
        for cran_de_depart in [AGUERRI, VETERAN] {
            let regle = cran(cran_de_depart).unwrap();
            for parcours in parcours_tries(&neo_tokyo) {
                let (b, perso, _) = cree(&neo_tokyo, cran_de_depart, &parcours, 3);
                assert_eq!(b.points_personnels.values().sum::<i32>(), regle.points_personnels);
                assert_eq!(b.points_parcours.values().sum::<i32>(), 300);
                assert!(
                    perso.cran == cran_de_depart && perso.competences.values().all(|v| *v <= regle.plafond)
                );
                assert_eq!(
                    b.equipement["pieces"].as_array().unwrap().len(),
                    usize::try_from(regle.pieces).unwrap(),
                    "{parcours}"
                );
            }
        }
    }

    #[test]
    fn un_debutant_ne_change_pas() {
        let neo_tokyo = cyberpunk();
        let (b, perso, _) = cree(&neo_tokyo, DEBUTANT, "Netrunner", 3);
        assert!(perso.cran == DEBUTANT && perso.argent == 2000 && !b.equipement.contains_key("pieces"));
        assert_eq!(b.points_personnels.values().sum::<i32>(), 100);
        assert!(perso.competences.values().all(|v| *v <= 75));
    }

    #[test]
    fn l_argent_monte_d_un_palier_par_cran() {
        let neo_tokyo = cyberpunk();
        let argent = |parcours: &str| -> Vec<i64> {
            [DEBUTANT, AGUERRI, VETERAN]
                .iter()
                .map(|c| cree(&neo_tokyo, c, parcours, 3).1.argent)
                .collect()
        };
        assert_eq!(argent("Netrunner"), [2000, 5000, 10000]);
        assert_eq!(argent("Ganger"), [500, 1000, 2000]);
    }

    #[test]
    fn les_plafonds_suivent_le_cran() {
        let neo_tokyo = cyberpunk();
        let mut b = Brouillon::au_cran(&neo_tokyo, DEBUTANT);
        b.fixer(Etape::Parcours("Netrunner".into())).unwrap();
        assert_eq!(
            (
                b.plafond("Technologie"),
                Brouillon::au_cran(&neo_tokyo, AGUERRI).plafond("Technologie"),
                Brouillon::au_cran(&neo_tokyo, VETERAN).plafond(MAGIE)
            ),
            (75, 85, 65)
        );
        let mut b = Brouillon::au_cran(&neo_tokyo, AGUERRI);
        proposer_chiffres(&mut b, &mut Hasard::avec_graine(1), Some("Netrunner")).unwrap();
        let e = b
            .fixer(Etape::PointsPersonnels(
                [("Perception".to_string(), 100)].into_iter().collect(),
            ))
            .unwrap_err();
        assert!(contient(&e, "200 points"));
    }

    fn avec_pieces(equipement: &Dict, changements: Value) -> Dict {
        let mut e = equipement.clone();
        for (cle, valeur) in changements.as_object().unwrap() {
            e.insert(cle.clone(), valeur.clone());
        }
        e
    }

    #[test]
    fn une_arme_ou_une_armure_au_dessus_remplace_celle_du_metier() {
        let neo_tokyo = cyberpunk();
        let mut b = Brouillon::au_cran(&neo_tokyo, VETERAN);
        proposer_chiffres(&mut b, &mut Hasard::avec_graine(1), Some("Solo")).unwrap();
        let equipement = avec_pieces(
            &b.equipement,
            json!({"pieces": ["Pistolet lourd Arasaka", "Armure tactique"]}),
        );
        b.fixer(Etape::Equipement(equipement)).unwrap();
        b.fixer(Etape::Roleplay(roleplay_de_la_trame())).unwrap();
        let (perso, depart) = b.finaliser().unwrap();
        let depart = depart.unwrap();
        assert_eq!(
            (depart.arme.as_deref(), depart.armure.as_deref()),
            (Some("Pistolet lourd Arasaka"), Some("Armure tactique"))
        );
        let noms: Vec<&str> = perso.inventaire.as_ref().unwrap()["objets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["nom"].as_str().unwrap())
            .collect();
        assert!(noms.contains(&"Pistolet lourd Arasaka") && noms.contains(&"Armure tactique"));
        let arme = b.equipement["arme"].as_str().unwrap_or("");
        assert!(!noms.contains(&arme) || arme == "Pistolet lourd Arasaka");
    }

    #[test]
    fn un_implant_au_dessus_s_ajoute_et_coute_sa_sante_mentale() {
        let neo_tokyo = cyberpunk();
        let mut b = Brouillon::au_cran(&neo_tokyo, AGUERRI);
        proposer_chiffres(&mut b, &mut Hasard::avec_graine(1), Some("Netrunner")).unwrap();
        let sans_piece = avec_pieces(&b.equipement, json!({"pieces": []}));
        // le cortex frontal demande d'abord un neuroport
        let paume = avec_pieces(
            &b.equipement,
            json!({"implant": "Paume d'interface", "pieces": ["Mémoire eidétique"]}),
        );
        let e = b.fixer(Etape::Equipement(paume)).unwrap_err();
        assert!(contient(&e, "neuroport"));
        let neuroport = avec_pieces(
            &b.equipement,
            json!({"implant": "Neuroport", "pieces": ["Mémoire eidétique"]}),
        );
        b.fixer(Etape::Equipement(neuroport)).unwrap();
        b.fixer(Etape::Roleplay(roleplay_de_la_trame())).unwrap();
        let (perso, _) = b.finaliser().unwrap();
        assert_eq!(perso.implants.last().unwrap()["nom"], "Mémoire eidétique");
        assert_eq!(perso.sm, perso.sm_max());
        let e = b.fixer(Etape::Equipement(sans_piece)).unwrap_err();
        assert!(contient(&e, "1 pièce"));
    }
}
