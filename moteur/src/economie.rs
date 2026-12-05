//! L'économie (REGLES.md 13) : l'argent, les paliers de prix, le prix de chaque objet, le niveau de vie.
//!
//! Le code tient tous les comptes. Un prix n'est jamais écrit à la main dans un univers : il est calculé à partir de
//! ce que l'objet est (ses dégâts, sa protection, son gabarit, sa gamme), puis arrondi au palier le plus proche. La
//! bibliothèque peut imposer un prix ou une disponibilité pour une exception (`bibliotheque\prix.json`).
//!
//! L'argent, le niveau de vie, l'échéance et les dettes vivent dans la fiche (`Personnage::argent`, `dettes`…),
//! sous la forme JSON de la 0.3 : une dette est un objet `{"creancier", "echeance", "reste", "manquees"}`.
//!
//! Le module `univers` n'est pas encore porté : ce qui a un prix dans un univers (armes, armures, implants,
//! véhicules, monnaie, noms d'origine) arrive par le trait [`Assortiment`], que l'univers implémentera.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use indexmap::IndexMap;
use serde::Deserialize;
use serde_json::Value;

use crate::equipement::{Arme, Armure, Modification, PUISSANCE, Qualite};
use crate::implants::{ESTHETIQUE, Implant, MEDICAL};
use crate::personnage::{Dict, Personnage};
use crate::ressources;
use crate::vehicules::Vehicule;

// --- Les paliers (13.1) ---------------------------------------------------------------------------------

/// 10, 20, 50, 100… jusqu'à 50 millions.
pub const PALIERS: [i64; 21] = [
    10, 20, 50, 100, 200, 500, 1_000, 2_000, 5_000, 10_000, 20_000, 50_000, 100_000, 200_000, 500_000,
    1_000_000, 2_000_000, 5_000_000, 10_000_000, 20_000_000, 50_000_000,
];

/// Le palier le plus proche d'une valeur (en proportion : 300 est plus près de 200 que de 500).
pub fn palier(valeur: f64) -> i64 {
    let cible = valeur.max(1.0).ln();
    let mut meilleur = PALIERS[0];
    let mut ecart = f64::INFINITY;
    for p in PALIERS {
        // le premier des plus proches, comme min() en Python
        let e = ((p as f64).ln() - cible).abs();
        if e < ecart {
            ecart = e;
            meilleur = p;
        }
    }
    meilleur
}

/// Le prix, quelques paliers plus haut (`crans` > 0) ou plus bas. Jamais sous le premier palier.
pub fn decaler(prix: i64, crans: i32) -> i64 {
    let rang = PALIERS
        .iter()
        .position(|p| *p == palier(prix as f64))
        .unwrap_or(0) as i64;
    let rang = (rang + i64::from(crans)).clamp(0, PALIERS.len() as i64 - 1);
    PALIERS[rang as usize]
}

// --- Le prix d'un objet (13.3) ---------------------------------------------------------------------------

pub const COURANT: &str = "courant";
pub const RESTREINT: &str = "restreint";
pub const MILITAIRE: &str = "militaire";
pub const DISPONIBILITES: [&str; 3] = [COURANT, RESTREINT, MILITAIRE];

/// Une grenade fumigène, une impulsion IEM.
const SANS_DEGATS: f64 = 300.0;
/// Les gammes d'implants et leur prix.
pub const GAMMES: [(&str, i64); 3] = [("standard", 2_000), ("avancée", 10_000), ("militaire", 50_000)];
/// L'esthétique et le médical.
pub const SANS_GAMME: i64 = 500;
/// Un objet de marque : un palier au-dessus, modification d'usine comprise.
pub const MARQUE: i32 = 1;
const CATEGORIES_MILITAIRES: [&str; 3] = ["armes lourdes", "explosifs", "drones"];
const CATEGORIES_RESTREINTES: [&str; 3] = ["grenades", "fusils de précision", "armes intelligentes"];

fn prix_des_degats(degats: Option<&str>) -> f64 {
    match degats.unwrap_or("") {
        "1d4" => 250.0,
        "1d6" => 400.0,
        "1d8" => 600.0,
        "1d10" => 800.0,
        "1d12" => 1000.0,
        "2d6" => 1200.0,
        "2d6+1" => 1400.0,
        "2d6+2" => 1500.0,
        "3d6" => 2500.0,
        "4d6" => 5000.0,
        _ => SANS_DEGATS,
    }
}

fn facteur_de_categorie(categorie: &str) -> f64 {
    match categorie {
        "armes de mêlée" => 0.25,
        "armes de lancer" => 0.1,
        "armes de trait" => 0.5,
        "armes de poing" | "fusils" => 1.0,
        "fusils de précision" => 2.0,
        "armes intelligentes" => 3.0,
        "armes lourdes" => 4.0,
        "grenades" => 0.1,
        "explosifs" | "drones" => 0.2,
        _ => 1.0,
    }
}

fn facteur_de_propriete(propriete: &str) -> f64 {
    match propriete {
        "silencieuse" => 1.25,
        "perforante" => 1.5,
        "rafale" => 1.25,
        "encombrante" => 0.9,
        "fragile" => 0.75,
        _ => 1.0,
    }
}

fn prix_de_protection(protection: i32) -> f64 {
    match protection {
        1 => 300.0,
        2 => 800.0,
        3 => 2000.0,
        _ => 6000.0,
    }
}

/// Le prix de base d'un gabarit de véhicule (un gabarit inconnu, refusé par l'univers, compte comme moyen).
fn prix_de_gabarit(gabarit: &str) -> f64 {
    match gabarit {
        "léger" => 5_000.0,
        "lourd" => 60_000.0,
        "militaire" => 500_000.0,
        "drone" => 2_000.0,
        _ => 20_000.0,
    }
}

/// Le facteur d'une vitesse (une vitesse inconnue, refusée par l'univers, compte comme moyenne).
fn facteur_de_vitesse(vitesse: &str) -> f64 {
    match vitesse {
        "lente" => 0.7,
        "rapide" => 1.3,
        "très rapide" => 2.0,
        _ => 1.0,
    }
}

/// Le prix d'une gamme d'implant.
pub fn prix_de_gamme(gamme: &str) -> Option<i64> {
    GAMMES.iter().find(|(g, _)| *g == gamme).map(|(_, p)| *p)
}

/// Les paliers que la qualité ajoute ou retire (un objet légendaire, hors échelle, compte comme unique).
fn crans_de_qualite(qualite: Qualite) -> i32 {
    match qualite {
        Qualite::Use => -1,
        Qualite::Origine | Qualite::Personnalise => 0,
        Qualite::Unique | Qualite::Legendaire => 2,
    }
}

/// Les prix et les disponibilités imposés par la bibliothèque, par nom d'objet (`bibliotheque\prix.json`).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Exceptions {
    #[serde(default)]
    pub prix: IndexMap<String, i64>,
    #[serde(default)]
    pub disponibilites: IndexMap<String, String>,
}

/// Les exceptions de la bibliothèque, lues une fois (vides si le fichier est illisible).
pub fn exceptions() -> &'static Exceptions {
    static EXCEPTIONS: OnceLock<Exceptions> = OnceLock::new();
    EXCEPTIONS.get_or_init(|| ressources::lire_bibliotheque("prix.json").unwrap_or_default())
}

/// `bibliotheque\prix.json` : des objets qui existent, des prix qui sont des paliers.
pub fn verifier_exceptions(noms_connus: &BTreeSet<String>) -> Vec<String> {
    verifier_exceptions_de(exceptions(), noms_connus)
}

/// Les mêmes vérifications, sur des exceptions données.
pub fn verifier_exceptions_de(exceptions: &Exceptions, noms_connus: &BTreeSet<String>) -> Vec<String> {
    let mut erreurs: Vec<String> = exceptions
        .prix
        .keys()
        .chain(exceptions.disponibilites.keys())
        .filter(|nom| !noms_connus.contains(*nom))
        .map(|nom| format!("prix.json : « {nom} » n'existe pas dans la bibliothèque."))
        .collect();
    erreurs.extend(
        exceptions
            .prix
            .iter()
            .filter(|(_, prix)| !PALIERS.contains(prix))
            .map(|(nom, prix)| format!("prix.json : le prix de « {nom} » ({prix}) n'est pas un palier.")),
    );
    erreurs.extend(
        exceptions
            .disponibilites
            .iter()
            .filter(|(_, d)| !DISPONIBILITES.contains(&d.as_str()))
            .map(|(nom, d)| format!("prix.json : disponibilité inconnue pour « {nom} » : « {d} ».")),
    );
    erreurs
}

/// Ce qu'un univers met en vente : son armurerie, ses implants, ses véhicules, sa monnaie, et le nom d'origine des
/// objets que le cadre a renommés. L'univers (pas encore porté) l'implémentera.
pub trait Assortiment {
    /// Le nom de l'univers.
    fn nom(&self) -> &str;
    /// Le nom de l'unité d'argent (« crédits »).
    fn monnaie(&self) -> &str;
    fn armes(&self) -> &[Arme];
    fn armures(&self) -> &[Armure];
    fn implants(&self) -> &[Implant];
    fn vehicules(&self) -> &[Vehicule];
    /// Le nom d'un objet dans la bibliothèque, si le cadre l'a renommé (`univers.origines`).
    fn origine(&self, nom: &str) -> Option<&str>;

    /// L'arme de ce nom.
    fn arme(&self, nom: &str) -> Option<&Arme> {
        self.armes().iter().find(|a| a.nom == nom)
    }

    /// L'armure de ce nom.
    fn armure(&self, nom: &str) -> Option<&Armure> {
        self.armures().iter().find(|a| a.nom == nom)
    }

    /// L'implant de ce nom.
    fn implant(&self, nom: &str) -> Option<&Implant> {
        self.implants().iter().find(|i| i.nom == nom)
    }

    /// Le véhicule de ce nom.
    fn vehicule(&self, nom: &str) -> Option<&Vehicule> {
        self.vehicules().iter().find(|v| v.nom == nom)
    }
}

/// Ce qui a un prix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Marchandise<'a> {
    Arme(&'a Arme),
    Armure(&'a Armure),
    Vehicule(&'a Vehicule),
    Implant(&'a Implant),
    Modification(&'a Modification),
}

impl Marchandise<'_> {
    /// Son nom.
    pub fn nom(&self) -> &str {
        match self {
            Marchandise::Arme(a) => &a.nom,
            Marchandise::Armure(a) => &a.nom,
            Marchandise::Vehicule(v) => &v.nom,
            Marchandise::Implant(i) => &i.nom,
            Marchandise::Modification(m) => &m.nom,
        }
    }

    /// Sa qualité (d'origine pour ce qui n'en a pas).
    pub fn qualite(&self) -> Qualite {
        match self {
            Marchandise::Arme(a) => a.qualite,
            Marchandise::Armure(a) => a.qualite,
            Marchandise::Vehicule(v) => v.qualite,
            Marchandise::Implant(_) | Marchandise::Modification(_) => Qualite::Origine,
        }
    }

    /// Vrai pour un objet de marque.
    pub fn de_marque(&self) -> bool {
        let fabricant = match self {
            Marchandise::Arme(a) => a.fabricant.as_deref(),
            Marchandise::Armure(a) => a.fabricant.as_deref(),
            Marchandise::Vehicule(v) => v.fabricant.as_deref(),
            Marchandise::Implant(_) | Marchandise::Modification(_) => None,
        };
        fabricant.is_some_and(|f| !f.is_empty())
    }

    /// Le prix de chaque modification posée, dans l'ordre.
    fn prix_des_modifications(&self) -> Vec<i64> {
        match self {
            Marchandise::Arme(a) => a.modifications.iter().map(prix_de_la_modification).collect(),
            Marchandise::Armure(a) => a.modifications.iter().map(prix_de_la_modification).collect(),
            Marchandise::Vehicule(v) => v
                .modifications
                .iter()
                .map(|m| prix_modification(&m.effet, m.valeur))
                .collect(),
            Marchandise::Implant(_) | Marchandise::Modification(_) => Vec::new(),
        }
    }
}

/// De 200 à 2 000 selon l'effet d'une modification (d'arme, d'armure ou de véhicule).
pub fn prix_modification(effet: &str, valeur: i32) -> i64 {
    let valeur = valeur.abs();
    if effet == PUISSANCE {
        return if valeur <= 1 { 500 } else { 2000 };
    }
    if valeur >= 10 {
        1000
    } else if valeur >= 5 {
        500
    } else {
        200
    }
}

fn prix_de_la_modification(m: &Modification) -> i64 {
    prix_modification(&m.effet, m.valeur)
}

/// Le prix de l'objet d'origine, sans marque ni modification, avant l'arrondi. Une arme montée que l'univers ne
/// connaît pas (refusée par sa vérification) ne compte pas.
fn base(objet: Marchandise, univers: Option<&dyn Assortiment>) -> f64 {
    match objet {
        Marchandise::Arme(a) => {
            let mut total = prix_des_degats(a.degats.as_deref()) * facteur_de_categorie(&a.categorie);
            for p in &a.proprietes {
                total *= facteur_de_propriete(p.valeur());
            }
            total
        }
        Marchandise::Armure(a) => {
            let malus: i32 = a.malus.values().sum();
            prix_de_protection(a.protection) * (1.0 + f64::from(malus) / 100.0)
        }
        Marchandise::Vehicule(v) => {
            let mut total = prix_de_gabarit(&v.gabarit)
                * facteur_de_vitesse(&v.vitesse)
                * (1.0 + f64::from(v.blindage) / 10.0);
            if let Some(u) = univers {
                let armes: i64 = v
                    .armes_montees
                    .iter()
                    .filter_map(|montee| montee.get("arme").and_then(Value::as_str))
                    .filter(|nom| !nom.is_empty())
                    .filter_map(|nom| u.arme(nom))
                    .map(|arme| prix(Marchandise::Arme(arme), Some(u)))
                    .sum();
                total += armes as f64;
            }
            total
        }
        Marchandise::Implant(i) => {
            if i.effet == ESTHETIQUE || i.effet == MEDICAL {
                SANS_GAMME as f64
            } else {
                // une gamme inconnue (refusée par l'univers) compte comme standard
                i.gamme.as_deref().and_then(prix_de_gamme).unwrap_or(GAMMES[0].1) as f64
            }
        }
        Marchandise::Modification(m) => prix_de_la_modification(m) as f64,
    }
}

/// Le nom de l'objet dans la bibliothèque (le cadre a pu le renommer).
fn origine<'a>(nom: &'a str, univers: Option<&'a dyn Assortiment>) -> &'a str {
    univers.and_then(|u| u.origine(nom)).unwrap_or(nom)
}

/// Le prix d'un objet : toujours un palier. `univers` sert à retrouver son nom dans la bibliothèque (pour un prix
/// imposé) et les armes montées d'un véhicule.
pub fn prix(objet: Marchandise, univers: Option<&dyn Assortiment>) -> i64 {
    let impose = exceptions().prix.get(origine(objet.nom(), univers)).copied();
    let resultat = impose.unwrap_or_else(|| palier(base(objet, univers)));
    let marque = objet.de_marque();
    let crans = crans_de_qualite(objet.qualite()) + if marque && impose.is_none() { MARQUE } else { 0 };
    let mut resultat = decaler(resultat, crans);
    // Les modifications posées s'ajoutent, sauf celle d'usine d'un objet de marque (comprise dans son palier)
    let posees: Vec<i64> = objet
        .prix_des_modifications()
        .into_iter()
        .skip(usize::from(marque))
        .collect();
    if !posees.is_empty() {
        resultat = palier((resultat + posees.iter().sum::<i64>()) as f64);
    }
    resultat
}

/// Courant (en boutique), restreint (par un contact) ou militaire (jamais en vente).
pub fn disponibilite(objet: Marchandise, univers: Option<&dyn Assortiment>) -> &'static str {
    if let Some(imposee) = exceptions().disponibilites.get(origine(objet.nom(), univers))
        && !imposee.is_empty()
    {
        return imposee;
    }
    if matches!(objet.qualite(), Qualite::Unique | Qualite::Legendaire) {
        return MILITAIRE; // un objet unique ne se trouve jamais en boutique
    }
    match objet {
        Marchandise::Arme(a) => {
            let a_la = |p: &str| a.proprietes.iter().any(|x| x.valeur() == p);
            if CATEGORIES_MILITAIRES.contains(&a.categorie.as_str()) || a.montee {
                MILITAIRE
            } else if CATEGORIES_RESTREINTES.contains(&a.categorie.as_str())
                || a_la("rafale")
                || (a_la("silencieuse") && a.categorie == "armes de poing")
            {
                RESTREINT
            } else {
                COURANT
            }
        }
        Marchandise::Armure(a) => {
            if a.protection >= 3 {
                RESTREINT
            } else {
                COURANT
            }
        }
        Marchandise::Vehicule(v) => {
            if v.gabarit == "militaire" || !v.armes_montees.is_empty() {
                MILITAIRE
            } else {
                COURANT
            }
        }
        Marchandise::Implant(i) => {
            if i.effet == ESTHETIQUE || i.effet == MEDICAL {
                return COURANT;
            }
            match i.gamme.as_deref() {
                Some("avancée") => RESTREINT,
                Some("militaire") => MILITAIRE,
                _ => COURANT,
            }
        }
        Marchandise::Modification(_) => COURANT,
    }
}

/// Une ligne du catalogue : famille, nom, prix, disponibilité.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LigneDeCatalogue {
    pub famille: &'static str,
    pub nom: String,
    pub prix: i64,
    pub disponibilite: &'static str,
}

/// Tout ce qui a un prix dans l'univers, famille par famille, du moins cher au plus cher.
pub fn catalogue(univers: &dyn Assortiment) -> Vec<LigneDeCatalogue> {
    let familles: [(&'static str, Vec<Marchandise>); 4] = [
        ("Armes", univers.armes().iter().map(Marchandise::Arme).collect()),
        (
            "Armures",
            univers.armures().iter().map(Marchandise::Armure).collect(),
        ),
        (
            "Implants",
            univers.implants().iter().map(Marchandise::Implant).collect(),
        ),
        (
            "Véhicules",
            univers.vehicules().iter().map(Marchandise::Vehicule).collect(),
        ),
    ];
    let mut lignes = Vec::new();
    for (famille, objets) in familles {
        let mut siennes: Vec<LigneDeCatalogue> = objets
            .into_iter()
            .map(|o| LigneDeCatalogue {
                famille,
                nom: o.nom().to_string(),
                prix: prix(o, Some(univers)),
                disponibilite: disponibilite(o, Some(univers)),
            })
            .collect();
        siennes.sort_by(|a, b| (a.prix, &a.nom).cmp(&(b.prix, &b.nom)));
        lignes.extend(siennes);
    }
    lignes
}

// --- Le niveau de vie (13.2) -----------------------------------------------------------------------------

/// Le niveau de vie choisi.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NiveauDeVie {
    ALaRue,
    Modeste,
    Confortable,
}

impl NiveauDeVie {
    pub const TOUS: [NiveauDeVie; 3] = [
        NiveauDeVie::ALaRue,
        NiveauDeVie::Modeste,
        NiveauDeVie::Confortable,
    ];

    /// Le nom du niveau, tel qu'il s'écrit dans la fiche.
    pub fn valeur(self) -> &'static str {
        match self {
            NiveauDeVie::ALaRue => "à la rue",
            NiveauDeVie::Modeste => "modeste",
            NiveauDeVie::Confortable => "confortable",
        }
    }

    /// Le niveau d'après son nom.
    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUS.into_iter().find(|n| n.valeur() == valeur)
    }

    /// Ce que coûte une semaine à ce niveau.
    pub fn cout(self) -> i64 {
        match self {
            NiveauDeVie::ALaRue => 0,
            NiveauDeVie::Modeste => 350,
            NiveauDeVie::Confortable => 1000,
        }
    }
}

/// Jours de jeu entre deux échéances.
pub const SEMAINE: i64 = 7;
pub const BONUS_THERAPIE_CONFORTABLE: i32 = 10;
/// Par semaine, pour un lien à charge (13.7).
pub const COUT_DU_LIEN: i64 = 200;

/// Le niveau de vie écrit sur la fiche (modeste s'il est illisible, comme la valeur par défaut de la fiche).
fn niveau_choisi(perso: &Personnage) -> NiveauDeVie {
    NiveauDeVie::depuis_valeur(&perso.niveau_de_vie).unwrap_or(NiveauDeVie::Modeste)
}

/// Le niveau de vie que le personnage vit vraiment : à la rue tant que sa semaine n'est pas payée.
pub fn niveau_effectif(perso: &Personnage) -> NiveauDeVie {
    if perso.semaine_payee {
        niveau_choisi(perso)
    } else {
        NiveauDeVie::ALaRue
    }
}

/// Vrai s'il vit à la rue.
pub fn a_la_rue(perso: &Personnage) -> bool {
    niveau_effectif(perso) == NiveauDeVie::ALaRue
}

/// Le nouveau tarif vaut à l'échéance suivante ; descendre « à la rue » est immédiat.
pub fn changer_niveau_de_vie(perso: &mut Personnage, niveau: NiveauDeVie) {
    perso.niveau_de_vie = niveau.valeur().to_string();
    if niveau == NiveauDeVie::ALaRue {
        perso.semaine_payee = true; // rien à payer : il vit ce qu'il a choisi
    }
}

/// Ce qu'une échéance hebdomadaire a changé, pour que le MJ le raconte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Echeance {
    pub jour: i64,
    pub niveau: String,
    pub cout: i64,
    pub payee: bool,
    pub argent: i64,
    /// (créancier, somme, reste dû).
    pub dettes_payees: Vec<(String, i64, i64)>,
    /// (créancier, somme, échéances manquées).
    pub dettes_manquees: Vec<(String, i64, i64)>,
    /// `None` : pas de lien à charge ; sinon, sa semaine a-t-elle été payée.
    pub lien: Option<bool>,
}

/// Un nombre lu dans un objet JSON de la fiche (0 s'il manque).
pub(crate) fn nombre(d: &Dict, cle: &str) -> i64 {
    d.get(cle).and_then(Value::as_i64).unwrap_or(0)
}

/// Un texte lu dans un objet JSON de la fiche (vide s'il manque).
pub(crate) fn texte(d: &Dict, cle: &str) -> String {
    match d.get(cle) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(autre) => autre.to_string(),
    }
}

/// Ce que coûte sa semaine. Logé par son clan (REGLES.md 14.6), le niveau modeste ne coûte rien, et un niveau
/// au-dessus ne coûte que la différence.
pub fn cout_de_la_semaine(perso: &Personnage, loge: bool) -> i64 {
    let cout = niveau_choisi(perso).cout();
    if loge {
        0.max(cout - NiveauDeVie::Modeste.cout())
    } else {
        cout
    }
}

/// Paie une semaine du niveau de vie choisi, si l'argent suffit.
pub fn payer_la_semaine(perso: &mut Personnage, loge: bool) -> bool {
    let cout = cout_de_la_semaine(perso, loge);
    perso.semaine_payee = perso.argent >= cout;
    if perso.semaine_payee {
        perso.argent -= cout;
    }
    perso.semaine_payee
}

/// Débite chaque échéance arrivée (une tous les 7 jours). Sans l'argent, le personnage tombe à la rue jusqu'à ce
/// qu'une semaine soit de nouveau payée. `loge` : son clan le loge sans payer.
pub fn passer_les_echeances(perso: &mut Personnage, jour: i64, loge: bool) -> Vec<Echeance> {
    let mut passees = Vec::new();
    while jour >= perso.echeance {
        // Dans l'ordre : les dettes passent avant tout, puis le lien à charge, puis le loyer
        let mut payees = Vec::new();
        let mut manquees = Vec::new();
        let mut eteintes = Vec::new();
        for (i, dette) in perso.dettes.iter_mut().enumerate() {
            let somme = nombre(dette, "echeance").min(nombre(dette, "reste"));
            let creancier = texte(dette, "creancier");
            if perso.argent >= somme {
                perso.argent -= somme;
                let reste = nombre(dette, "reste") - somme;
                dette.insert("reste".to_string(), Value::from(reste));
                payees.push((creancier, somme, reste));
                if reste <= 0 {
                    eteintes.push(i);
                }
            } else {
                let fois = nombre(dette, "manquees") + 1;
                dette.insert("manquees".to_string(), Value::from(fois));
                manquees.push((creancier, somme, fois));
            }
        }
        for i in eteintes.into_iter().rev() {
            perso.dettes.remove(i);
        }
        let mut lien = None;
        if perso.lien_a_charge {
            let payee = perso.argent >= COUT_DU_LIEN;
            perso.charge_payee = payee;
            if payee {
                perso.argent -= COUT_DU_LIEN;
            }
            lien = Some(payee);
        }
        let cout = cout_de_la_semaine(perso, loge);
        let payee = payer_la_semaine(perso, loge);
        passees.push(Echeance {
            jour: perso.echeance,
            niveau: perso.niveau_de_vie.clone(),
            cout,
            payee,
            argent: perso.argent,
            dettes_payees: payees,
            dettes_manquees: manquees,
            lien,
        });
        perso.echeance += SEMAINE;
    }
    passees
}

// --- Le rang de revenu d'un métier (13.4) ----------------------------------------------------------------

/// Le rang de revenu d'un métier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rang {
    pub nom: &'static str,
    pub argent_de_depart: i64,
    pub niveau_de_vie: NiveauDeVie,
    /// D'une semaine de travail réussie.
    pub revenu: i64,
}

pub const RANGS: [Rang; 3] = [
    Rang {
        nom: "précaire",
        argent_de_depart: 500,
        niveau_de_vie: NiveauDeVie::Modeste,
        revenu: 350,
    },
    Rang {
        nom: "établi",
        argent_de_depart: 2000,
        niveau_de_vie: NiveauDeVie::Modeste,
        revenu: 700,
    },
    Rang {
        nom: "aisé",
        argent_de_depart: 5000,
        niveau_de_vie: NiveauDeVie::Confortable,
        revenu: 2000,
    },
];
pub const RANG_PAR_DEFAUT: &str = "établi";

/// Le rang de ce nom, ou le rang par défaut (établi) s'il est inconnu.
pub fn rang(nom: &str) -> &'static Rang {
    RANGS
        .iter()
        .find(|r| r.nom == nom)
        .or_else(|| RANGS.iter().find(|r| r.nom == RANG_PAR_DEFAUT))
        .unwrap_or(&RANGS[1])
}

/// L'argent et le niveau de vie de départ ; la première semaine est payée (première échéance au jour 8).
/// `paliers` : un personnage aguerri ou vétéran part avec un ou deux paliers d'argent en plus.
pub fn installer(perso: &mut Personnage, rang_du_metier: &str, paliers: i32) {
    let fiche = rang(rang_du_metier);
    perso.argent = decaler(fiche.argent_de_depart, paliers);
    perso.niveau_de_vie = fiche.niveau_de_vie.valeur().to_string();
    perso.semaine_payee = true;
    perso.echeance = 1 + SEMAINE;
}

/// « 2 000 crédits ».
pub fn montant(somme: i64, monnaie: &str) -> String {
    let chiffres = somme.unsigned_abs().to_string();
    let mut groupes = Vec::new();
    let mut fin = chiffres.len();
    while fin > 3 {
        groupes.push(&chiffres[fin - 3..fin]);
        fin -= 3;
    }
    groupes.push(&chiffres[..fin]);
    groupes.reverse();
    let signe = if somme < 0 { "-" } else { "" };
    let suite = if monnaie.is_empty() {
        String::new()
    } else {
        format!(" {monnaie}")
    };
    format!("{signe}{}{suite}", groupes.join(" "))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::OnceLock;

    use indexmap::IndexMap;
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::inventaire::Armurerie;
    use crate::personnage::Caracteristique;
    use crate::vehicules::vehicule_depuis_json;

    /// L'univers cyberpunk étalon, tel que `charger_univers(CYBERPUNK)` le lit (ce qui a un prix, seulement).
    pub(crate) struct UniversDeTest {
        pub nom: String,
        pub monnaie: String,
        pub armes: Vec<Arme>,
        pub armures: Vec<Armure>,
        pub implants: Vec<Implant>,
        pub vehicules: Vec<Vehicule>,
        pub origines: IndexMap<String, String>,
    }

    impl Assortiment for UniversDeTest {
        fn nom(&self) -> &str {
            &self.nom
        }
        fn monnaie(&self) -> &str {
            &self.monnaie
        }
        fn armes(&self) -> &[Arme] {
            &self.armes
        }
        fn armures(&self) -> &[Armure] {
            &self.armures
        }
        fn implants(&self) -> &[Implant] {
            &self.implants
        }
        fn vehicules(&self) -> &[Vehicule] {
            &self.vehicules
        }
        fn origine(&self, nom: &str) -> Option<&str> {
            self.origines.get(nom).map(String::as_str)
        }
    }

    impl Armurerie for UniversDeTest {
        fn arme(&self, nom: &str) -> Option<&Arme> {
            Assortiment::arme(self, nom)
        }
    }

    fn lire_univers() -> UniversDeTest {
        let u: Value = ressources::lire_univers("cyberpunk.json").unwrap();
        let liste = |v: &Value| v.as_array().cloned().unwrap_or_default();
        UniversDeTest {
            nom: u["nom"].as_str().unwrap().to_string(),
            monnaie: u["monnaie"].as_str().unwrap().to_string(),
            armes: liste(&u["armes"])
                .iter()
                .map(|a| Arme::depuis_json(a).unwrap())
                .collect(),
            armures: liste(&u["armures"])
                .iter()
                .map(|a| Armure::depuis_json(a).unwrap())
                .collect(),
            implants: liste(&u["implants"]["implants"])
                .iter()
                .map(|i| Implant::depuis_json(i).unwrap())
                .collect(),
            vehicules: liste(&u["vehicules"])
                .iter()
                .map(|v| vehicule_depuis_json(v, None).unwrap())
                .collect(),
            origines: IndexMap::new(),
        }
    }

    /// L'univers cyberpunk étalon, lu une fois.
    pub(crate) fn cyberpunk() -> &'static UniversDeTest {
        static UNIVERS: OnceLock<UniversDeTest> = OnceLock::new();
        UNIVERS.get_or_init(lire_univers)
    }

    /// Yuki, dans le métier voulu, avec l'argent et le niveau de vie de son rang (comme la création du jeu).
    pub(crate) fn personnage(parcours: &str, rang_du_metier: &str) -> Personnage {
        let caracs = Caracteristique::TOUTES.into_iter().map(|c| (c, 50)).collect();
        let mut p = Personnage::nouveau("Yuki", parcours, caracs, IndexMap::new(), "m", "l", "d");
        installer(&mut p, rang_du_metier, 0);
        p
    }

    /// L'empreinte SHA-256 (en hexadécimal) d'un relevé : de quoi comparer un long relevé du moteur Python.
    pub(crate) fn empreinte(texte: &str) -> String {
        Sha256::digest(texte.as_bytes())
            .iter()
            .map(|o| format!("{o:02x}"))
            .collect()
    }

    fn arme(nom: &str) -> &'static Arme {
        Assortiment::arme(cyberpunk(), nom).unwrap()
    }

    fn u() -> Option<&'static dyn Assortiment> {
        Some(cyberpunk())
    }

    // --- Les paliers --------------------------------------------------------------------------------------

    #[test]
    fn les_paliers() {
        assert_eq!(
            PALIERS[..10],
            [10, 20, 50, 100, 200, 500, 1000, 2000, 5000, 10000]
        );
        assert_eq!(
            (palier(1.0), palier(400.0), palier(300.0), palier(1900.0)),
            (10, 500, 200, 2000)
        );
        assert!(PALIERS.iter().all(|p| palier(*p as f64) == *p));
        assert_eq!(
            (decaler(1000, -2), decaler(1000, 1), decaler(10, -3)),
            (200, 2000, 10)
        );
    }

    // --- Les prix et la disponibilité ---------------------------------------------------------------------

    #[test]
    fn tout_objet_a_un_prix_qui_est_un_palier() {
        let u = cyberpunk();
        let lignes = catalogue(u);
        assert_eq!(
            lignes.len(),
            u.armes.len() + u.armures.len() + u.implants.len() + u.vehicules.len()
        );
        assert!(
            lignes
                .iter()
                .all(|l| PALIERS.contains(&l.prix) && DISPONIBILITES.contains(&l.disponibilite))
        );
    }

    /// Relevé avec le moteur Python de la 0.3 : l'empreinte des lignes « famille|nom|prix|disponibilité » de
    /// `economie.catalogue(charger_univers(CYBERPUNK))`, jointes par des retours à la ligne (157 objets).
    const CATALOGUE_DE_LA_0_3: &str = "92899a7ca831a9ffff45aff1d97ed940dd0cd4bc4b174d15de5bac38396ba522";

    #[test]
    fn le_catalogue_est_celui_de_la_0_3() {
        let lignes: Vec<String> = catalogue(cyberpunk())
            .iter()
            .map(|l| format!("{}|{}|{}|{}", l.famille, l.nom, l.prix, l.disponibilite))
            .collect();
        assert_eq!(lignes.len(), 157);
        assert_eq!(lignes[0], "Armes|Couteaux de lancer|20|courant");
        assert_eq!(empreinte(&lignes.join("\n")), CATALOGUE_DE_LA_0_3);
    }

    #[test]
    fn le_prix_des_armes() {
        for (nom, attendu, dispo) in [
            ("Couteau", 50, COURANT),
            ("Katana", 200, COURANT),
            ("Pistolet léger", 500, COURANT),
            ("Pistolet silencieux", 500, RESTREINT),
            ("Pistolet lourd", 1000, COURANT),
            ("Fusil d'assaut", 2000, RESTREINT),
            ("Fusil de précision", 5000, RESTREINT),
            ("Grenade à fragmentation", 200, RESTREINT),
            ("Lance-roquettes", 20000, MILITAIRE),
            ("Fusil à rail", 5000, RESTREINT), // prix et disponibilité imposés par la bibliothèque
        ] {
            let a = Marchandise::Arme(arme(nom));
            assert_eq!((prix(a, u()), disponibilite(a, u())), (attendu, dispo), "{nom}");
        }
    }

    #[test]
    fn le_prix_du_reste() {
        let u = cyberpunk();
        let armure = |nom: &str| Marchandise::Armure(u.armure(nom).unwrap());
        let implant = |nom: &str| Marchandise::Implant(u.implant(nom).unwrap());
        let vehicule = |nom: &str| Marchandise::Vehicule(u.vehicule(nom).unwrap());
        assert_eq!(prix(armure("Veste renforcée"), None), 200);
        assert_eq!(disponibilite(armure("Veste renforcée"), None), COURANT);
        assert_eq!(prix(armure("Gilet balistique"), None), 2000);
        assert_eq!(disponibilite(armure("Gilet balistique"), None), RESTREINT);
        assert_eq!(prix(implant("Neuroport"), None), 2000);
        assert_eq!(disponibilite(implant("Neuroport"), None), COURANT);
        assert_eq!(prix(implant("Sandevistan"), None), 50000);
        assert_eq!(disponibilite(implant("Sandevistan"), None), MILITAIRE);
        assert_eq!(prix(vehicule("Citadine"), Some(u)), 20000);
        assert_eq!(prix(vehicule("Voiture de sport"), Some(u)), 100000);
        assert_eq!(prix(vehicule("Moto sportive"), Some(u)), 10000);
        // ses armes montées comptent, et le rendent introuvable en boutique
        let av = vehicule("AV de corpo");
        assert!(prix(av, Some(u)) >= 200000);
        assert_eq!(disponibilite(av, Some(u)), MILITAIRE);
    }

    #[test]
    fn la_qualite_et_la_marque_se_comptent_en_paliers() {
        let lourd = arme("Pistolet lourd");
        let avec = |qualite| Arme {
            qualite,
            ..lourd.clone()
        };
        assert_eq!(prix(Marchandise::Arme(&avec(Qualite::Use)), None), 500); // un palier en dessous
        assert_eq!(prix(Marchandise::Arme(&avec(Qualite::Unique)), None), 5000); // deux au-dessus
        assert_eq!(
            disponibilite(Marchandise::Arme(&avec(Qualite::Unique)), None),
            MILITAIRE
        );
        // de marque, et une modification posée en plus de celle d'usine
        let arasaka = arme("Pistolet lourd Arasaka");
        assert!(arasaka.fabricant.is_some());
        assert!(prix(Marchandise::Arme(arasaka), u()) > prix(Marchandise::Arme(lourd), u()));
    }

    #[test]
    fn un_objet_renomme_par_le_cadre_garde_son_prix_impose() {
        let rail = Arme {
            nom: "Lance-éclair".to_string(),
            ..arme("Fusil à rail").clone()
        };
        let monde = UniversDeTest {
            origines: [("Lance-éclair".to_string(), "Fusil à rail".to_string())]
                .into_iter()
                .collect(),
            ..lire_univers()
        };
        let avec: Option<&dyn Assortiment> = Some(&monde);
        let r = Marchandise::Arme(&rail);
        assert_eq!((prix(r, avec), disponibilite(r, avec)), (5000, RESTREINT));
        // sans son origine, le calcul seul
        assert_eq!((prix(r, None), disponibilite(r, None)), (2000, COURANT));
    }

    #[test]
    fn les_exceptions_de_la_bibliotheque_sont_verifiees() {
        let noms = |fichier: &str, cle: Option<&str>| -> Vec<String> {
            let v: Value = ressources::lire_bibliotheque(fichier).unwrap();
            let liste = cle.map_or(&v, |c| &v[c]);
            liste
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e["nom"].as_str().unwrap().to_string())
                .collect()
        };
        let connus: BTreeSet<String> = [
            noms("armes.json", None),
            noms("armures.json", None),
            noms("implants.json", Some("implants")),
            noms("vehicules.json", None),
        ]
        .concat()
        .into_iter()
        .collect();
        assert_eq!(verifier_exceptions(&connus), Vec::<String>::new());
        let fausses: Exceptions = serde_json::from_value(json!({
            "prix": {"Sabre laser": 300, "Katana": 250}, "disponibilites": {"Couteau": "interdit"}
        }))
        .unwrap();
        let connus: BTreeSet<String> = ["Katana".to_string(), "Couteau".to_string()].into();
        let erreurs = verifier_exceptions_de(&fausses, &connus);
        assert_eq!(erreurs.len(), 4);
        assert!(
            erreurs
                .iter()
                .any(|e| e.contains("Sabre laser") && e.contains("n'existe pas"))
        );
        assert!(erreurs.iter().any(|e| e.contains("250") && e.contains("palier")));
        assert!(erreurs.iter().any(|e| e.contains("interdit")));
    }

    // --- L'argent de départ -------------------------------------------------------------------------------

    #[test]
    fn l_argent_de_depart_suit_le_rang_du_metier() {
        // Ganger, Solo et Fixer : précaire, établi et aisé dans l'univers cyberpunk
        for (rang_du_metier, argent, niveau) in [
            ("précaire", 500, "modeste"),
            ("établi", 2000, "modeste"),
            ("aisé", 5000, "confortable"),
        ] {
            let p = personnage("Solo", rang_du_metier);
            assert_eq!(
                (p.argent, p.niveau_de_vie.as_str(), p.semaine_payee, p.echeance),
                (argent, niveau, true, 8)
            );
            // la sauvegarde le garde
            assert_eq!(Personnage::depuis_json(&p.vers_json()).unwrap().argent, argent);
        }
        let mut p = personnage("Solo", "inconnu"); // un rang inconnu : établi
        assert_eq!(p.argent, 2000);
        installer(&mut p, "établi", 2); // un vétéran : deux paliers de plus
        assert_eq!(p.argent, 10000);
    }

    // --- Le niveau de vie ---------------------------------------------------------------------------------

    #[test]
    fn le_cout_de_la_vie_tombe_tous_les_sept_jours() {
        let mut p = personnage("Ganger", "précaire"); // 500, modeste : de quoi payer une semaine, pas deux
        assert!(passer_les_echeances(&mut p, 7, false).is_empty());
        let premiere = passer_les_echeances(&mut p, 8, false);
        assert_eq!(premiere.len(), 1);
        assert!(premiere[0].payee && premiere[0].cout == 350 && p.argent == 150 && p.echeance == 15);
        let deuxieme = passer_les_echeances(&mut p, 15, false);
        assert_eq!(deuxieme.len(), 1);
        assert!(!deuxieme[0].payee && p.argent == 150 && a_la_rue(&p) && p.niveau_de_vie == "modeste");
        p.argent = 1000;
        assert!(payer_la_semaine(&mut p, false) && p.argent == 650 && !a_la_rue(&p));
        // deux échéances d'un coup : la seconde ne passe plus
        let deux = passer_les_echeances(&mut p, 29, false);
        assert_eq!(deux.len(), 2);
        assert!(deux[0].payee && !deux[1].payee && p.argent == 300 && p.echeance == 36);
    }

    #[test]
    fn changer_de_niveau_de_vie() {
        let mut p = personnage("Fixer", "aisé");
        changer_niveau_de_vie(&mut p, NiveauDeVie::Modeste);
        assert_eq!(niveau_effectif(&p), NiveauDeVie::Modeste);
        assert_eq!(passer_les_echeances(&mut p, 8, false)[0].cout, 350);
        changer_niveau_de_vie(&mut p, NiveauDeVie::ALaRue);
        assert!(a_la_rue(&p));
        assert_eq!(passer_les_echeances(&mut p, 15, false)[0].cout, 0);
        assert_eq!(p.argent, 4650);
    }

    #[test]
    fn loge_par_son_clan_il_ne_paie_que_la_difference() {
        let mut p = personnage("Fixer", "aisé");
        assert_eq!(
            (cout_de_la_semaine(&p, false), cout_de_la_semaine(&p, true)),
            (1000, 650)
        );
        changer_niveau_de_vie(&mut p, NiveauDeVie::Modeste);
        assert_eq!(cout_de_la_semaine(&p, true), 0);
    }

    #[test]
    fn les_dettes_passent_avant_le_loyer_puis_s_eteignent() {
        let mut p = personnage("Solo", "établi");
        p.argent = 0;
        let dette = json!({"creancier": "tanaka", "echeance": 200, "reste": 400, "manquees": 0});
        p.dettes.push(dette.as_object().unwrap().clone());
        p.lien_a_charge = true;
        let e = passer_les_echeances(&mut p, 8, false);
        assert_eq!(e[0].dettes_manquees, vec![("tanaka".to_string(), 200, 1)]);
        assert_eq!((e[0].lien, e[0].payee), (Some(false), false));
        assert!(!p.charge_payee);
        assert_eq!(
            serde_json::to_string(&p.dettes).unwrap(),
            r#"[{"creancier":"tanaka","echeance":200,"reste":400,"manquees":1}]"#
        );
        p.argent = 5000;
        let e = passer_les_echeances(&mut p, 22, false);
        assert_eq!(e[0].dettes_payees, vec![("tanaka".to_string(), 200, 200)]);
        assert_eq!(e[1].dettes_payees, vec![("tanaka".to_string(), 200, 0)]);
        assert!(p.dettes.is_empty() && p.charge_payee && e[1].lien == Some(true));
        assert_eq!(p.argent, 5000 - 2 * (200 + 200 + 350));
    }

    #[test]
    fn un_montant_se_lit_par_milliers() {
        assert_eq!(montant(2000, "crédits"), "2 000 crédits");
        assert_eq!(montant(50, ""), "50");
        assert_eq!(montant(1_234_567, "couronnes"), "1 234 567 couronnes");
        assert_eq!(montant(-1500, ""), "-1 500");
        assert_eq!(montant(100, ""), "100");
    }
}
