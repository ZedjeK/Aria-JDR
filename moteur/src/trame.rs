//! La trame d'une campagne (REGLES.md 14) : son type, et l'expérience de départ du personnage.
//!
//! Le type fixe la longueur de la trame (ses actes et ses missions principales), la vitesse de progression et la
//! façon d'ouvrir. Il est choisi à la création de la campagne, avec l'expérience de départ, et rangé dans le
//! dossier de la campagne (`campagne.json`) : la création du personnage, l'amorce puis la trame le relisent.
//!
//! La trame elle-même (REGLES.md 14.9 et 14.10) vit dans l'état du monde (`etat["trame"]`), donc dans la
//! sauvegarde. Le code la tient : l'antagoniste, l'acte en cours, les missions principales faites, les indices et
//! les couches du secret déjà ouvertes. Le MJ n'en reçoit que ce qu'il doit jouer maintenant (voir [`bloc`]).
//!
//! Ce qui touche à la carte du monde (la cicatrice d'une mission ratée, l'après-mission, les atouts de la finale,
//! la fin appliquée à la carte, l'épilogue, la mort et la suite) attend le portage du module `monde`.

use std::io;
use std::sync::OnceLock;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::campagne::{Campagne, blancs_resserres, ecrire_texte, lire_texte};
use crate::des::Des;
use crate::personnage::{AGUERRI, DEBUTANT, VETERAN, cran};
use crate::ressources;

// --- Les types de campagne ------------------------------------------------------------------------------

/// La façon d'ouvrir une campagne.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ouverture {
    /// « au cœur du problème »
    AuCoeur,
    /// « la situation lance le plan »
    Plan,
    /// « le quotidien »
    Quotidien,
}

impl Ouverture {
    /// Son nom, comme dans le moteur Python.
    pub fn valeur(self) -> &'static str {
        match self {
            Ouverture::AuCoeur => "au cœur du problème",
            Ouverture::Plan => "la situation lance le plan",
            Ouverture::Quotidien => "le quotidien",
        }
    }

    /// Ce que l'amorce doit savoir de l'ouverture (vide : l'amorce ordinaire).
    pub fn consigne(self) -> &'static str {
        match self {
            Ouverture::AuCoeur => {
                "L'ouverture se fait au cœur du problème : le commanditaire ou la menace est déjà dans la \
                 situation, et le personnage doit réagir tout de suite."
            }
            Ouverture::Plan => "",
            Ouverture::Quotidien => {
                "L'ouverture se fait sur le quotidien du personnage : la situation montre sa vie ordinaire, et le \
                 plan n'y apparaît que comme un détail qui cloche. Le vrai problème viendra plus tard."
            }
        }
    }

    /// Les faces du dé des jours avant la première mission principale (0 : tout de suite).
    pub fn premiere_piste(self) -> u32 {
        match self {
            Ouverture::AuCoeur => 0,
            Ouverture::Plan => 3,
            Ouverture::Quotidien => 5,
        }
    }
}

/// Le nom d'un type de campagne, tel qu'il s'écrit dans `campagne.json` et dans la sauvegarde.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NomDeType {
    #[serde(rename = "contrat")]
    Contrat,
    #[serde(rename = "courte")]
    Courte,
    #[serde(rename = "standard")]
    Standard,
    #[serde(rename = "longue")]
    Longue,
    #[serde(rename = "sans fin")]
    SansFin,
}

impl NomDeType {
    pub const TOUS: [NomDeType; 5] = [
        NomDeType::Contrat,
        NomDeType::Courte,
        NomDeType::Standard,
        NomDeType::Longue,
        NomDeType::SansFin,
    ];

    pub fn valeur(self) -> &'static str {
        match self {
            NomDeType::Contrat => CONTRAT,
            NomDeType::Courte => COURTE,
            NomDeType::Standard => STANDARD,
            NomDeType::Longue => LONGUE,
            NomDeType::SansFin => SANS_FIN,
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUS.into_iter().find(|t| t.valeur() == valeur)
    }

    /// Ce que ce type de campagne fixe.
    pub fn fiche(self) -> &'static TypeCampagne {
        match self {
            NomDeType::Contrat => &TYPES[0],
            NomDeType::Courte => &TYPES[1],
            NomDeType::Standard => &TYPES[2],
            NomDeType::Longue => &TYPES[3],
            NomDeType::SansFin => &TYPES[4],
        }
    }

    /// Les indices qu'il faut réunir pour ouvrir une couche du secret.
    pub fn indices_par_couche(self) -> usize {
        match self {
            NomDeType::Contrat => 1,
            NomDeType::Courte => 2,
            NomDeType::Standard | NomDeType::SansFin => 3,
            NomDeType::Longue => 4,
        }
    }

    /// Le danger des missions principales de chaque acte : il monte d'un cran par acte.
    pub fn dangers_par_acte(self) -> &'static [&'static str] {
        match self {
            NomDeType::Contrat => &["risquée"],
            NomDeType::Courte | NomDeType::Standard | NomDeType::SansFin => {
                &["risquée", "dangereuse", "très dangereuse"]
            }
            NomDeType::Longue => &[
                "simple",
                "risquée",
                "dangereuse",
                "très dangereuse",
                "exceptionnelle",
            ],
        }
    }
}

/// Ce que fixe un type de campagne.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypeCampagne {
    pub nom: NomDeType,
    /// Les missions principales de chaque acte.
    pub actes: &'static [i64],
    /// Par mission principale réussie.
    pub xp: i64,
    /// L'expérience de départ conseillée.
    pub depart: &'static str,
    pub ouverture: Ouverture,
    pub description: &'static str,
    /// Un arc terminé en ouvre un autre.
    pub sans_fin: bool,
}

impl TypeCampagne {
    /// Ce que l'amorce doit savoir de l'ouverture (vide : l'amorce ordinaire).
    pub fn consigne(&self) -> &'static str {
        self.ouverture.consigne()
    }

    /// Le nombre de missions principales de la trame.
    pub fn principales(&self) -> i64 {
        self.actes.iter().sum()
    }
}

pub const CONTRAT: &str = "contrat";
pub const COURTE: &str = "courte";
pub const STANDARD: &str = "standard";
pub const LONGUE: &str = "longue";
pub const SANS_FIN: &str = "sans fin";

/// Les cinq types de campagne, dans l'ordre du menu.
pub const TYPES: [TypeCampagne; 5] = [
    TypeCampagne {
        nom: NomDeType::Contrat,
        actes: &[1],
        xp: 0,
        depart: AGUERRI,
        ouverture: Ouverture::AuCoeur,
        description: "une seule mission, une soirée",
        sans_fin: false,
    },
    TypeCampagne {
        nom: NomDeType::Courte,
        actes: &[1, 2, 1],
        xp: 3,
        depart: AGUERRI,
        ouverture: Ouverture::AuCoeur,
        description: "3 actes, 4 missions principales",
        sans_fin: false,
    },
    TypeCampagne {
        nom: NomDeType::Standard,
        actes: &[2, 4, 2],
        xp: 2,
        depart: DEBUTANT,
        ouverture: Ouverture::Plan,
        description: "3 actes, 8 missions principales",
        sans_fin: false,
    },
    TypeCampagne {
        nom: NomDeType::Longue,
        actes: &[2, 3, 4, 3, 2],
        xp: 1,
        depart: DEBUTANT,
        ouverture: Ouverture::Quotidien,
        description: "5 actes, 14 missions principales",
        sans_fin: false,
    },
    TypeCampagne {
        nom: NomDeType::SansFin,
        actes: &[2, 4, 2],
        xp: 1,
        depart: DEBUTANT,
        ouverture: Ouverture::Quotidien,
        description: "des arcs qui s'enchaînent, sans dernière page",
        sans_fin: true,
    },
];

// --- Le format d'une campagne ---------------------------------------------------------------------------

/// Ce qui a été choisi à la création de la campagne.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Format {
    #[serde(rename = "type")]
    pub type_: NomDeType,
    pub cran: String,
}

impl Default for Format {
    fn default() -> Self {
        Self {
            type_: NomDeType::Standard,
            cran: DEBUTANT.to_string(),
        }
    }
}

/// Le format de la campagne ; celui par défaut si elle n'en a pas (une campagne d'avant) ou s'il est abîmé.
pub fn lire_format(campagne: &Campagne) -> Format {
    let lu = lire_texte(&campagne.format()).ok().and_then(|texte| {
        let donnees: Value = serde_json::from_str(&texte).ok()?;
        let type_ = NomDeType::depuis_valeur(donnees.get("type")?.as_str()?)?;
        let nom_du_cran = donnees.get("cran")?.as_str()?;
        cran(nom_du_cran)?;
        Some(Format {
            type_,
            cran: nom_du_cran.to_string(),
        })
    });
    lu.unwrap_or_default()
}

/// Range le format dans le dossier de la campagne (`campagne.json`).
pub fn ecrire_format(campagne: &Campagne, format: &Format) -> io::Result<()> {
    std::fs::create_dir_all(&campagne.dossier)?;
    let json = serde_json::to_string_pretty(format).map_err(io::Error::other)?;
    ecrire_texte(&campagne.format(), &format!("{json}\n"))
}

// --- La trame d'une campagne (REGLES.md 14.9 et 14.10) --------------------------------------------------

/// Les dangers d'une mission, du plus faible au plus fort.
pub const DANGERS: [&str; 6] = [
    "un service",
    "simple",
    "risquée",
    "dangereuse",
    "très dangereuse",
    "exceptionnelle",
];
/// Quelque chose cloche ; qui ; pourquoi.
pub const COUCHES: usize = 3;
pub const NOMS_DES_COUCHES: [&str; COUCHES] = ["Ce qui cloche", "Qui est derrière", "Toute la vérité"];
/// 1d5 jours de pause après le tournant d'un acte.
pub const PAUSE_APRES_UN_TOURNANT: u32 = 5;
pub const DETTE_DE_CICATRICE: i64 = 1000;
/// Les caractères d'un indice, au plus.
pub const INDICE_MAX: usize = 200;

pub const CONTACT_PERDU: &str = "un contact perdu";
pub const QUARTIER_QUI_BASCULE: &str = "un quartier qui bascule";
pub const DETTE: &str = "une dette";
pub const LIEN_BLESSE: &str = "une blessure pour le lien";
/// Ce que laisse une mission principale ratée, tiré par le code.
pub const CICATRICES: [&str; 4] = [CONTACT_PERDU, QUARTIER_QUI_BASCULE, DETTE, LIEN_BLESSE];
pub const ROLES_DES_ACTES: [&str; 3] = [
    "L'antagoniste reste dans l'ombre : le personnage ne croise que ses hommes et ses traces.",
    "L'antagoniste sait qu'on le cherche : il riposte, se couvre, achète ou menace.",
    "L'affrontement : l'antagoniste est à découvert, et il joue tout.",
];
const CONSIGNE_DE_REVELATION: &str =
    "Joue une scène de révélation : le personnage comprend, et tu le dis au joueur en clair.";

/// La consigne au MJ qui accompagne une cicatrice, pour celles qu'il raconte lui-même.
pub fn consigne_de_cicatrice(nature: &str) -> Option<&'static str> {
    match nature {
        CONTACT_PERDU => Some(
            "Un PNJ que le personnage connaît disparaît, se détourne de lui ou passe à l'ennemi : choisis \
             lequel, et note-le (noter_pnj).",
        ),
        LIEN_BLESSE => Some(
            "Son lien paie pour lui : blessé, menacé ou compromis. Raconte-le, et joue le choc s'il y en a un.",
        ),
        _ => None,
    }
}

/// Un personnage aguerri ou vétéran affronte plus fort : les crans de danger en plus.
pub fn cran_de_danger(nom_du_cran: &str) -> usize {
    match nom_du_cran {
        AGUERRI => 1,
        VETERAN => 2,
        _ => 0,
    }
}

/// Ce que les règles de la trame ne permettent pas : le message est renvoyé tel quel au MJ.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct TrameImpossible(pub String);

/// Un indice que le joueur a gagné.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Indice {
    pub jour: i64,
    pub texte: String,
}

/// Une cicatrice laissée par une mission principale ratée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cicatrice {
    pub jour: i64,
    pub nature: String,
}

/// La fin de la trame (REGLES.md 14.11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fin {
    pub finale_reussie: bool,
    pub jour: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mort: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nom: Option<String>,
}

/// La trame d'une campagne, telle qu'elle vit dans l'état du monde (`etat["trame"]`) : mêmes clés, dans le même
/// ordre, que la sauvegarde de la 0.3.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trame {
    #[serde(rename = "type")]
    pub type_: NomDeType,
    pub cran: String,
    pub antagoniste: String,
    pub visage: String,
    pub but: String,
    pub acte: i64,
    #[serde(default)]
    pub faites: i64,
    #[serde(default)]
    pub reussies: i64,
    #[serde(default)]
    pub ratees: i64,
    pub prochaine: i64,
    /// L'identifiant de l'offre de la mission principale en cours, s'il y en a une.
    #[serde(default)]
    pub principale: Option<String>,
    #[serde(default)]
    pub secret: Vec<String>,
    #[serde(default)]
    pub couches: i64,
    #[serde(default)]
    pub indices: Vec<Indice>,
    /// Les indices que le moteur doit au joueur, et que le MJ n'a pas encore décrits.
    #[serde(default)]
    pub dus: i64,
    /// Une enquête a déjà été faite dans cette scène.
    #[serde(default)]
    pub enquete: bool,
    #[serde(default)]
    pub cicatrices: Vec<Cicatrice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fin: Option<Fin>,
    /// Après la fin : « arrêtée » ou « continuée ».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apres: Option<String>,
}

/// La bibliothèque de la trame (`bibliotheque\trame.json`).
#[derive(Debug, Deserialize)]
struct Bibliotheque {
    buts: Vec<String>,
    visages: IndexMap<String, Vec<String>>,
}

fn bibliotheque() -> Result<&'static Bibliotheque, TrameImpossible> {
    static BIBLIOTHEQUE: OnceLock<Result<Bibliotheque, String>> = OnceLock::new();
    BIBLIOTHEQUE
        .get_or_init(|| ressources::lire_bibliotheque("trame.json").map_err(|e| e.to_string()))
        .as_ref()
        .map_err(|e| TrameImpossible(e.clone()))
}

/// Un élément d'une liste, tiré au dé comme `monde._choisir` du moteur Python (un dé à autant de faces que la
/// liste a d'éléments). `None` pour une liste vide, sans lancer de dé.
fn choisir<'a, T>(des: &mut Des, liste: &'a [T]) -> Option<&'a T> {
    let faces = u32::try_from(liste.len()).ok().filter(|&n| n > 0)?;
    let tire = usize::try_from(des.lancer(faces)).ok()?;
    liste.get(tire.checked_sub(1)?)
}

/// Tire la trame d'une campagne dans son monde : l'antagoniste (une faction de la carte), le visage qui se
/// cache derrière et ce qu'il veut. La première mission principale arrive tout de suite, ou quelques jours plus
/// tard, selon la façon d'ouvrir du type de campagne.
///
/// `genre` et `factions` sont ceux de l'état du monde (`etat["genre"]`, les clés de `etat["factions"]`) ; le
/// moteur Python rangeait la trame dans `etat["trame"]` : c'est ici à l'appelant de le faire.
pub fn creer(
    genre: &str,
    factions: &[&str],
    des: &mut Des,
    type_: NomDeType,
    nom_du_cran: &str,
    jour: i64,
) -> Result<Trame, TrameImpossible> {
    let b = bibliotheque()?;
    let visages = b
        .visages
        .get(genre)
        .or_else(|| b.visages.get("generique"))
        .ok_or_else(|| {
            TrameImpossible("La bibliothèque de la trame n'a pas de visages génériques.".into())
        })?;
    let attente = type_.fiche().ouverture.premiere_piste();
    let mut triees = factions.to_vec();
    triees.sort_unstable();
    let antagoniste = choisir(des, &triees).ok_or_else(|| {
        TrameImpossible("Pas de faction sur la carte : la trame n'a pas d'antagoniste.".into())
    })?;
    let visage = choisir(des, visages)
        .ok_or_else(|| TrameImpossible("La bibliothèque de la trame n'a pas de visages.".into()))?;
    let but = choisir(des, &b.buts)
        .ok_or_else(|| TrameImpossible("La bibliothèque de la trame n'a pas de buts.".into()))?;
    let prochaine = jour
        + if attente > 0 {
            i64::from(des.lancer(attente))
        } else {
            0
        };
    Ok(Trame {
        type_,
        cran: nom_du_cran.to_string(),
        antagoniste: antagoniste.to_string(),
        visage: visage.clone(),
        but: but.clone(),
        acte: 1,
        faites: 0,
        reussies: 0,
        ratees: 0,
        prochaine,
        principale: None,
        secret: Vec::new(),
        couches: 0,
        indices: Vec::new(),
        dus: 0,
        enquete: false,
        cicatrices: Vec::new(),
        fin: None,
        apres: None,
    })
}

/// L'élément `i` d'une liste, avec les indices négatifs de Python (-1 : le dernier).
fn element<T: Copy>(liste: &[T], i: i64) -> Option<T> {
    let longueur = i64::try_from(liste.len()).ok()?;
    let i = if i < 0 { longueur + i } else { i };
    liste.get(usize::try_from(i).ok()?).copied()
}

/// Le nombre d'actes de la trame.
pub fn nombre_d_actes(t: &Trame) -> i64 {
    i64::try_from(t.type_.fiche().actes.len()).unwrap_or(i64::MAX)
}

/// Le personnage est-il dans le dernier acte ?
pub fn dernier_acte(t: &Trame) -> bool {
    t.acte >= nombre_d_actes(t)
}

/// La trame a-t-elle trouvé sa fin ?
pub fn finie(t: &Trame) -> bool {
    t.fin.is_some()
}

/// La prochaine mission principale est-elle la dernière du dernier acte ?
pub fn est_la_finale(t: &Trame) -> bool {
    dernier_acte(t)
        && element(t.type_.fiche().actes, t.acte - 1).is_some_and(|missions| t.faites + 1 >= missions)
}

/// Le danger des missions principales de l'acte en cours, selon l'expérience de départ du personnage.
pub fn danger_principal(t: &Trame) -> &'static str {
    let par_acte = t.type_.dangers_par_acte();
    let longueur = i64::try_from(par_acte.len()).unwrap_or(i64::MAX);
    let danger = element(par_acte, t.acte.min(longueur) - 1).unwrap_or("risquée");
    let rang = DANGERS.iter().position(|d| *d == danger).unwrap_or(0) + cran_de_danger(&t.cran);
    DANGERS[rang.min(DANGERS.len() - 1)]
}

// --- Le secret et les indices ---------------------------------------------------------------------------

/// Une révélation à jouer : une couche du secret vient de s'ouvrir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revelation {
    pub couche: String,
    pub ce_qu_il_comprend: String,
    pub consigne: String,
}

/// Les trois couches du secret, écrites à l'amorce : ce qui cloche, qui, pourquoi. Il en faut trois, ou aucune.
pub fn poser_le_secret(t: &mut Trame, couches: &[String]) {
    let ecrites: Vec<String> = couches.iter().filter(|c| !c.is_empty()).cloned().collect();
    t.secret = if ecrites.len() == COUCHES {
        ecrites
    } else {
        Vec::new()
    };
}

/// Ouvre les couches que les indices réunis permettent ; la dernière attend le dernier acte. Renvoie les
/// révélations à jouer.
fn ouvrir_les_couches(t: &mut Trame) -> Vec<Revelation> {
    let mut ouvrables = (t.indices.len() / t.type_.indices_par_couche()).min(COUCHES);
    if !dernier_acte(t) {
        ouvrables = ouvrables.min(COUCHES - 1);
    }
    let ouvrables = i64::try_from(ouvrables).unwrap_or(0);
    let mut revelations = Vec::new();
    while t.couches < ouvrables {
        t.couches += 1;
        let rang = usize::try_from(t.couches - 1).unwrap_or(usize::MAX);
        let texte = t.secret.get(rang).cloned().unwrap_or_default();
        revelations.push(Revelation {
            couche: NOMS_DES_COUCHES
                .get(rang)
                .copied()
                .unwrap_or_default()
                .to_string(),
            ce_qu_il_comprend: texte,
            consigne: CONSIGNE_DE_REVELATION.to_string(),
        });
    }
    revelations
}

/// Le moteur doit un indice au joueur : le MJ le décrira avec l'outil indice.
pub fn accorder_un_indice(t: &mut Trame) {
    t.dus += 1;
}

/// L'indice nettoyé ; refusé s'il est vide ou trop long.
pub fn texte_d_indice(description: &str) -> Result<String, TrameImpossible> {
    let texte = blancs_resserres(description);
    let longueur = texte.chars().count();
    if longueur == 0 || longueur > INDICE_MAX {
        return Err(TrameImpossible(format!(
            "L'indice : une phrase, {INDICE_MAX} caractères au plus ({longueur} ici)."
        )));
    }
    Ok(texte)
}

/// Range l'indice décrit par le MJ, et ouvre les couches qu'il permet. Renvoie les révélations à jouer.
pub fn noter_un_indice(
    t: &mut Trame,
    jour: i64,
    description: &str,
) -> Result<Vec<Revelation>, TrameImpossible> {
    let texte = texte_d_indice(description)?;
    t.indices.push(Indice { jour, texte });
    Ok(ouvrir_les_couches(t))
}

/// Les indices au-delà de ce que demandent les trois couches : ils serviront dans la mission finale.
pub fn indices_en_trop(t: &Trame) -> usize {
    t.indices
        .len()
        .saturating_sub(COUCHES * t.type_.indices_par_couche())
}

// --- Ce que le MJ et le joueur en lisent ----------------------------------------------------------------

/// Le rôle de l'antagoniste dans l'acte en cours.
pub fn role_de_l_acte(t: &Trame) -> &'static str {
    if nombre_d_actes(t) == 1 || dernier_acte(t) {
        ROLES_DES_ACTES[2]
    } else if t.acte == 1 {
        ROLES_DES_ACTES[0]
    } else {
        ROLES_DES_ACTES[1]
    }
}

/// Ce que le MJ sait de la trame à cet instant : l'antagoniste, l'acte, ce que le personnage a compris, et la
/// seule couche du secret qu'il peut semer. Jamais la suite. Vide sans trame.
pub fn bloc(trame: Option<&Trame>) -> String {
    let Some(t) = trame else {
        return String::new();
    };
    let mut lignes = vec![
        "### La trame (pour toi seul)".to_string(),
        String::new(),
        format!(
            "- L'antagoniste : {} ; derrière, {}. Il veut {}.",
            t.antagoniste, t.visage, t.but
        ),
    ];
    if finie(t) {
        lignes.push("- La trame est terminée.".to_string());
        return lignes.join("\n") + "\n";
    }
    lignes.push(format!(
        "- Acte {} sur {}. {}",
        t.acte,
        nombre_d_actes(t),
        role_de_l_acte(t)
    ));
    let couches = usize::try_from(t.couches).unwrap_or(0);
    for (nom, texte) in NOMS_DES_COUCHES.iter().zip(&t.secret).take(couches) {
        lignes.push(format!(
            "- Le personnage a compris — {} : {texte}",
            nom.to_lowercase()
        ));
    }
    if couches < COUCHES
        && let Some(a_decouvrir) = t.secret.get(couches)
    {
        lignes.push(format!(
            "- Ce qu'il doit encore découvrir, que tu sèmes sans jamais le dire : {a_decouvrir}"
        ));
    }
    lignes.push(
        "- Tu ne relances jamais la trame de toi-même : la mission principale attend que le joueur y aille. \
         Deviner n'est pas prouver : tant qu'il n'a pas compris, les PNJ nient."
            .to_string(),
    );
    if t.dus != 0 {
        lignes.push("- Un indice est dû au joueur : décris-le avec l'outil indice.".to_string());
    }
    lignes.join("\n") + "\n"
}

/// Pour le joueur : ce que son personnage a compris, et ses indices dans l'ordre. Jamais ce qui manque.
pub fn pistes(trame: Option<&Trame>) -> Vec<String> {
    let Some(t) = trame else {
        return vec!["Pas de trame dans cette campagne (elle date d'avant).".to_string()];
    };
    let mut lignes = Vec::new();
    let couches = usize::try_from(t.couches).unwrap_or(0);
    let compris: Vec<String> = NOMS_DES_COUCHES
        .iter()
        .zip(&t.secret)
        .take(couches)
        .map(|(nom, texte)| format!("  {nom} — {texte}"))
        .collect();
    if !compris.is_empty() {
        lignes.push("Ce que tu as compris :".to_string());
        lignes.extend(compris);
    }
    if !t.indices.is_empty() {
        lignes.push("Tes indices :".to_string());
        lignes.extend(
            t.indices
                .iter()
                .map(|i| format!("  Jour {} — {}", i.jour, i.texte)),
        );
    }
    if lignes.is_empty() {
        lignes.push("Aucune piste pour l'instant.".to_string());
    }
    lignes
}

// --- La fin (REGLES.md 14.11) ---------------------------------------------------------------------------

pub const TRIOMPHE: &str = "triomphe";
pub const VICTOIRE_AMERE: &str = "victoire amère";
pub const DEFAITE_HONORABLE: &str = "défaite honorable";
pub const CHUTE: &str = "chute";
pub const MORT: &str = "mort";
pub const REUSSI: &str = "contrat réussi";
pub const RATE: &str = "contrat raté";
pub const ATOUTS_MAX: usize = 3;
pub const FAIBLESSE: &str = "une faiblesse de l'antagoniste";
pub const RENFORTS: &str = "des renforts";
pub const ENTREE_SURE: &str = "une entrée sûre";
/// Les points de contrôle que l'antagoniste perd, battu, dans tous ses quartiers.
pub const PERTE_DE_L_ANTAGONISTE: i64 = 3;
/// Les points de contrôle que l'antagoniste gagne, vainqueur, dans tous ses quartiers.
pub const GAIN_DE_L_ANTAGONISTE: i64 = 2;
/// 1d20 + 10 jours entre deux arcs.
pub const PAUSE_ENTRE_DEUX_ARCS: (u32, i64) = (20, 10);
pub const ARRET: &str = "arrêtée";
pub const SUITE: &str = "continuée";
/// Ce que valent les hommes de l'antagoniste dans la finale, selon l'expérience de départ du personnage.
pub const MENACES: [(&str, i32); 4] = [("faible", 40), ("moyenne", 55), ("forte", 70), ("élite", 80)];

/// Le rang de menace des hommes de l'antagoniste dans la finale, selon le cran du personnage.
pub fn menace_par_cran(nom_du_cran: &str) -> Option<usize> {
    match nom_du_cran {
        DEBUTANT => Some(1),
        AGUERRI => Some(2),
        VETERAN => Some(3),
        _ => None,
    }
}

/// Le cran d'après (le vétéran reste vétéran).
pub fn cran_suivant(nom_du_cran: &str) -> Option<&'static str> {
    match nom_du_cran {
        DEBUTANT => Some(AGUERRI),
        AGUERRI | VETERAN => Some(VETERAN),
        _ => None,
    }
}

/// La menace des hommes de l'antagoniste dans la finale : son nom, et leur pourcentage de combat.
pub fn menace_finale(t: &Trame, affaiblie: bool) -> (&'static str, i32) {
    let rang = menace_par_cran(&t.cran)
        .unwrap_or(1)
        .saturating_sub(usize::from(affaiblie));
    MENACES[rang.min(MENACES.len() - 1)]
}

/// La fin que le code donne à la campagne : la finale, et la part de missions principales réussies. `None` tant
/// que la trame n'est pas finie.
pub fn nom_de_la_fin(t: &Trame) -> Option<&'static str> {
    let fin = t.fin.as_ref()?;
    if fin.mort == Some(true) {
        return Some(MORT);
    }
    if nombre_d_actes(t) == 1 {
        return Some(if fin.finale_reussie { REUSSI } else { RATE });
    }
    // Les nombres de missions sont petits : la division en flottants est exacte au même arrondi que Python.
    let part = t.reussies as f64 / t.type_.fiche().principales() as f64;
    Some(if fin.finale_reussie {
        if part >= 0.75 { TRIOMPHE } else { VICTOIRE_AMERE }
    } else if part >= 0.5 {
        DEFAITE_HONORABLE
    } else {
        CHUTE
    })
}

/// La suite de la campagne a-t-elle été décidée (arrêtée ou continuée) ?
pub fn suite_decidee(t: &Trame) -> bool {
    t.apres.is_some()
}

/// La campagne a-t-elle été arrêtée après sa fin ?
pub fn arretee(trame: Option<&Trame>) -> bool {
    trame.is_some_and(|t| t.apres.as_deref() == Some(ARRET))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campagne::essai::DossierTemporaire;
    use crate::campagne::texte_pour_le_disque;

    const SECRET: [&str; 3] = [
        "Les comptes de la clinique sont faux.",
        "Helix paie le docteur Mori.",
        "Helix teste un implant sur les pauvres.",
    ];
    /// Les factions du petit monde des tests du moteur Python (tests.test_monde.petit).
    const FACTIONS: [&str; 3] = ["Lames", "Rats", "Helix"];

    fn secret() -> Vec<String> {
        SECRET.iter().map(|s| s.to_string()).collect()
    }

    /// Le petit monde, avec Helix pour antagoniste et une mission principale prête à s'ouvrir.
    fn avec_trame(type_: NomDeType, avec_secret: bool) -> Trame {
        // Helix, le chef en personne, le premier but (et 1 jour d'attente si le type en tire un).
        let des_lances = if type_.fiche().ouverture.premiere_piste() > 0 {
            4
        } else {
            3
        };
        let mut des = Des::truques(&vec![1; des_lances]);
        let mut t = creer("Cyberpunk", &FACTIONS, &mut des, type_, DEBUTANT, 1).unwrap();
        t.prochaine = 1;
        if avec_secret {
            poser_le_secret(&mut t, &secret());
        }
        t
    }

    // --- test_trame.py ---

    #[test]
    fn les_cinq_types() {
        let noms: Vec<&str> = TYPES.iter().map(|t| t.nom.valeur()).collect();
        assert_eq!(noms, ["contrat", "courte", "standard", "longue", "sans fin"]);
        assert_eq!(TYPES.map(|t| t.principales()), [1, 4, 8, 14, 8]);
        assert_eq!(TYPES.map(|t| t.xp), [0, 3, 2, 1, 1]);
        assert!(
            NomDeType::Courte.fiche().depart == AGUERRI && NomDeType::Standard.fiche().depart == DEBUTANT
        );
        assert!(NomDeType::SansFin.fiche().sans_fin);
        assert!(NomDeType::Contrat.fiche().consigne().contains("cœur du problème"));
        assert_eq!(NomDeType::Standard.fiche().consigne(), "");
        assert!(NomDeType::Longue.fiche().consigne().contains("quotidien"));
        for t in NomDeType::TOUS {
            assert_eq!(t.fiche().nom, t);
            assert_eq!(NomDeType::depuis_valeur(t.valeur()), Some(t));
        }
    }

    #[test]
    fn le_format_d_une_campagne() {
        let dossier = DossierTemporaire::new();
        let c = Campagne::new(dossier.chemin().join("osaka"));
        // Une campagne d'avant : le format par défaut.
        assert_eq!(
            lire_format(&c),
            Format {
                type_: NomDeType::Standard,
                cran: DEBUTANT.into()
            }
        );
        let courte = Format {
            type_: NomDeType::Courte,
            cran: AGUERRI.into(),
        };
        ecrire_format(&c, &courte).unwrap();
        assert_eq!(lire_format(&c), courte);
        // Relevé avec le moteur Python de la 0.3 (trame.ecrire_format).
        let attendu = "{\n  \"type\": \"courte\",\n  \"cran\": \"aguerri\"\n}\n";
        assert_eq!(
            std::fs::read(c.format()).unwrap(),
            texte_pour_le_disque(attendu).as_bytes()
        );
        ecrire_texte(&c.format(), "{\"type\": \"épique\", \"cran\": \"aguerri\"}").unwrap();
        assert_eq!(lire_format(&c), Format::default()); // un type inconnu ne casse rien
        ecrire_texte(&c.format(), "{\"type\": \"longue\", \"cran\": \"légende\"}").unwrap();
        assert_eq!(lire_format(&c), Format::default());
        ecrire_texte(&c.format(), "{").unwrap();
        assert_eq!(lire_format(&c), Format::default());
        ecrire_texte(
            &c.format(),
            "{\"type\": \"sans fin\", \"cran\": \"vétéran\", \"autre\": 1}",
        )
        .unwrap();
        assert_eq!(
            lire_format(&c),
            Format {
                type_: NomDeType::SansFin,
                cran: VETERAN.into()
            }
        );
    }

    // --- test_trame_campagne.py ---

    #[test]
    fn la_trame_tire_son_antagoniste() {
        let t = creer(
            "Cyberpunk",
            &FACTIONS,
            &mut Des::truques(&[2, 3, 4, 2]),
            NomDeType::Standard,
            AGUERRI,
            1,
        )
        .unwrap();
        assert_eq!(t.antagoniste, "Lames");
        assert!(t.visage.starts_with("un bailleur de fonds"));
        assert_eq!(t.but, "prendre un territoire qui lui résiste");
        assert_eq!(t.prochaine, 3); // le plan : 1d3 jours
        assert_eq!((t.acte, t.faites, t.couches), (1, 0, 0));
        assert!(t.indices.is_empty() && t.secret.is_empty());
        // Au cœur du problème : tout de suite ; le quotidien : 1d5 jours.
        let courte = creer(
            "Cyberpunk",
            &FACTIONS,
            &mut Des::truques(&[1, 1, 1]),
            NomDeType::Courte,
            DEBUTANT,
            1,
        );
        assert_eq!(courte.unwrap().prochaine, 1);
        let longue = creer(
            "Cyberpunk",
            &FACTIONS,
            &mut Des::truques(&[1, 1, 1, 5]),
            NomDeType::Longue,
            DEBUTANT,
            1,
        );
        assert_eq!(longue.unwrap().prochaine, 6);
        assert_eq!(bloc(None), "");
        assert!(
            creer(
                "Cyberpunk",
                &[],
                &mut Des::truques(&[]),
                NomDeType::Standard,
                DEBUTANT,
                1
            )
            .is_err()
        );
    }

    #[test]
    fn la_trame_s_ecrit_comme_dans_la_sauvegarde() {
        // Relevé avec le moteur Python de la 0.3 : json.dumps(trame.creer(petit(), Imposes(1, 1, 1, 1))).
        let t = avec_trame(NomDeType::Standard, false);
        let json = serde_json::to_string(&t).unwrap();
        assert_eq!(json, TRAME_PYTHON);
        let relue: Trame = serde_json::from_str(TRAME_PYTHON).unwrap();
        assert_eq!(relue, t);
        let mut finie = t.clone();
        finie.fin = Some(Fin {
            finale_reussie: false,
            jour: 9,
            mort: Some(true),
            nom: Some(MORT.into()),
        });
        finie.apres = Some(ARRET.into());
        let json = serde_json::to_string(&finie).unwrap();
        assert!(json.ends_with(
            r#""cicatrices":[],"fin":{"finale_reussie":false,"jour":9,"mort":true,"nom":"mort"},"apres":"arrêtée"}"#
        ));
        assert_eq!(serde_json::from_str::<Trame>(&json).unwrap(), finie);
    }

    const TRAME_PYTHON: &str = concat!(
        r#"{"type":"standard","cran":"débutant","antagoniste":"Helix","visage":"le chef en personne","#,
        r#""but":"s'emparer de quelque chose qui ne lui appartient pas","acte":1,"faites":0,"reussies":0,"#,
        r#""ratees":0,"prochaine":1,"principale":null,"secret":[],"couches":0,"indices":[],"dus":0,"#,
        r#""enquete":false,"cicatrices":[]}"#
    );

    #[test]
    fn le_danger_monte_d_un_cran_par_acte() {
        let dangers = |type_: NomDeType, nom_du_cran: &str| -> Vec<&'static str> {
            let mut t = avec_trame(type_, false);
            t.cran = nom_du_cran.to_string();
            (1..=nombre_d_actes(&t))
                .map(|acte| {
                    t.acte = acte;
                    danger_principal(&t)
                })
                .collect()
        };
        let standard = dangers(NomDeType::Standard, DEBUTANT);
        assert_eq!(standard, ["risquée", "dangereuse", "très dangereuse"]);
        assert_eq!(standard, dangers(NomDeType::Courte, DEBUTANT));
        assert_eq!(
            dangers(NomDeType::Longue, DEBUTANT),
            [
                "simple",
                "risquée",
                "dangereuse",
                "très dangereuse",
                "exceptionnelle"
            ]
        );
        assert_eq!(
            dangers(NomDeType::Standard, AGUERRI),
            ["dangereuse", "très dangereuse", "exceptionnelle"]
        );
        // Jamais au-delà.
        assert_eq!(
            dangers(NomDeType::Standard, VETERAN),
            ["très dangereuse", "exceptionnelle", "exceptionnelle"]
        );
        assert_eq!(dangers(NomDeType::Contrat, DEBUTANT), ["risquée"]);
    }

    #[test]
    fn les_couches_s_ouvrent_avec_les_indices() {
        let mut t = avec_trame(NomDeType::Standard, true); // standard : 3 indices par couche
        assert!(
            noter_un_indice(&mut t, 2, "Un reçu au nom de Mori.")
                .unwrap()
                .is_empty()
        );
        assert!(noter_un_indice(&mut t, 2, "Un badge.").unwrap().is_empty());
        let [r] = noter_un_indice(&mut t, 3, "  Une vidéo   de la clinique. ")
            .unwrap()
            .try_into()
            .unwrap();
        assert_eq!(r.couche, "Ce qui cloche");
        assert_eq!(r.ce_qu_il_comprend, SECRET[0]);
        assert!(r.consigne.contains("révélation"));
        assert_eq!(
            t.indices.last(),
            Some(&Indice {
                jour: 3,
                texte: "Une vidéo de la clinique.".into()
            })
        );
        assert_eq!(t.couches, 1);
        let mut revelations = Vec::new();
        for n in 0..3 {
            revelations = noter_un_indice(&mut t, 4, &format!("Indice {n}.")).unwrap();
        }
        assert_eq!(revelations[0].couche, "Qui est derrière");
        assert_eq!(t.couches, 2);
        for n in 0..4 {
            // Tous les indices sont là, mais la dernière couche attend le dernier acte.
            assert!(
                noter_un_indice(&mut t, 5, &format!("Autre {n}."))
                    .unwrap()
                    .is_empty()
            );
        }
        assert_eq!(t.couches, 2);
        assert_eq!(indices_en_trop(&t), 1);
        let erreur = noter_un_indice(&mut t, 5, &"x".repeat(201)).unwrap_err();
        assert_eq!(
            erreur.0,
            "L'indice : une phrase, 200 caractères au plus (201 ici)."
        );
        assert!(noter_un_indice(&mut t, 5, "  ").is_err());
        assert_eq!(t.indices.len(), 10);
    }

    #[test]
    fn sans_secret_ecrit_les_couches_s_ouvrent_quand_meme() {
        let mut t = avec_trame(NomDeType::Contrat, false);
        let une_seule = ["une seule", "", ""].map(String::from);
        poser_le_secret(&mut t, &une_seule); // il en faut trois, ou aucune
        assert!(t.secret.is_empty());
        let [r] = noter_un_indice(&mut t, 1, "Un reçu.")
            .unwrap()
            .try_into()
            .unwrap();
        assert_eq!(r.ce_qu_il_comprend, "");
        assert_eq!(t.couches, 1);
    }

    #[test]
    fn ce_que_le_mj_lit_de_la_trame() {
        let mut t = avec_trame(NomDeType::Standard, true);
        let texte = bloc(Some(&t));
        assert!(texte.contains("L'antagoniste : Helix ; derrière, le chef en personne. Il veut s'emparer"));
        assert!(
            texte.contains("Acte 1 sur 3. L'antagoniste reste dans l'ombre") && texte.contains(SECRET[0])
        );
        // Il ne peut pas lâcher ce qu'il n'a pas sous les yeux.
        assert!(!texte.contains(SECRET[1]) && !texte.contains(SECRET[2]));
        assert!(texte.contains("Tu ne relances jamais la trame") && !texte.contains("Un indice est dû"));
        (t.couches, t.dus) = (1, 1);
        let texte = bloc(Some(&t));
        assert!(texte.contains(&format!(
            "Le personnage a compris — ce qui cloche : {}",
            SECRET[0]
        )));
        assert!(texte.contains("Un indice est dû"));
        assert!(texte.contains(&format!("que tu sèmes sans jamais le dire : {}", SECRET[1])));
        assert!(!texte.contains(SECRET[2]));
        assert_eq!(texte, BLOC_PYTHON);
        t.fin = Some(Fin {
            finale_reussie: true,
            jour: 9,
            mort: None,
            nom: None,
        });
        assert!(bloc(Some(&t)).contains("La trame est terminée."));
    }

    /// Relevé avec le moteur Python de la 0.3 : trame.bloc(e), une couche ouverte et un indice dû.
    const BLOC_PYTHON: &str = "### La trame (pour toi seul)\n\n\
        - L'antagoniste : Helix ; derrière, le chef en personne. Il veut s'emparer de quelque chose qui ne lui \
        appartient pas.\n\
        - Acte 1 sur 3. L'antagoniste reste dans l'ombre : le personnage ne croise que ses hommes et ses traces.\n\
        - Le personnage a compris — ce qui cloche : Les comptes de la clinique sont faux.\n\
        - Ce qu'il doit encore découvrir, que tu sèmes sans jamais le dire : Helix paie le docteur Mori.\n\
        - Tu ne relances jamais la trame de toi-même : la mission principale attend que le joueur y aille. \
        Deviner n'est pas prouver : tant qu'il n'a pas compris, les PNJ nient.\n\
        - Un indice est dû au joueur : décris-le avec l'outil indice.\n";

    #[test]
    fn les_pistes_du_joueur() {
        let mut t = avec_trame(NomDeType::Standard, true);
        assert_eq!(pistes(Some(&t)), ["Aucune piste pour l'instant."]);
        assert!(pistes(None)[0].contains("avant"));
        for n in 0..4 {
            noter_un_indice(&mut t, 2 + n, &format!("Indice {n}.")).unwrap();
        }
        let lignes = pistes(Some(&t));
        assert_eq!(
            lignes[..2],
            [
                "Ce que tu as compris :".to_string(),
                format!("  Ce qui cloche — {}", SECRET[0])
            ]
        );
        assert_eq!(lignes[2], "Tes indices :");
        assert_eq!(lignes.last().unwrap(), "  Jour 5 — Indice 3.");
        assert_eq!(lignes.len(), 7);
        assert!(
            !lignes
                .iter()
                .any(|l| l.contains(SECRET[1]) || l.contains("manque"))
        );
    }

    // --- Ce qui ne dépend pas de la carte, vérifié contre le moteur Python ---

    #[test]
    fn la_finale_et_le_nom_de_la_fin() {
        let mut t = avec_trame(NomDeType::Courte, true); // actes de 1, 2 et 1 missions
        assert!(!est_la_finale(&t));
        t.acte = 3;
        assert!(est_la_finale(&t) && dernier_acte(&t) && role_de_l_acte(&t) == ROLES_DES_ACTES[2]);
        t.acte = 2;
        assert_eq!(role_de_l_acte(&t), ROLES_DES_ACTES[1]);
        assert_eq!(nom_de_la_fin(&t), None);
        let cas = [
            (true, 3, TRIOMPHE),
            (true, 2, VICTOIRE_AMERE),
            (false, 2, DEFAITE_HONORABLE),
            (false, 1, CHUTE),
        ];
        for (reussie, reussies, nom) in cas {
            t.reussies = reussies;
            t.fin = Some(Fin {
                finale_reussie: reussie,
                jour: 9,
                mort: None,
                nom: None,
            });
            assert_eq!(nom_de_la_fin(&t), Some(nom), "{reussie} {reussies}");
        }
        t.fin = Some(Fin {
            finale_reussie: false,
            jour: 9,
            mort: Some(true),
            nom: Some(MORT.into()),
        });
        assert_eq!(nom_de_la_fin(&t), Some(MORT));
        let mut contrat = avec_trame(NomDeType::Contrat, false);
        assert!(est_la_finale(&contrat) && role_de_l_acte(&contrat) == ROLES_DES_ACTES[2]);
        contrat.fin = Some(Fin {
            finale_reussie: true,
            jour: 2,
            mort: None,
            nom: None,
        });
        assert_eq!(nom_de_la_fin(&contrat), Some(REUSSI));
    }

    #[test]
    fn la_menace_de_la_finale_et_la_suite() {
        let mut t = avec_trame(NomDeType::Standard, false);
        assert_eq!(menace_finale(&t, false), ("moyenne", 55));
        assert_eq!(menace_finale(&t, true), ("faible", 40));
        t.cran = VETERAN.into();
        assert_eq!(menace_finale(&t, false), ("élite", 80));
        assert_eq!(
            (cran_suivant(DEBUTANT), cran_suivant(VETERAN)),
            (Some(AGUERRI), Some(VETERAN))
        );
        assert!(!suite_decidee(&t) && !arretee(Some(&t)) && !arretee(None));
        t.apres = Some(ARRET.into());
        assert!(suite_decidee(&t) && arretee(Some(&t)));
        assert_eq!(consigne_de_cicatrice(DETTE), None);
        assert!(
            consigne_de_cicatrice(CONTACT_PERDU)
                .unwrap()
                .contains("noter_pnj")
        );
    }
}
