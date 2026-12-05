//! Le générateur de missions (REGLES.md 14.8) : le code tire l'ossature d'une offre, le MJ l'habille.
//!
//! Une offre : un commanditaire (une faction de la carte), un objectif, un lieu (un quartier), une cible (une
//! faction adverse), un danger qui fixe la récompense, et parfois un retournement, que seul le MJ connaît. Les
//! offres s'ouvrent dans le district où se trouve le joueur, et se renouvellent toutes seules.
//!
//! Les offres vivent dans le monde (`Monde::autres`, clés `offres`, `numero_offre` et `prochaines_offres`), sous la
//! forme JSON de la 0.3 : chaque offre est un objet dont les clés s'écrivent dans l'ordre où le moteur Python les
//! pose.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use serde::Deserialize;
use serde_json::Value;

use crate::des::Des;
use crate::economie::decaler;
use crate::gains;
use crate::lieux;
use crate::monde::{self, Echelle, Monde, MondeImpossible, Reputation, a, choisir, de};
use crate::personnage::{AGUERRI, DEBUTANT, Dict, VETERAN};
use crate::ressources;
use crate::trame;

pub const DEFENDRE: &str = "défendre un lieu";
pub const OBJECTIFS: [&str; 12] = [
    "voler",
    "livrer",
    "protéger",
    "escorter",
    "éliminer",
    "retrouver quelqu'un",
    "extraire quelqu'un",
    "saboter",
    "infiltrer",
    "enquêter",
    "négocier",
    DEFENDRE,
];
/// Réussis, ils coûtent 2 points de contrôle au maître du lieu.
pub const CONTRE_LE_QUARTIER: [&str; 2] = ["éliminer", "saboter"];
pub const POINTS_DE_CONTROLE: i64 = 2;
/// Du service à l'exceptionnelle.
pub const DANGERS: [&str; 6] = [
    gains::RECOMPENSES[0].0,
    gains::RECOMPENSES[1].0,
    gains::RECOMPENSES[2].0,
    gains::RECOMPENSES[3].0,
    gains::RECOMPENSES[4].0,
    gains::RECOMPENSES[5].0,
];
/// Le danger des missions selon l'expérience de départ.
pub const DANGER_DE_DEPART: [(&str, &str); 3] = [
    (DEBUTANT, "simple"),
    (AGUERRI, "risquée"),
    (VETERAN, "dangereuse"),
];
pub const OFFRES_MAX: u32 = 3;
/// 1d5 jours.
pub const RENOUVELLEMENT: u32 = 5;
/// 1 fois sur 3.
pub const CHANCE_RETOURNEMENT: u32 = 3;
/// 1 fois sur 3, l'offre d'une faction amie est sa mission d'entrée.
pub const CHANCE_ENTREE: u32 = 3;
/// 1 fois sur 3, l'offre passe par un PNJ que le joueur connaît.
pub const CHANCE_CONTACT: u32 = 3;
/// 1 mission secondaire sur 4 touche la trame.
pub const CHANCE_TRAME: u32 = 4;
pub const TRAME: &str = "trame";
pub const MELEE: &str = "mêlée";

#[derive(Deserialize)]
struct Bibliotheque {
    retournements: Vec<String>,
}

/// Les retournements de la bibliothèque (`bibliotheque\missions.json`).
pub fn retournements() -> &'static [String] {
    static RETOURNEMENTS: OnceLock<Vec<String>> = OnceLock::new();
    RETOURNEMENTS.get_or_init(|| {
        ressources::lire_bibliotheque::<Bibliotheque>("missions.json")
            .map(|b| b.retournements)
            .unwrap_or_default()
    })
}

/// Le plus souvent le danger de l'expérience de départ ; parfois un cran en dessous (1 à 3 sur 1d10), rarement un
/// cran au-dessus (10).
pub fn danger_tire(des: &mut Des, cran: &str, decalage: i32) -> &'static str {
    let jet = des.lancer(10);
    let depart = DANGER_DE_DEPART
        .iter()
        .find(|(c, _)| *c == cran)
        .map_or("simple", |(_, d)| *d);
    let rang = DANGERS.iter().position(|d| *d == depart).unwrap_or(1) as i32
        + decalage
        + match jet {
            1..=3 => -1,
            10 => 1,
            _ => 0,
        };
    DANGERS[rang.clamp(0, DANGERS.len() as i32 - 1) as usize]
}

fn district_d_ici(etat: &Monde) -> String {
    etat.quartiers
        .get(&etat.ici)
        .map(|q| q.district.clone())
        .unwrap_or_default()
}

fn veut_bien(etat: &Monde, faction: &str) -> bool {
    !matches!(
        monde::reputation(etat, faction),
        Reputation::Hostile | Reputation::Recherche
    )
}

/// Qui peut proposer du travail au joueur ici : les factions du district qui ne lui sont pas hostiles (à défaut,
/// celles de toute la carte). La faction dominante compte double : elle propose le plus.
fn commanditaires(etat: &Monde) -> Vec<String> {
    let district = district_d_ici(etat);
    let acceptent = |noms: BTreeSet<&String>| -> Vec<String> {
        noms.into_iter().filter(|f| veut_bien(etat, f)).cloned().collect()
    };
    let maitres: BTreeSet<&String> = etat
        .districts
        .get(&district)
        .into_iter()
        .flatten()
        .filter_map(|q| etat.quartiers.get(q))
        .map(|q| &q.maitre)
        .collect();
    let mut locales = acceptent(maitres);
    if let Some(dominant) = monde::domine(etat, &district)
        && locales.contains(&dominant)
    {
        locales.push(dominant);
    }
    if locales.is_empty() {
        acceptent(etat.factions.keys().collect())
    } else {
        locales
    }
}

fn numero(etat: &mut Monde) -> String {
    let suivant = etat
        .autres
        .get("numero_offre")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        + 1;
    etat.autres
        .insert("numero_offre".to_string(), Value::from(suivant));
    format!("mission_{suivant}")
}

/// « éliminer » → « Éliminer » (`str.capitalize` de Python).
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

/// Un champ texte d'une offre (vide s'il manque).
fn champ(o: &Dict, cle: &str) -> String {
    match o.get(cle) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(autre) => autre.to_string(),
    }
}

/// La mission en une phrase : ce que le joueur en sait.
fn texte(offre: &Dict) -> String {
    format!(
        "{}, pour {}, {}, contre {}.",
        capitaliser(&champ(offre, "objectif")),
        champ(offre, "commanditaire"),
        a(&champ(offre, "lieu")),
        champ(offre, "cible")
    )
}

/// La vérité d'une valeur JSON en Python.
fn vrai(valeur: Option<&Value>) -> bool {
    crate::commerce::vrai(valeur)
}

/// Les offres ouvertes (aucune si le monde n'en a pas encore).
pub fn offres(etat: &Monde) -> Vec<Dict> {
    etat.autres
        .get("offres")
        .and_then(Value::as_array)
        .map(|liste| liste.iter().filter_map(|o| o.as_object().cloned()).collect())
        .unwrap_or_default()
}

/// Travaille sur la liste des offres, créée vide si le monde n'en a pas (`etat.setdefault("offres", [])`).
fn avec_offres<R>(etat: &mut Monde, travail: impl FnOnce(&mut Vec<Value>) -> R) -> R {
    let liste = etat
        .autres
        .entry("offres")
        .or_insert_with(|| Value::Array(Vec::new()));
    if !liste.is_array() {
        *liste = Value::Array(Vec::new());
    }
    let mut vide = Vec::new();
    travail(liste.as_array_mut().unwrap_or(&mut vide))
}

fn quartiers_tenus(etat: &Monde, faction: &str) -> Vec<String> {
    let mut tenus: Vec<String> = etat
        .quartiers
        .iter()
        .filter(|(_, q)| q.maitre == faction)
        .map(|(n, _)| n.clone())
        .collect();
    tenus.sort();
    if tenus.is_empty() {
        tenus = etat.quartiers.keys().cloned().collect();
        tenus.sort();
    }
    tenus
}

fn retournement(des: &mut Des) -> Value {
    if des.lancer(CHANCE_RETOURNEMENT) == 1 {
        choisir(des, retournements()).map_or(Value::Null, |r| Value::from(r.as_str()))
    } else {
        Value::Null
    }
}

fn mettre(offre: &mut Dict, cle: &str, valeur: impl Into<Value>) {
    offre.insert(cle.to_string(), valeur.into());
}

/// Tire l'ossature d'une mission. `None` si personne, sur la carte, ne veut du joueur.
pub fn tirer_offre(
    etat: &mut Monde,
    des: &mut Des,
    jour: i64,
    cran: &str,
    contacts: &[String],
) -> Option<Dict> {
    let possibles = commanditaires(etat);
    let mut autres: Vec<String> = etat.factions.keys().cloned().collect();
    autres.sort();
    autres.dedup();
    if possibles.is_empty() || autres.len() < 2 {
        return None;
    }
    let commanditaire = choisir(des, &possibles)?.clone();
    let mut ennemies: Vec<String> = autres
        .iter()
        .filter(|f| monde::hostiles(etat, &commanditaire, f))
        .cloned()
        .collect();
    if ennemies.is_empty() {
        ennemies = autres.iter().filter(|f| **f != commanditaire).cloned().collect();
    }
    let cible = choisir(des, &ennemies)?.clone();
    let objectif = *choisir(des, &OBJECTIFS)?;
    let tient = if objectif == DEFENDRE {
        commanditaire.clone()
    } else {
        cible.clone()
    };
    let lieu = choisir(des, &quartiers_tenus(etat, &tient))?.clone();
    let domine = monde::domine(etat, &district_d_ici(etat)).as_deref() == Some(commanditaire.as_str());
    let danger = danger_tire(des, cran, 0);
    let prime = i32::from(domine);
    let mut offre = Dict::new();
    mettre(&mut offre, "id", numero(etat));
    mettre(&mut offre, "commanditaire", commanditaire.as_str());
    mettre(&mut offre, "objectif", objectif);
    mettre(&mut offre, "lieu", lieu.as_str());
    mettre(&mut offre, "cible", cible.as_str());
    mettre(&mut offre, "danger", danger);
    // La faction qui domine le district paie le mieux : un palier au-dessus du barème
    mettre(&mut offre, "prime", prime);
    mettre(
        &mut offre,
        "recompense",
        decaler(gains::recompense(danger).unwrap_or(500), prime),
    );
    mettre(&mut offre, "retournement", retournement(des));
    mettre(&mut offre, "expire", jour);
    mettre(&mut offre, "source", "faction");
    if etat.quartiers.get(&lieu).is_some_and(|q| q.maitre == tient) {
        if objectif == DEFENDRE {
            mettre(&mut offre, "controle", POINTS_DE_CONTROLE);
        } else if CONTRE_LE_QUARTIER.contains(&objectif) {
            mettre(&mut offre, "controle", -POINTS_DE_CONTROLE);
        }
    }
    if monde::reputation(etat, &commanditaire) == Reputation::Ami && des.lancer(CHANCE_ENTREE) == 1 {
        mettre(&mut offre, "entree", true); // la réussir fait du joueur un membre
    }
    if !contacts.is_empty() && des.lancer(CHANCE_CONTACT) == 1 {
        let mut tries = contacts.to_vec();
        tries.sort();
        if let Some(contact) = choisir(des, &tries) {
            mettre(&mut offre, "contact", contact.as_str());
            mettre(&mut offre, "source", "contact");
        }
    }
    if let Some(t) = trame::trame_de(etat)
        && !trame::finie(&t)
        && des.lancer(CHANCE_TRAME) == 1
    {
        mettre(&mut offre, "touche_la_trame", true); // un homme de l'antagoniste s'en mêle, ou un indice traîne
    }
    let occasion = monde::en_cours(etat, None, None)
        .into_iter()
        .find(|e| e.echelle == Echelle::Quartier)
        .map(|e| e.texte.clone());
    if let Some(occasion) = occasion.filter(|o| !o.is_empty())
        && champ(&offre, "source") == "faction"
        && !offres(etat).iter().any(|o| vrai(o.get("occasion")))
    {
        mettre(&mut offre, "occasion", occasion);
        mettre(&mut offre, "source", "événement");
    }
    let mut phrase = texte(&offre);
    mettre(&mut offre, "texte", phrase.as_str());
    if lieux::actifs(Some(etat))
        && let Some(ou) = lieux::endroit(etat, des, &lieu)
    {
        mettre(&mut offre, "endroit", ou.as_str());
        phrase.push_str(&format!(" Sur place : {ou}."));
        mettre(&mut offre, "texte", phrase);
    }
    Some(offre)
}

/// La mission principale suivante (REGLES.md 14.9) : sa cible est l'antagoniste, son danger celui de l'acte, et
/// elle ne disparaît jamais. Le commanditaire est un ennemi de l'antagoniste qui veut bien du joueur ; à défaut,
/// n'importe qui d'autre. `None` sans trame (ou sans autre faction que l'antagoniste).
pub fn tirer_principale(etat: &mut Monde, des: &mut Des) -> Option<Dict> {
    let t = trame::trame_de(etat)?;
    let antagoniste = t.antagoniste.clone();
    let mut autres: Vec<String> = etat
        .factions
        .keys()
        .filter(|f| **f != antagoniste)
        .cloned()
        .collect();
    autres.sort();
    let fiables: Vec<String> = autres.iter().filter(|f| veut_bien(etat, f)).cloned().collect();
    let ennemis: Vec<String> = fiables
        .iter()
        .filter(|f| monde::hostiles(etat, f, &antagoniste))
        .cloned()
        .collect();
    let parmi = if !ennemis.is_empty() {
        ennemis
    } else if !fiables.is_empty() {
        fiables
    } else {
        autres
    };
    let commanditaire = choisir(des, &parmi)?.clone();
    let objectif = *choisir(des, &OBJECTIFS)?;
    let tient = if objectif == DEFENDRE {
        commanditaire.clone()
    } else {
        antagoniste.clone()
    };
    let lieux = quartiers_tenus(etat, &tient);
    let danger = trame::danger_principal(&t);
    let mut offre = Dict::new();
    mettre(&mut offre, "id", numero(etat));
    mettre(&mut offre, "commanditaire", commanditaire.as_str());
    mettre(&mut offre, "objectif", objectif);
    mettre(&mut offre, "lieu", choisir(des, &lieux)?.as_str());
    mettre(&mut offre, "cible", antagoniste.as_str());
    mettre(&mut offre, "danger", danger);
    mettre(&mut offre, "prime", 0);
    mettre(
        &mut offre,
        "recompense",
        gains::recompense(danger).unwrap_or(2000),
    );
    mettre(&mut offre, "retournement", retournement(des));
    mettre(&mut offre, "expire", Value::Null);
    mettre(&mut offre, "source", TRAME);
    mettre(&mut offre, "principale", true);
    mettre(&mut offre, "acte", t.acte);
    if trame::est_la_finale(&t) {
        mettre(&mut offre, "finale", true);
    }
    let phrase = texte(&offre);
    mettre(&mut offre, "texte", phrase);
    Some(offre)
}

/// Ouvre la mission principale quand son heure est venue : une seule à la fois, et jamais avant la date que le
/// code a tirée. Renvoie l'offre ouverte, s'il y en a une.
pub fn tenir_la_trame(etat: &mut Monde, des: &mut Des, jour: i64) -> Option<Dict> {
    let t = trame::trame_de(etat)?;
    if trame::finie(&t) {
        return None;
    }
    avec_offres(etat, |_| ());
    match &t.principale {
        None if jour >= t.prochaine => {
            let offre = tirer_principale(etat, des)?;
            let id = champ(&offre, "id");
            avec_offres(etat, |l| l.push(Value::Object(offre.clone())));
            if let Some(Value::Object(trame)) = etat.autres.get_mut("trame") {
                trame.insert("principale".to_string(), Value::from(id));
            }
            Some(offre)
        }
        None => None,
        Some(id) => offres(etat)
            .into_iter()
            .find(|o| o.get("id").and_then(Value::as_str) == Some(id.as_str())),
    }
}

/// Chaque mêlée annoncée fait recruter les deux camps, s'ils veulent bien du joueur.
fn offres_de_melee(etat: &mut Monde, des: &mut Des, cran: &str) -> Vec<Dict> {
    let mut nouvelles = Vec::new();
    for quartier in monde::melees_annoncees(etat) {
        let deja = offres(etat)
            .iter()
            .any(|o| champ(o, "source") == MELEE && champ(o, "lieu") == quartier);
        if deja {
            continue;
        }
        let Some(q) = etat.quartiers.get(&quartier) else {
            continue;
        };
        let maitre = q.maitre.clone();
        let attaquant = q.attaquant.clone().unwrap_or_default();
        let expire = q.attaque.map_or(Value::Null, |jour| Value::from(jour + 1));
        for (camp, pour, contre) in [
            (monde::DEFENSE, &maitre, &attaquant),
            (monde::ATTAQUE, &attaquant, &maitre),
        ] {
            if !veut_bien(etat, pour) {
                continue;
            }
            let danger = danger_tire(des, cran, 0);
            let objectif = if camp == monde::DEFENSE {
                DEFENDRE
            } else {
                "prendre part à l'attaque"
            };
            let mut offre = Dict::new();
            mettre(&mut offre, "id", numero(etat));
            mettre(&mut offre, "commanditaire", pour.as_str());
            mettre(&mut offre, "cible", contre.as_str());
            mettre(&mut offre, "lieu", quartier.as_str());
            mettre(&mut offre, "objectif", objectif);
            mettre(&mut offre, "danger", danger);
            mettre(&mut offre, "prime", 0);
            mettre(&mut offre, "recompense", gains::recompense(danger).unwrap_or(500));
            mettre(&mut offre, "retournement", Value::Null);
            mettre(&mut offre, "expire", expire.clone());
            mettre(&mut offre, "source", MELEE);
            mettre(&mut offre, "camp", camp);
            mettre(
                &mut offre,
                "texte",
                format!(
                    "Se battre pour {pour} dans la mêlée {}, côté {camp}, contre {contre}.",
                    de(&quartier)
                ),
            );
            nouvelles.push(offre);
        }
    }
    nouvelles
}

/// Tient les offres à jour : celles dont la date est passée disparaissent (quelqu'un d'autre a fait le travail) ;
/// quand vient le renouvellement, 1d3 offres neuves s'ouvrent dans le district, pour 1d5 jours. Une mêlée annoncée
/// ajoute les offres des deux camps. Renvoie les offres ouvertes.
pub fn renouveler(etat: &mut Monde, des: &mut Des, jour: i64, cran: &str, contacts: &[String]) -> Vec<Dict> {
    avec_offres(etat, |_| ());
    let prochaines = etat
        .autres
        .get("prochaines_offres")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if jour >= prochaines {
        // la piste principale ne disparaît jamais
        avec_offres(etat, |l| {
            l.retain(|o| {
                let source = o.get("source").and_then(Value::as_str);
                source == Some(MELEE) || source == Some(TRAME)
            })
        });
        let nombre = des.lancer(OFFRES_MAX);
        let prochain = jour + i64::from(des.lancer(RENOUVELLEMENT));
        for _ in 0..nombre {
            if let Some(offre) = tirer_offre(etat, des, prochain, cran, contacts) {
                avec_offres(etat, |l| l.push(Value::Object(offre)));
            }
        }
        etat.autres
            .insert("prochaines_offres".to_string(), Value::from(prochain));
    }
    avec_offres(etat, |l| {
        l.retain(|o| {
            o.get("source").and_then(Value::as_str) != Some(MELEE)
                || o.get("expire").and_then(Value::as_i64).is_some_and(|e| e > jour)
        })
    });
    let melees = offres_de_melee(etat, des, cran);
    avec_offres(etat, |l| l.extend(melees.into_iter().map(Value::Object)));
    tenir_la_trame(etat, des, jour);
    offres(etat)
}

/// Une représentation de texte comme `repr()` en Python.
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

/// L'offre ouverte de cet identifiant.
pub fn offre(etat: &Monde, identifiant: &str) -> Result<Dict, MondeImpossible> {
    let toutes = offres(etat);
    if let Some(trouvee) = toutes.iter().find(|o| champ(o, "id") == identifiant) {
        return Ok(trouvee.clone());
    }
    let ouvertes: Vec<String> = toutes.iter().map(|o| repr_texte(&champ(o, "id"))).collect();
    let liste = if ouvertes.is_empty() {
        "aucune".to_string()
    } else {
        format!("[{}]", ouvertes.join(", "))
    };
    Err(MondeImpossible(format!(
        "Pas d'offre « {identifiant} ». Offres ouvertes : {liste}."
    )))
}

/// Ce qu'il faut garder d'une offre prise, pour sa conclusion.
pub const GARDE_A_LA_PRISE: [&str; 11] = [
    "commanditaire",
    "cible",
    "lieu",
    "objectif",
    "controle",
    "entree",
    "camp",
    "principale",
    "finale",
    "acte",
    "touche_la_trame",
];

/// Le joueur accepte une offre : elle quitte la liste. Renvoie ce qu'il faut garder pour sa conclusion.
pub fn prendre(etat: &mut Monde, identifiant: &str) -> Result<Dict, MondeImpossible> {
    let prise = offre(etat, identifiant)?;
    avec_offres(etat, |liste| {
        if let Some(i) = liste.iter().position(|o| o.as_object() == Some(&prise)) {
            liste.remove(i);
        }
    });
    Ok(GARDE_A_LA_PRISE
        .iter()
        .filter_map(|cle| prise.get(*cle).map(|v| (cle.to_string(), v.clone())))
        .collect())
}

/// Une valeur comme l'écrit `str()` de Python, pour les nombres et les textes d'une offre.
fn en_texte(valeur: Option<&Value>) -> String {
    match valeur {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => "None".to_string(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        Some(autre) => autre.to_string(),
    }
}

/// Ce que le MJ montre d'une offre : tout, sauf le retournement.
pub fn resume(o: &Dict) -> Dict {
    let mut vue: Dict = ["id", "texte", "danger", "recompense", "contact", "occasion"]
        .iter()
        .filter_map(|cle| o.get(*cle).map(|v| (cle.to_string(), v.clone())))
        .collect();
    if vrai(o.get("entree")) {
        mettre(
            &mut vue,
            "mission_d_entree",
            format!("réussie, elle le fait entrer chez {}", champ(o, "commanditaire")),
        );
    }
    if vrai(o.get("principale")) {
        let principale = if vrai(o.get("finale")) {
            "la mission finale".to_string()
        } else {
            format!("acte {} : elle attend le joueur", en_texte(o.get("acte")))
        };
        mettre(&mut vue, "mission_principale", principale);
    }
    vue
}

/// Ce qu'une mission change à sa fin (REGLES.md 14.8), en plus de l'argent : la réputation chez le commanditaire
/// et chez la cible, le contrôle du quartier si la mission le visait, et l'entrée dans la faction si c'était sa
/// mission d'entrée. Renvoie les changements, en clair.
pub fn conclure(etat: &mut Monde, des: &mut Des, mission: &Dict, reussie: bool, jour: i64) -> Vec<String> {
    let commanditaire = champ(mission, "commanditaire");
    let cible = champ(mission, "cible");
    if !reussie {
        return monde::bouger_reputation(etat, &commanditaire, -1, true);
    }
    let rivale = etat
        .factions
        .get(&commanditaire)
        .map(|f| f.rivale.clone())
        .unwrap_or_default();
    // sa rivale désignée baisse d'un cran
    let mut changements = monde::bouger_reputation(etat, &commanditaire, 1, true);
    if cible != rivale {
        changements.extend(monde::bouger_reputation(etat, &cible, -1, true));
    }
    if vrai(mission.get("entree"))
        && monde::reputation(etat, &commanditaire) == Reputation::Ami
        && let Ok(entree) = monde::entrer(etat, &commanditaire)
    {
        changements.push(entree);
    }
    let points = mission.get("controle").and_then(Value::as_i64).unwrap_or(0);
    let lieu = champ(mission, "lieu");
    if points == 0 || !etat.quartiers.contains_key(&lieu) {
        return changements;
    }
    let mut change_de_mains = false;
    if let Some(q) = etat.quartiers.get_mut(&lieu) {
        let points = i32::try_from(points).unwrap_or(0);
        if points > 0 && q.maitre == commanditaire {
            q.controle = monde::CONTROLE_MAX.min(q.controle + points);
            changements.push(format!("{lieu} : contrôle {} pour {commanditaire}", q.controle));
        } else if points < 0 && q.maitre == cible {
            q.controle += points;
            if q.controle <= 0 {
                q.maitre = commanditaire.clone();
                q.controle = monde::CONTROLE_PRISE;
                q.attaque = None;
                q.attaquant = None;
                q.annoncee = false;
                changements.push(format!(
                    "{lieu} change de mains : {commanditaire} le prend à {cible}"
                ));
                change_de_mains = true;
            } else {
                changements.push(format!("{lieu} : contrôle {} pour {cible}", q.controle));
            }
        }
    }
    if change_de_mains {
        monde::noter(
            etat,
            jour,
            Echelle::Quartier,
            &lieu,
            &format!(
                "{lieu} change de mains : victoire {} sur {cible}.",
                de(&commanditaire)
            ),
            &[commanditaire.clone(), cible.clone()],
            "mission",
        );
        monde::planifier(etat, des, jour);
    }
    changements
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::economie::tests::empreinte;

    const VOLER: u32 = 1;
    const ELIMINER: u32 = 5;
    const DEFENDRE_: u32 = 12;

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
        let attaquant = monde::attaquants(&etat, quartier)[0].clone();
        let q = etat.quartiers.get_mut(quartier).unwrap();
        q.attaque = Some(jour);
        q.attaquant = Some(attaquant);
        etat
    }

    /// Les dés imposés d'un test Python (`Imposes(...)`), écrits tels qu'ils sont vraiment tirés (ramenés au
    /// nombre de faces, suivis des 1 que Python renvoie une fois la liste épuisée), relevés avec le vrai Python.
    fn imposes(valeurs: &[u32]) -> Des {
        Des::truques(valeurs)
    }

    fn reputation(etat: &mut Monde, faction: &str, cran: Reputation) {
        etat.reputation.insert(faction.to_string(), cran);
    }

    /// Une offre posée à la main : voler à B, pour Helix, contre les Rats.
    fn une_offre(etat: &mut Monde, champs: Value) -> Dict {
        let mut offre = json!({"id": "mission_1", "commanditaire": "Helix", "cible": "Rats", "lieu": "B",
            "objectif": "voler", "danger": "simple", "prime": 0, "recompense": 500, "retournement": null,
            "expire": 9, "source": "faction", "texte": "Voler, pour Helix, à B, contre Rats."})
        .as_object()
        .unwrap()
        .clone();
        offre.extend(champs.as_object().unwrap().clone());
        avec_offres(etat, |l| l.push(Value::Object(offre.clone())));
        offre
    }

    fn mission(valeur: Value) -> Dict {
        valeur.as_object().unwrap().clone()
    }

    fn noms(offres: &[Dict], cle: &str) -> Vec<String> {
        offres.iter().map(|o| champ(o, cle)).collect()
    }

    #[test]
    fn les_douze_objectifs_et_les_trente_retournements() {
        assert_eq!(OBJECTIFS.len(), 12);
        assert_eq!(OBJECTIFS.iter().collect::<BTreeSet<_>>().len(), 12);
        assert_eq!(retournements().len(), 30);
        assert_eq!(retournements().iter().collect::<BTreeSet<_>>().len(), 30);
        assert_eq!(
            DANGERS,
            [
                "un service",
                "simple",
                "risquée",
                "dangereuse",
                "très dangereuse",
                "exceptionnelle"
            ]
        );
    }

    #[test]
    fn le_danger_suit_l_experience_de_depart() {
        let tires: Vec<&str> = [DEBUTANT, AGUERRI, VETERAN]
            .iter()
            .map(|c| danger_tire(&mut imposes(&[5]), c, 0))
            .collect();
        assert_eq!(tires, ["simple", "risquée", "dangereuse"]);
        assert_eq!(danger_tire(&mut imposes(&[3]), DEBUTANT, 0), "un service"); // parfois un cran en dessous
        assert_eq!(danger_tire(&mut imposes(&[10]), DEBUTANT, 0), "risquée"); // rarement un cran au-dessus
        assert_eq!(danger_tire(&mut imposes(&[10]), VETERAN, 3), "exceptionnelle"); // jamais au-delà
        let tires: Vec<&str> = (0..200)
            .map(|g| danger_tire(&mut Des::avec_graine(g), DEBUTANT, 0))
            .collect();
        let compte = |d: &str| tires.iter().filter(|t| **t == d).count();
        assert!(compte("simple") > compte("un service"));
        assert!(compte("un service") > compte("risquée") && compte("risquée") > 0);
    }

    #[test]
    fn les_dangers_tires_sont_ceux_de_la_0_3() {
        // Relevé avec le moteur Python de la 0.3 : [missions.danger_tire(Des(g), cran) for g in range(40)].
        for (cran, attendu) in [
            (
                DEBUTANT,
                "7e861a84b0e741c5e193ebb4fda89546b921bb63d92ac45eaf9c0c617d6948bd",
            ),
            (
                AGUERRI,
                "b03962de6c3d2ab6c4c89dec3c7e06b9bfbdd6ce0729ce78e27ee89d717eaad8",
            ),
            (
                VETERAN,
                "08560512a71aa2a114cc5a11ca36cb5ec4576d9c84f82be89b6f7b76a7ebda1b",
            ),
        ] {
            let tires: Vec<&str> = (0..40)
                .map(|g| danger_tire(&mut Des::avec_graine(g), cran, 0))
                .collect();
            assert_eq!(empreinte(&tires.join(",")), attendu, "{cran}");
        }
    }

    #[test]
    fn tirer_une_offre() {
        let mut e = petit(); // le joueur est à D, que Helix (corporation) domine
        // Helix, contre les Rats, voler, à B, simple
        let o = tirer_offre(&mut e, &mut imposes(&[1, 2, VOLER, 1, 5, 2]), 6, DEBUTANT, &[]).unwrap();
        assert_eq!(
            serde_json::to_string(&o).unwrap(),
            r#"{"id":"mission_1","commanditaire":"Helix","objectif":"voler","lieu":"B","cible":"Rats","danger":"simple","prime":1,"recompense":1000,"retournement":null,"expire":6,"source":"faction","texte":"Voler, pour Helix, à B, contre Rats."}"#
        );
        // éliminer à C, avec un retournement
        let o = tirer_offre(
            &mut e,
            &mut imposes(&[1, 2, ELIMINER, 2, 5, 1, 4]),
            6,
            DEBUTANT,
            &[],
        )
        .unwrap();
        assert_eq!(o["controle"], -2);
        assert_eq!(o["lieu"], "C");
        assert_eq!(o["retournement"], retournements()[3].as_str());
        assert_eq!(o["id"], "mission_2");
        assert_eq!(o["texte"], "Éliminer, pour Helix, à C, contre Rats.");
        // défendre : chez le commanditaire
        let o = tirer_offre(
            &mut e,
            &mut imposes(&[1, 1, DEFENDRE_, 1, 5, 2]),
            6,
            DEBUTANT,
            &[],
        )
        .unwrap();
        assert_eq!(
            (&o["lieu"], &o["controle"], &o["cible"]),
            (&json!("D"), &json!(2), &json!("Lames"))
        );
        assert_eq!(e.autres["numero_offre"], 3);
    }

    #[test]
    fn une_offre_par_un_contact_ou_par_un_evenement() {
        let mut e = petit();
        let contacts = ["Mori".to_string(), "Ishikawa".to_string()];
        let o = tirer_offre(
            &mut e,
            &mut imposes(&[1, 2, VOLER, 1, 5, 2, 1, 1]),
            6,
            DEBUTANT,
            &contacts,
        )
        .unwrap();
        assert_eq!(
            (&o["source"], &o["contact"]),
            (&json!("contact"), &json!("Ishikawa"))
        );
        let mori = ["Mori".to_string()];
        let o = tirer_offre(
            &mut e,
            &mut imposes(&[1, 2, VOLER, 1, 5, 2, 2]),
            6,
            DEBUTANT,
            &mori,
        )
        .unwrap();
        assert!(!o.contains_key("contact"));
        // une coupure de courant à D
        monde::tirer_evenement(&mut e, &mut imposes(&[1, 1]), Echelle::Quartier, 2);
        let o = tirer_offre(&mut e, &mut imposes(&[1, 2, VOLER, 1, 5, 2]), 6, DEBUTANT, &[]).unwrap();
        assert_eq!(o["source"], "événement");
        assert!(champ(&o, "occasion").contains("Coupure de courant"));
        avec_offres(&mut e, |l| l.push(Value::Object(o.clone())));
        // une seule à la fois
        let o = tirer_offre(&mut e, &mut imposes(&[1, 2, VOLER, 1, 5, 2]), 6, DEBUTANT, &[]).unwrap();
        assert!(!o.contains_key("occasion"));
    }

    #[test]
    fn personne_ne_propose_rien_a_un_ennemi() {
        let mut e = petit();
        reputation(&mut e, "Helix", Reputation::Hostile);
        assert_eq!(commanditaires(&e), ["Lames", "Rats"]); // ceux d'ailleurs, faute de mieux ici
        reputation(&mut e, "Lames", Reputation::Recherche);
        reputation(&mut e, "Rats", Reputation::Hostile);
        assert_eq!(tirer_offre(&mut e, &mut imposes(&[]), 6, DEBUTANT, &[]), None);
    }

    #[test]
    fn la_mission_d_entree_d_une_faction_amie() {
        let mut e = petit();
        reputation(&mut e, "Helix", Reputation::Ami);
        let o = tirer_offre(&mut e, &mut imposes(&[1, 2, VOLER, 1, 5, 2, 1]), 6, DEBUTANT, &[]).unwrap();
        assert_eq!(o["entree"], true);
        let o = tirer_offre(&mut e, &mut imposes(&[1, 2, VOLER, 1, 5, 2, 2]), 6, DEBUTANT, &[]).unwrap();
        assert!(!o.contains_key("entree"));
        let vue = resume(&mission(
            json!({"id": "m", "commanditaire": "Helix", "entree": true}),
        ));
        assert!(champ(&vue, "mission_d_entree").contains("le fait entrer chez Helix"));
    }

    #[test]
    fn les_offres_se_renouvellent() {
        let mut e = petit();
        e.autres.shift_remove("prochaines_offres");
        // 2 offres, pour 4 jours (puis les 1 d'Imposes)
        let offres = renouveler(
            &mut e,
            &mut imposes(&[2, 4, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]),
            1,
            DEBUTANT,
            &[],
        );
        assert_eq!(offres.len(), 2);
        assert_eq!(e.autres["prochaines_offres"], 5);
        assert!(offres.iter().all(|o| o["expire"] == 5));
        // rien ne bouge avant la date
        assert_eq!(renouveler(&mut e, &mut imposes(&[]), 4, DEBUTANT, &[]), offres);
        let anciennes = noms(&offres, "id");
        let mut des = imposes(&[
            3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        ]);
        renouveler(&mut e, &mut des, 5, DEBUTANT, &[]);
        let nouvelles = noms(&offres_de(&e), "id");
        assert_eq!(nouvelles.len(), 3);
        assert!(nouvelles.iter().all(|id| !anciennes.contains(id))); // les autres ont disparu
        assert_eq!(e.autres["prochaines_offres"], 6);
    }

    fn offres_de(e: &Monde) -> Vec<Dict> {
        offres(e)
    }

    #[test]
    fn une_melee_annoncee_fait_recruter_les_deux_camps() {
        let mut e = attaque(petit(), "B", 5);
        e.ici = "B".to_string();
        monde::avancer(&mut e, &mut imposes(&[]), 5);
        let offres = renouveler(&mut e, &mut imposes(&[1, 1]), 5, DEBUTANT, &[]);
        let vus: Vec<(String, String, String)> = offres
            .iter()
            .map(|o| (champ(o, "commanditaire"), champ(o, "camp"), champ(o, "source")))
            .collect();
        assert_eq!(
            vus,
            [
                ("Rats".to_string(), "défense".to_string(), "mêlée".to_string()),
                ("Lames".to_string(), "attaque".to_string(), "mêlée".to_string())
            ]
        );
        assert_eq!(
            offres[0]["texte"],
            "Se battre pour Rats dans la mêlée de B, côté défense, contre Lames."
        );
        assert_eq!(offres[0]["expire"], 6);
        assert_eq!(renouveler(&mut e, &mut imposes(&[]), 5, DEBUTANT, &[]).len(), 2); // pas deux fois
        reputation(&mut e, "Lames", Reputation::Hostile);
        avec_offres(&mut e, Vec::clear);
        let offres = renouveler(&mut e, &mut imposes(&[1]), 5, DEBUTANT, &[]);
        assert_eq!(noms(&offres, "commanditaire"), ["Rats"]);
        e.ici = "D".to_string(); // il s'en va ; le lendemain, la mêlée a été jouée sans lui
        monde::avancer(&mut e, &mut imposes(&[1; 20]), 6);
        assert!(renouveler(&mut e, &mut imposes(&[]), 6, DEBUTANT, &[]).is_empty());
    }

    #[test]
    fn prendre_une_offre_et_ce_que_le_mj_en_montre() {
        let mut e = petit();
        let o = une_offre(&mut e, json!({"retournement": "C'est un piège.", "controle": -2}));
        assert_eq!(
            Value::Object(resume(&o)),
            json!({"id": "mission_1", "texte": "Voler, pour Helix, à B, contre Rats.", "danger": "simple",
                   "recompense": 500})
        );
        assert_eq!(
            serde_json::to_string(&prendre(&mut e, "mission_1").unwrap()).unwrap(),
            r#"{"commanditaire":"Helix","cible":"Rats","lieu":"B","objectif":"voler","controle":-2}"#
        );
        assert!(offres(&e).is_empty());
        let erreur = prendre(&mut e, "mission_1").unwrap_err();
        assert_eq!(erreur.0, "Pas d'offre « mission_1 ». Offres ouvertes : aucune.");
        une_offre(&mut e, json!({"id": "mission_2"}));
        assert_eq!(
            offre(&e, "mission_9").unwrap_err().0,
            "Pas d'offre « mission_9 ». Offres ouvertes : ['mission_2']."
        );
    }

    #[test]
    fn le_resume_d_une_mission_principale() {
        let o = mission(
            json!({"id": "m", "commanditaire": "Helix", "principale": true, "acte": 2,
                               "retournement": "Un piège.", "contact": "Mori"}),
        );
        let vue = resume(&o);
        assert_eq!(vue["mission_principale"], "acte 2 : elle attend le joueur");
        assert_eq!(vue["contact"], "Mori");
        assert!(!vue.contains_key("retournement"));
        let finale = mission(json!({"id": "m", "principale": true, "finale": true, "acte": 3}));
        assert_eq!(resume(&finale)["mission_principale"], "la mission finale");
    }

    // --- La fin d'une mission -------------------------------------------------------------------------------

    #[test]
    fn une_mission_reussie_change_la_reputation() {
        let mut e = petit();
        let m = mission(json!({"commanditaire": "Helix", "cible": "Rats", "lieu": "B", "objectif": "voler"}));
        assert_eq!(
            conclure(&mut e, &mut imposes(&[]), &m, true, 3),
            ["Helix : neutre → ami", "Rats : neutre → hostile"]
        );
        let mut e = petit();
        // la cible est la rivale
        let m = mission(json!({"commanditaire": "Lames", "cible": "Rats", "lieu": "B", "objectif": "voler"}));
        assert_eq!(
            conclure(&mut e, &mut imposes(&[]), &m, true, 3),
            ["Lames : neutre → ami", "Rats : neutre → hostile"]
        );
        // la rivale et la cible
        let m =
            mission(json!({"commanditaire": "Lames", "cible": "Helix", "lieu": "D", "objectif": "voler"}));
        assert_eq!(
            conclure(&mut e, &mut imposes(&[]), &m, true, 3),
            ["Rats : hostile → recherché", "Helix : neutre → hostile"]
        );
        assert_eq!(
            serde_json::to_string(&e.reputation).unwrap(),
            r#"{"Lames":"ami","Rats":"recherché","Helix":"hostile"}"#
        );
    }

    #[test]
    fn une_mission_ratee_decoit_le_commanditaire() {
        let mut e = petit();
        let m = mission(
            json!({"commanditaire": "Helix", "cible": "Rats", "lieu": "B", "objectif": "voler",
                               "controle": -2}),
        );
        assert_eq!(
            conclure(&mut e, &mut imposes(&[]), &m, false, 3),
            ["Helix : neutre → hostile"]
        );
        assert_eq!(monde::reputation(&e, "Rats"), Reputation::Neutre);
        assert_eq!(e.quartiers["B"].controle, 3);
    }

    #[test]
    fn une_mission_contre_un_quartier_lui_coute_deux_points() {
        let mut e = petit();
        let mut m = mission(
            json!({"commanditaire": "Lames", "cible": "Rats", "lieu": "C", "objectif": "saboter",
                                   "controle": -2}),
        );
        assert!(
            conclure(&mut e, &mut imposes(&[]), &m, true, 3)
                .contains(&"C : contrôle 6 pour Rats".to_string())
        );
        m.insert("lieu".to_string(), json!("B")); // B n'a que 3 points : il tombe à 1, puis change de mains
        conclure(&mut e, &mut imposes(&[]), &m, true, 3);
        assert_eq!(e.quartiers["B"].controle, 1);
        let changements = conclure(&mut e, &mut imposes(&[1, 1, 1, 1]), &m, true, 4);
        assert!(changements.contains(&"B change de mains : Lames le prend à Rats".to_string()));
        assert_eq!(
            (e.quartiers["B"].maitre.as_str(), e.quartiers["B"].controle),
            ("Lames", 5)
        );
        assert!(
            e.journal
                .last()
                .unwrap()
                .texte
                .contains("victoire de Lames sur Rats")
        );
        // Relevé avec le moteur Python de la 0.3 : l'état du monde après ces trois conclusions
        assert_eq!(
            serde_json::to_string(&e.quartiers).unwrap(),
            r#"{"A":{"district":"Nord","voisins":["B"],"maitre":"Lames","controle":6,"attaque":null,"attaquant":null},"B":{"district":"Nord","voisins":["A","C"],"maitre":"Lames","controle":5,"attaque":5,"attaquant":"Rats"},"C":{"district":"Nord","voisins":["B","D"],"maitre":"Rats","controle":6,"attaque":5,"attaquant":"Lames"},"D":{"district":"Sud","voisins":["C"],"maitre":"Helix","controle":7,"attaque":null,"attaquant":null}}"#
        );
        assert_eq!(
            serde_json::to_string(&e.journal).unwrap(),
            r#"[{"jour":4,"echelle":"quartier","lieu":"B","texte":"B change de mains : victoire de Lames sur Rats.","factions":["Lames","Rats"],"genre":"mission"}]"#
        );
        let defense = mission(json!({"commanditaire": "Helix", "cible": "Rats", "lieu": "D",
                                     "objectif": "défendre un lieu", "controle": 2}));
        assert!(
            conclure(&mut e, &mut imposes(&[]), &defense, true, 4)
                .contains(&"D : contrôle 9 pour Helix".to_string())
        );
    }

    #[test]
    fn la_mission_d_entree_reussie_fait_un_membre() {
        let mut e = petit();
        reputation(&mut e, "Helix", Reputation::Ami);
        let m = mission(
            json!({"commanditaire": "Helix", "cible": "Rats", "lieu": "B", "objectif": "voler",
                               "entree": true}),
        );
        assert!(
            conclure(&mut e, &mut imposes(&[]), &m, true, 3).contains(&"Helix : ami → membre".to_string())
        );
        assert_eq!(monde::reputation(&e, "Helix"), Reputation::Membre);
        assert!(monde::loge(&e));
    }

    // --- Les offres d'une vraie campagne, comparées à la 0.3 --------------------------------------------------

    /// Une carte tirée (`monde.creer(Des(carte), "Cyberpunk")`), avec ou sans lieux et trame, puis, jour après
    /// jour, `monde.avancer` et `missions.renouveler` avec les mêmes dés. Rend les offres de chaque jour et l'état
    /// final, en JSON compact, comme `json.dumps(..., separators=(",", ":"), ensure_ascii=False)`.
    fn campagne(
        carte: i128,
        graine: i128,
        trame_et_lieux: bool,
        jours: std::ops::Range<i64>,
        cran: &str,
        contacts: &[String],
    ) -> String {
        let mut e = monde::creer(&mut Des::avec_graine(carte), "Cyberpunk", None).unwrap();
        if trame_et_lieux {
            lieux::installer(&mut e, &mut Des::avec_graine(carte), "Cyberpunk").unwrap();
            let standard = trame::NomDeType::depuis_valeur(trame::STANDARD).unwrap();
            trame::creer_dans(&mut e, &mut Des::avec_graine(carte), standard, cran, 1).unwrap();
        }
        let mut des = Des::avec_graine(graine);
        let mut journal = Vec::new();
        for jour in jours {
            monde::avancer(&mut e, &mut des, jour);
            let offres = renouveler(&mut e, &mut des, jour, cran, contacts);
            journal.push(serde_json::to_string(&offres).unwrap());
        }
        journal.push(serde_json::to_string(&e.vers_json()).unwrap());
        journal.join("\n")
    }

    #[test]
    fn les_offres_d_une_campagne_sont_celles_de_la_0_3() {
        // Relevé avec le moteur Python de la 0.3, carte 2, dés 5, jours 1 à 14, débutant
        let simple = campagne(2, 5, false, 1..15, DEBUTANT, &[]);
        assert!(simple.starts_with(
            r#"[{"id":"mission_1","commanditaire":"Sanwa Énergie","objectif":"défendre un lieu","lieu":"les Silos""#
        ));
        assert_eq!(
            empreinte(&simple),
            "ebb2025ba9d2ae9e532896718029564644ae3a106d97d3b0196206e0385725e6"
        );
    }

    #[test]
    fn les_offres_d_une_campagne_avec_trame_et_lieux_sont_celles_de_la_0_3() {
        // Relevé avec le moteur Python de la 0.3, carte 3 (lieux et trame standard tirés avec Des(3)), dés 7,
        // jours 1 à 24, aguerri, deux contacts : missions principales, offres de mêlée, contacts, endroits,
        // occasions et missions qui touchent la trame.
        let contacts = ["Mori".to_string(), "Ishikawa".to_string()];
        let complet = campagne(3, 7, true, 1..25, AGUERRI, &contacts);
        for marque in [
            "\"principale\":true",
            "touche_la_trame",
            "\"endroit\"",
            "\"contact\"",
            "\"occasion\"",
            "mêlée",
        ] {
            assert!(complet.contains(marque), "{marque}");
        }
        assert_eq!(
            empreinte(&complet),
            "fb1e4831b807787cb05da37e28d2f77166665ae2ff1a1d62076eadb4dfa4c35b"
        );
    }
}
