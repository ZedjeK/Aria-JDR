//! Les lieux d'un quartier (REGLES.md 15.4) : tirés une fois avec la carte, retrouvés toute la campagne.
//!
//! Chaque quartier a de 3 à 5 lieux, un quartier sur trois en cache un de plus. Un lieu a un type, une enseigne
//! et un tenancier. Le commerce passe par eux : on achète une arme là où on en vend. L'état vit sous
//! `etat["lieux"]` ; une campagne sans cette clé garde le commerce d'avant.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::OnceLock;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::des::Des;
use crate::monde::{self, Monde, Reputation, choisir};
use crate::noms::{self, NomImpossible, ecrire_cle, lire_cle, repr_liste};
use crate::pnj::{self, ELITE, FAIBLE, FORTE, MOYENNE, ORDRE};
use crate::ressources;

pub const TYPES_PAR_GENRE: usize = 16;
pub const ENSEIGNES: usize = 60;
pub const BOIRE: &str = "boire";
pub const SOINS: &str = "soins";
pub const ARMES: &str = "armes";
pub const MATERIEL: &str = "materiel";
pub const IMPLANTS: &str = "implants";
pub const VEHICULES: &str = "vehicules";
pub const BESOINS: [&str; 6] = [BOIRE, SOINS, ARMES, MATERIEL, IMPLANTS, VEHICULES];
pub const MINIMUM_PAR_DISTRICT: [&str; 4] = [BOIRE, SOINS, ARMES, MATERIEL];
/// Un quartier sur trois cache un lieu de plus.
pub const CHANCE_CACHE: u32 = 3;
pub const QG: &str = "quartier général";
/// Sur 1d6, la menace d'un tenancier, avant les bornes de son rôle.
pub const MENACES_DU_TENANCIER: [&str; 6] = [FAIBLE, FAIBLE, FAIBLE, MOYENNE, MOYENNE, FORTE];

/// Ce qu'il faut pour un besoin, dit au joueur qui ne le trouve pas dans son quartier.
pub fn ce_qu_il_faut(besoin: &str) -> Option<&'static str> {
    match besoin {
        BOIRE => Some("un endroit où boire"),
        SOINS => Some("un lieu où se faire soigner"),
        ARMES => Some("une armurerie"),
        MATERIEL => Some("un marché"),
        IMPLANTS => Some("un poseur d'implants"),
        VEHICULES => Some("un garage"),
        _ => None,
    }
}

/// L'attitude des tenanciers selon la réputation du joueur chez le maître du quartier.
pub fn attitude_du_cran(cran: Reputation) -> &'static str {
    match cran {
        Reputation::Recherche | Reputation::Hostile => "hostile",
        Reputation::Neutre => "neutre",
        Reputation::Ami | Reputation::Membre => "amical",
    }
}

/// Ce que les lieux ne permettent pas : le message est renvoyé tel quel au MJ.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct LieuImpossible(pub String);

/// Un type de lieu de la bibliothèque : son nom, ce qu'on y trouve, le rôle de son tenancier.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Modele {
    pub nom: String,
    pub vend: Vec<String>,
    pub role: String,
}

#[derive(Debug, Default, Deserialize)]
struct Bibliotheque {
    types: IndexMap<String, Vec<Modele>>,
    caches: IndexMap<String, Vec<Modele>>,
    enseignes: IndexMap<String, Vec<String>>,
}

fn charge() -> &'static Result<Bibliotheque, String> {
    static B: OnceLock<Result<Bibliotheque, String>> = OnceLock::new();
    B.get_or_init(|| ressources::lire_bibliotheque("lieux.json").map_err(|e| e.to_string()))
}

fn bibliotheque() -> &'static Bibliotheque {
    static VIDE: OnceLock<Bibliotheque> = OnceLock::new();
    charge()
        .as_ref()
        .unwrap_or_else(|_| VIDE.get_or_init(Bibliotheque::default))
}

fn du_genre<'a, T>(table: &'a IndexMap<String, Vec<T>>, genre: &str) -> &'a [T] {
    table
        .get(genre)
        .or_else(|| table.get("generique"))
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// Les types de lieux du genre ; ceux du jeu générique sinon.
pub fn types(genre: &str) -> &'static [Modele] {
    du_genre(&bibliotheque().types, genre)
}

/// Les lieux cachés possibles du genre.
pub fn caches(genre: &str) -> &'static [Modele] {
    du_genre(&bibliotheque().caches, genre)
}

/// Les enseignes du genre.
pub fn enseignes(genre: &str) -> &'static [String] {
    du_genre(&bibliotheque().enseignes, genre)
}

/// Celui qui tient un lieu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tenancier {
    pub nom: String,
    pub sexe: String,
    pub role: String,
    pub menace: String,
    pub caractere: String,
    pub signe: String,
}

/// Un lieu d'un quartier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lieu {
    pub nom: String,
    #[serde(rename = "type")]
    pub type_lieu: String,
    pub vend: Vec<String>,
    pub cache: bool,
    pub trouve: bool,
    /// La faction d'un quartier général.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faction: Option<String>,
    pub tenancier: Tenancier,
}

/// Les lieux d'une campagne, rangés sous `etat["lieux"]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lieux {
    pub genre: String,
    /// Les quartiers dont le joueur connaît les lieux.
    pub connus: Vec<String>,
    pub par_quartier: IndexMap<String, Vec<Lieu>>,
}

/// Ce que le MJ reçoit d'un lieu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VueLieu {
    pub lieu: String,
    pub tenancier: String,
    pub role: String,
    pub attitude: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caractere: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signe: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_y_trouve: Option<Vec<String>>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cache: bool,
}

/// Les lieux de la campagne, si elle en a.
pub fn lire(etat: &Monde) -> Option<Lieux> {
    lire_cle(etat, "lieux")
}

/// Range les lieux dans l'état de la campagne.
pub fn ecrire(etat: &mut Monde, lieux: &Lieux) {
    ecrire_cle(etat, "lieux", lieux);
}

/// Vrai si la campagne a ses lieux.
pub fn actifs(etat: Option<&Monde>) -> bool {
    etat.is_some_and(|e| e.autres.contains_key("lieux"))
}

/// Le rôle de PNJ du genre, par son nom (`pnj.roles(genre).get(role)` du Python).
fn role_de_pnj(genre: &str, role: &str) -> Option<&'static pnj::Role> {
    pnj::roles(genre).ok()?.get(role).copied()
}

/// La place d'une menace dans l'ordre (faible si elle est inconnue).
fn rang(menace: &str) -> usize {
    pnj::rang(menace).unwrap_or(0)
}

// --- Le tirage, à la création de la carte ---------------------------------------------------------------

/// La menace d'un tenancier : 1d6 (1-3 faible, 4-5 moyenne, 6 forte), dans les bornes de son rôle.
pub fn menace(des: &mut Des, genre: &str, role: &str) -> &'static str {
    let r = role_de_pnj(genre, role);
    let borne = |b: Option<&String>, defaut: &str| rang(b.map_or(defaut, String::as_str));
    let jet = des.lancer(6) as usize;
    let tiree = jet
        .checked_sub(1)
        .and_then(|i| MENACES_DU_TENANCIER.get(i))
        .copied()
        .unwrap_or(FAIBLE);
    let place = rang(tiree).max(borne(r.and_then(|r| r.min.as_ref()), FAIBLE));
    let place = place.min(borne(r.and_then(|r| r.max.as_ref()), ELITE));
    ORDRE.get(place).copied().unwrap_or(FAIBLE)
}

/// Ordre des dés : sexe, [le nom], menace, caractère, signe.
fn tenancier(etat: &mut Monde, des: &mut Des, genre: &str, role: &str) -> Result<Tenancier, NomImpossible> {
    let sexe = choisir(des, &noms::SEXES).copied().unwrap_or(noms::HOMME);
    let nom = if noms::actifs(Some(etat)) {
        noms::tirer(etat, des, sexe, None, false)?
    } else {
        "le tenancier".to_string()
    };
    let menace = menace(des, genre, role);
    let (caractere, signe) = pnj::traits(genre, des).unwrap_or_default();
    Ok(Tenancier {
        nom,
        sexe: sexe.to_string(),
        role: role.to_string(),
        menace: menace.to_string(),
        caractere,
        signe,
    })
}

/// Une enseigne jamais vue sur la carte ; quand toutes ont servi, une que ce type de lieu n'a pas.
fn enseigne(
    des: &mut Des,
    genre: &str,
    type_lieu: &str,
    prises: &mut HashMap<String, HashSet<String>>,
) -> String {
    let toutes = enseignes(genre);
    let deja: HashSet<&String> = prises.values().flatten().collect();
    let mut libres: Vec<&String> = toutes.iter().filter(|e| !deja.contains(e)).collect();
    if libres.is_empty() {
        let du_type = prises.get(type_lieu);
        libres = toutes
            .iter()
            .filter(|e| !du_type.is_some_and(|d| d.contains(*e)))
            .collect();
    }
    if libres.is_empty() {
        libres = toutes.iter().collect();
    }
    let choisie = choisir(des, &libres).map(|e| (*e).clone()).unwrap_or_default();
    prises
        .entry(type_lieu.to_string())
        .or_default()
        .insert(choisie.clone());
    choisie
}

/// Ordre des dés : enseigne, puis le tenancier.
fn lieu_tire(
    etat: &mut Monde,
    des: &mut Des,
    genre: &str,
    modele: &Modele,
    prises: &mut HashMap<String, HashSet<String>>,
    cache: bool,
) -> Result<Lieu, NomImpossible> {
    let enseigne = enseigne(des, genre, &modele.nom, prises);
    Ok(Lieu {
        nom: format!("{} {enseigne}", modele.nom),
        type_lieu: modele.nom.clone(),
        vend: modele.vend.clone(),
        cache,
        trouve: !cache,
        faction: None,
        tenancier: tenancier(etat, des, genre, &modele.role)?,
    })
}

/// Tire les lieux de toute la carte. Par quartier : le nombre (1d3 + 2), puis chaque lieu (type, enseigne,
/// tenancier) ; ensuite le minimum de chaque district, les quartiers généraux, et les lieux cachés (1d3 par
/// quartier, puis le lieu). Une erreur si les noms d'une origine sont épuisés.
pub fn installer(etat: &mut Monde, des: &mut Des, genre: &str) -> Result<(), NomImpossible> {
    let tous = types(genre);
    let mut prises: HashMap<String, HashSet<String>> = HashMap::new();
    let mut par_quartier: IndexMap<String, Vec<Lieu>> = IndexMap::new();
    let quartiers: Vec<String> = etat.quartiers.keys().cloned().collect();
    for quartier in quartiers.iter().cloned() {
        let mut restants: Vec<&Modele> = tous.iter().collect();
        let mut lieux = Vec::new();
        for _ in 0..des.lancer(3) + 2 {
            let jet = des.lancer(u32::try_from(restants.len()).unwrap_or(u32::MAX)) as usize;
            let Some(i) = jet.checked_sub(1).filter(|i| *i < restants.len()) else {
                break;
            };
            let modele = restants.remove(i);
            lieux.push(lieu_tire(etat, des, genre, modele, &mut prises, false)?);
        }
        par_quartier.insert(quartier, lieux);
    }
    let compte =
        |par_quartier: &IndexMap<String, Vec<Lieu>>, q: &str| par_quartier.get(q).map_or(0, Vec::len);
    let districts: Vec<(String, Vec<String>)> = etat
        .districts
        .iter()
        .map(|(nom, membres)| (nom.clone(), membres.clone()))
        .collect();
    for (district, membres) in districts {
        for besoin in MINIMUM_PAR_DISTRICT {
            let couvert = membres
                .iter()
                .filter_map(|q| par_quartier.get(q))
                .flatten()
                .any(|l| l.vend.iter().any(|v| v == besoin));
            if couvert {
                continue;
            }
            let Some(modele) = tous.iter().find(|t| t.vend.iter().any(|v| v == besoin)) else {
                continue;
            };
            let Some(pauvre) = membres.iter().min_by_key(|q| compte(&par_quartier, q)).cloned() else {
                continue;
            };
            let lieu = lieu_tire(etat, des, genre, modele, &mut prises, false)?;
            par_quartier.entry(pauvre).or_default().push(lieu);
        }
        if let Some(dominant) = monde::domine(etat, &district) {
            let siege = membres
                .iter()
                .find(|q| etat.quartiers.get(*q).is_some_and(|q| q.maitre == dominant))
                .cloned();
            if let Some(siege) = siege {
                let chef = etat
                    .factions
                    .get(&dominant)
                    .map(|f| f.chef.clone())
                    .filter(|chef| !chef.is_empty())
                    .unwrap_or_else(|| "le chef".to_string());
                par_quartier.entry(siege).or_default().push(Lieu {
                    nom: format!("{QG} {}", monde::de(&dominant)),
                    type_lieu: QG.to_string(),
                    vend: Vec::new(),
                    cache: false,
                    trouve: true,
                    faction: Some(dominant),
                    tenancier: Tenancier {
                        nom: chef,
                        sexe: noms::HOMME.to_string(),
                        role: "chef".to_string(),
                        menace: FORTE.to_string(),
                        caractere: String::new(),
                        signe: String::new(),
                    },
                });
            }
        }
    }
    for quartier in quartiers {
        if des.lancer(CHANCE_CACHE) == 1
            && let Some(modele) = choisir(des, caches(genre))
        {
            let lieu = lieu_tire(etat, des, genre, modele, &mut prises, true)?;
            par_quartier.entry(quartier).or_default().push(lieu);
        }
    }
    let lieux = Lieux {
        genre: genre.to_string(),
        connus: vec![etat.ici.clone()],
        par_quartier,
    };
    ecrire(etat, &lieux);
    Ok(())
}

// --- Ce que le joueur connaît ---------------------------------------------------------------------------

/// Le quartier demandé, ou celui du joueur.
fn quartier_ou_ici(etat: &Monde, quartier: Option<&str>) -> String {
    quartier
        .filter(|q| !q.is_empty())
        .map_or_else(|| etat.ici.clone(), str::to_string)
}

/// Les lieux d'un quartier (celui du joueur par défaut) ; sans les lieux cachés qu'il n'a pas trouvés.
pub fn du_quartier(etat: &Monde, quartier: Option<&str>, caches: bool) -> Vec<Lieu> {
    let quartier = quartier_ou_ici(etat, quartier);
    lire(etat)
        .and_then(|mut l| l.par_quartier.swap_remove(&quartier))
        .unwrap_or_default()
        .into_iter()
        .filter(|l| caches || l.trouve)
        .collect()
}

/// Le joueur connaît maintenant les lieux de ce quartier.
pub fn visiter(etat: &mut Monde, quartier: &str) {
    if let Some(mut l) = lire(etat)
        && !l.connus.iter().any(|q| q == quartier)
    {
        l.connus.push(quartier.to_string());
        ecrire(etat, &l);
    }
}

/// Le lieu caché du quartier où est le joueur, s'il ne l'avait pas trouvé : il le connaît maintenant.
pub fn reveler(etat: &mut Monde) -> Option<Lieu> {
    let ici = etat.ici.clone();
    let mut l = lire(etat)?;
    let lieu = l
        .par_quartier
        .get_mut(&ici)?
        .iter_mut()
        .find(|lieu| lieu.cache && !lieu.trouve)?;
    lieu.trouve = true;
    let trouve = lieu.clone();
    ecrire(etat, &l);
    Some(trouve)
}

/// Un lieu du quartier où est le joueur, par son nom.
pub fn lieu(etat: &Monde, nom: &str) -> Result<Lieu, LieuImpossible> {
    let ici = du_quartier(etat, None, false);
    if let Some(l) = ici.iter().find(|l| l.nom == nom) {
        return Ok(l.clone());
    }
    let noms_ici: Vec<&str> = ici.iter().map(|l| l.nom.as_str()).collect();
    Err(LieuImpossible(format!(
        "Pas de lieu « {nom} » ici. Lieux du quartier : {}.",
        repr_liste(&noms_ici)
    )))
}

/// L'attitude des tenanciers d'un quartier : elle suit la réputation du joueur chez celui qui le tient.
pub fn attitude(etat: &Monde, quartier: Option<&str>) -> &'static str {
    let maitre = etat
        .quartiers
        .get(&quartier_ou_ici(etat, quartier))
        .map(|q| q.maitre.as_str())
        .unwrap_or_default();
    attitude_du_cran(monde::reputation(etat, maitre))
}

// --- Le commerce passe par les lieux --------------------------------------------------------------------

/// Le lieu le plus proche qui répond au besoin, de quartier en quartier : (lieu, quartier).
pub fn plus_proche(etat: &Monde, besoin: &str) -> Option<(String, String)> {
    let ici = etat.ici.clone();
    let mut vus: BTreeSet<String> = BTreeSet::from([ici.clone()]);
    let mut file = VecDeque::from([ici]);
    while let Some(quartier) = file.pop_front() {
        for l in du_quartier(etat, Some(&quartier), false) {
            if l.vend.iter().any(|v| v == besoin) {
                return Some((l.nom, quartier));
            }
        }
        let voisins = etat.quartiers.get(&quartier).map(|q| q.voisins.as_slice());
        for voisin in voisins.unwrap_or_default() {
            if vus.insert(voisin.clone()) {
                file.push_back(voisin.clone());
            }
        }
    }
    None
}

/// Vérifie que le quartier où est le joueur a un lieu pour ce besoin, et renvoie son nom. Refuse sinon, en disant
/// où aller. `None` si la carte n'a aucun lieu pour ce besoin : le commerce reste alors libre.
pub fn exiger(etat: &Monde, besoin: &str) -> Result<Option<String>, LieuImpossible> {
    if let Some(l) = du_quartier(etat, None, false)
        .into_iter()
        .find(|l| l.vend.iter().any(|v| v == besoin))
    {
        return Ok(Some(l.nom));
    }
    let Some((nom, quartier)) = plus_proche(etat, besoin) else {
        return Ok(None);
    };
    Err(LieuImpossible(format!(
        "Il n'y a pas d'endroit pour cela {} : il faut {}. Le plus proche : {nom}, {}.",
        monde::a(&etat.ici),
        ce_qu_il_faut(besoin).unwrap_or(besoin),
        monde::a(&quartier)
    )))
}

/// Un lieu du quartier où une mission peut se passer : jamais un lieu caché.
pub fn endroit(etat: &Monde, des: &mut Des, quartier: &str) -> Option<String> {
    let possibles: Vec<String> = lire(etat)?
        .par_quartier
        .swap_remove(quartier)?
        .into_iter()
        .filter(|l| !l.cache)
        .map(|l| l.nom)
        .collect();
    choisir(des, &possibles).cloned()
}

// --- Ce qu'on en montre ---------------------------------------------------------------------------------

/// Les lieux du quartier où est le joueur, pour le MJ : qui les tient, ce qu'on y trouve.
pub fn decrire(etat: &Monde) -> Vec<VueLieu> {
    let ton = attitude(etat, None);
    du_quartier(etat, None, false)
        .into_iter()
        .map(|l| {
            let t = l.tenancier;
            let traits = !t.caractere.is_empty();
            VueLieu {
                lieu: l.nom,
                tenancier: t.nom,
                role: t.role,
                attitude: ton.to_string(),
                caractere: traits.then_some(t.caractere),
                signe: traits.then_some(t.signe),
                on_y_trouve: (!l.vend.is_empty()).then_some(l.vend),
                cache: l.cache,
            }
        })
        .collect()
}

/// Les lieux que le joueur connaît, pour la commande « carte ».
pub fn carte(etat: &Monde) -> Vec<String> {
    let mut lignes = vec!["Les lieux que tu connais :".to_string()];
    let connus = lire(etat).map(|l| l.connus).unwrap_or_default();
    for quartier in etat.quartiers.keys() {
        if connus.contains(quartier) {
            let noms_ici: Vec<String> = du_quartier(etat, Some(quartier), false)
                .into_iter()
                .map(|l| format!("{} ({})", l.nom, l.tenancier.nom))
                .collect();
            lignes.push(format!("  {quartier} : {}", noms_ici.join(", ")));
        }
    }
    lignes
}

/// Ce qui cloche dans la bibliothèque des lieux.
pub fn verifier_tables() -> Vec<String> {
    let b = match charge() {
        Ok(b) => b,
        Err(e) => return vec![e.clone()],
    };
    let mut fautes = Vec::new();
    for (genre, liste) in &b.types {
        let differents: BTreeSet<&str> = liste.iter().map(|t| t.nom.as_str()).collect();
        if liste.len() != TYPES_PAR_GENRE || differents.len() != TYPES_PAR_GENRE {
            fautes.push(format!(
                "types / {genre} : {TYPES_PAR_GENRE} types différents attendus"
            ));
        }
        for besoin in MINIMUM_PAR_DISTRICT {
            if !liste.iter().any(|t| t.vend.iter().any(|v| v == besoin)) {
                fautes.push(format!("types / {genre} : aucun lieu pour « {besoin} »"));
            }
        }
    }
    for (cle, table) in [("types", &b.types), ("caches", &b.caches)] {
        for (genre, liste) in table {
            for t in liste {
                if t.vend.iter().any(|v| !BESOINS.contains(&v.as_str())) {
                    fautes.push(format!("{cle} / {genre} / {} : besoin inconnu", t.nom));
                }
                if role_de_pnj(genre, &t.role).is_none() {
                    fautes.push(format!(
                        "{cle} / {genre} / {} : rôle inconnu « {} »",
                        t.nom, t.role
                    ));
                }
            }
        }
    }
    for (genre, liste) in &b.enseignes {
        let differentes = liste.iter().collect::<BTreeSet<_>>().len();
        if liste.len() != ENSEIGNES || differentes != ENSEIGNES {
            fautes.push(format!(
                "enseignes / {genre} : {ENSEIGNES} enseignes différentes attendues, {differentes} trouvées"
            ));
        }
    }
    fautes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::noms::essais::{imposes, petit};

    /// Le petit monde avec ses lieux. Sans dés imposés, tout sort sur 1 : chaque quartier a un bar, un club et un
    /// marché, plus une planque cachée ; le code ajoute ce qui manque à chaque district.
    fn carte_ici(des: &[u32], ici: &str) -> Monde {
        let mut etat = petit();
        etat.ici = ici.to_string();
        noms::installer(&mut etat, "Cyberpunk", "Osaka");
        pnj::installer(&mut etat, "Cyberpunk");
        installer(&mut etat, &mut imposes(des), "Cyberpunk").unwrap();
        etat
    }

    fn une_carte() -> Monde {
        carte_ici(&[], "D")
    }

    fn noms_des_lieux(etat: &Monde, quartier: &str, caches: bool) -> Vec<String> {
        du_quartier(etat, Some(quartier), caches)
            .into_iter()
            .map(|l| l.nom)
            .collect()
    }

    fn changer_reputation(etat: &mut Monde, faction: &str, cran: Reputation) {
        etat.reputation.insert(faction.to_string(), cran);
    }

    fn vendu_par_district(etat: &Monde) -> Vec<BTreeSet<String>> {
        etat.districts
            .values()
            .map(|membres| {
                membres
                    .iter()
                    .flat_map(|q| du_quartier(etat, Some(q), false))
                    .flat_map(|l| l.vend)
                    .collect()
            })
            .collect()
    }

    #[test]
    fn la_bibliotheque_est_complete() {
        assert_eq!(verifier_tables(), Vec::<String>::new());
    }

    #[test]
    fn chaque_quartier_recoit_ses_lieux() {
        let etat = une_carte();
        assert_eq!(
            noms_des_lieux(&etat, "C", false),
            ["bar Pluie d'or", "club Silicium", "marché Kabuki"]
        );
        assert_eq!(
            noms_des_lieux(&etat, "C", true).last().unwrap(),
            "planque Dernière Dose"
        );
        assert!(actifs(Some(&etat)) && !actifs(Some(&petit())) && !actifs(None));
        assert_eq!(lire(&etat).unwrap().connus, ["D"]);
    }

    #[test]
    fn le_nombre_de_lieux_va_de_trois_a_cinq() {
        let etat = carte_ici(&[3], "D"); // le premier quartier tire 3 : cinq lieux
        assert!(noms_des_lieux(&etat, "A", false).len() >= 5);
        assert_eq!(noms_des_lieux(&etat, "C", false).len(), 3);
    }

    #[test]
    fn le_code_complete_le_minimum_de_chaque_district() {
        let etat = une_carte();
        // le Nord n'avait ni soins…
        assert!(noms_des_lieux(&etat, "A", false).contains(&"clinique Minuit Cobalt".to_string()));
        // … ni armurerie
        assert!(noms_des_lieux(&etat, "B", false).contains(&"armurerie Orchidée noire".to_string()));
        let d = noms_des_lieux(&etat, "D", false);
        assert!(
            d.contains(&"clinique Sept Lunes".to_string())
                && d.contains(&"armurerie Cuivre et Verre".to_string())
        );
        for vendu in vendu_par_district(&etat) {
            assert!(MINIMUM_PAR_DISTRICT.iter().all(|b| vendu.contains(*b)));
        }
    }

    #[test]
    fn un_district_domine_a_son_quartier_general() {
        let etat = une_carte();
        let qg = du_quartier(&etat, Some("B"), false)
            .into_iter()
            .find(|l| l.type_lieu == QG)
            .unwrap();
        assert_eq!(qg.nom, "quartier général de Rats");
        assert_eq!(qg.tenancier.nom, "Nour");
        assert_eq!(
            (qg.tenancier.role.as_str(), qg.tenancier.menace.as_str()),
            ("chef", FORTE)
        );
        assert!(
            !du_quartier(&etat, Some("A"), false)
                .iter()
                .any(|l| l.type_lieu == QG)
        );
    }

    #[test]
    fn un_tenancier_a_un_nom_un_role_une_menace_et_deux_traits() {
        let etat = une_carte();
        let t = du_quartier(&etat, Some("A"), false).remove(0).tenancier;
        assert_eq!(
            t,
            Tenancier {
                nom: "Haruto Sato".into(),
                sexe: "homme".into(),
                role: "commerçant".into(),
                menace: "faible".into(),
                caractere: "méfiant".into(),
                signe: "un œil cybernétique qui ne cligne pas".into(),
            }
        );
        let tous: Vec<String> = etat
            .quartiers
            .keys()
            .flat_map(|q| du_quartier(&etat, Some(q), true))
            .map(|l| l.tenancier.nom)
            .collect();
        assert_eq!(tous.iter().collect::<BTreeSet<_>>().len(), tous.len()); // jamais deux fois le même nom
    }

    #[test]
    fn la_menace_d_un_tenancier_reste_dans_les_bornes_de_son_role() {
        let tirer = |de: u32, role: &str| menace(&mut Des::truques(&[de]), "Cyberpunk", role);
        assert_eq!(tirer(6, "commerçant"), FAIBLE); // un commerçant reste faible
        assert_eq!(tirer(6, "fixer"), FORTE);
        assert_eq!(tirer(4, "technicien"), MOYENNE);
        assert_eq!(tirer(1, "chef"), FORTE); // un chef est au moins fort
    }

    #[test]
    fn l_attitude_suit_la_reputation_chez_le_maitre_du_quartier() {
        let mut etat = une_carte();
        assert_eq!(attitude(&etat, None), "neutre");
        changer_reputation(&mut etat, "Helix", Reputation::Ami);
        assert_eq!(attitude(&etat, None), "amical");
        assert_eq!(attitude(&etat, Some("A")), "neutre");
        changer_reputation(&mut etat, "Helix", Reputation::Hostile);
        assert_eq!(decrire(&etat)[0].attitude, "hostile");
    }

    #[test]
    fn le_lieu_le_plus_proche() {
        let etat = carte_ici(&[], "C");
        assert_eq!(exiger(&etat, MATERIEL).unwrap().as_deref(), Some("marché Kabuki"));
        assert_eq!(
            plus_proche(&etat, ARMES),
            Some(("armurerie Orchidée noire".into(), "B".into()))
        );
        assert_eq!(
            plus_proche(&etat, SOINS),
            Some(("clinique Sept Lunes".into(), "D".into()))
        );
        let refus = exiger(&etat, ARMES).unwrap_err();
        assert!(
            refus
                .0
                .contains("une armurerie. Le plus proche : armurerie Orchidée noire, à B"),
            "{refus}"
        );
        assert_eq!(
            refus.0,
            "Il n'y a pas d'endroit pour cela à C : il faut une armurerie. Le plus proche : armurerie Orchidée \
             noire, à B."
        );
        // aucun poseur d'implants connu sur la carte : rien n'est exigé
        assert_eq!(exiger(&etat, IMPLANTS), Ok(None));
    }

    #[test]
    fn un_lieu_cache_ne_sert_que_trouve() {
        let mut etat = carte_ici(&[], "C");
        let mut l = lire(&etat).unwrap();
        for lieu in l.par_quartier.get_mut("C").unwrap() {
            if lieu.cache {
                lieu.vend = vec![SOINS.to_string()];
            }
        }
        ecrire(&mut etat, &l);
        assert_eq!(
            plus_proche(&etat, SOINS),
            Some(("clinique Sept Lunes".into(), "D".into()))
        );
        let trouve = reveler(&mut etat).unwrap();
        assert_eq!(trouve.nom, "planque Dernière Dose");
        assert_eq!(reveler(&mut etat), None);
        assert_eq!(
            exiger(&etat, SOINS).unwrap().as_deref(),
            Some("planque Dernière Dose")
        );
    }

    #[test]
    fn la_carte_montre_les_lieux_connus() {
        let mut etat = une_carte();
        let lignes = carte(&etat);
        assert_eq!(lignes[0], "Les lieux que tu connais :");
        assert_eq!(lignes.len(), 2);
        assert!(lignes[1].starts_with("  D : bar Dragon pâle"));
        visiter(&mut etat, "A");
        visiter(&mut etat, "A");
        assert_eq!(carte(&etat).len(), 3);
        assert_eq!(lire(&etat).unwrap().connus, ["D", "A"]);
    }

    #[test]
    fn un_lieu_se_trouve_par_son_nom_dans_le_quartier() {
        let etat = carte_ici(&[], "C");
        assert_eq!(lieu(&etat, "club Silicium").unwrap().tenancier.role, "commerçant");
        // lieux.lieu(etat, "planque Dernière Dose") du Python : un lieu caché pas trouvé n'est pas là
        assert_eq!(
            lieu(&etat, "planque Dernière Dose").unwrap_err().0,
            "Pas de lieu « planque Dernière Dose » ici. Lieux du quartier : [\"bar Pluie d'or\", 'club Silicium', \
             'marché Kabuki']."
        );
    }

    #[test]
    fn une_mission_se_passe_dans_un_lieu_qui_n_est_pas_cache() {
        let etat = une_carte();
        let tous = noms_des_lieux(&etat, "C", true);
        assert_eq!(tous.len(), 4); // trois lieux et la planque cachée
        assert_eq!(
            endroit(&etat, &mut Des::truques(&[3]), "C").as_deref(),
            Some("marché Kabuki")
        );
        assert_eq!(endroit(&etat, &mut Des::truques(&[]), "Z"), None);
    }

    #[test]
    fn ce_que_le_mj_lit_des_lieux() {
        let etat = carte_ici(&[], "B");
        // json.dumps(lieux.decrire(etat)[-1]) et [0] du Python : le quartier général, sans traits ni commerce
        let vues = decrire(&etat);
        assert_eq!(
            serde_json::to_string(vues.last().unwrap()).unwrap(),
            r#"{"lieu":"quartier général de Rats","tenancier":"Nour","role":"chef","attitude":"neutre"}"#
        );
        assert_eq!(serde_json::to_string(&vues[0]).unwrap(), VUE_B_0);
    }

    // Les valeurs attendues viennent du moteur Python de la 0.3, avec les mêmes graines :
    //   etat = petit(); noms.installer(etat, "Cyberpunk", "Osaka"); pnj.installer(etat, "Cyberpunk")
    //   lieux.installer(etat, Des(graine), "Cyberpunk") ; json.dumps(etat["lieux"]), et etat["noms"]["pris"].

    fn carte_tiree(graine: i128) -> (Monde, Des) {
        let mut etat = petit();
        noms::installer(&mut etat, "Cyberpunk", "Osaka");
        pnj::installer(&mut etat, "Cyberpunk");
        let mut des = Des::avec_graine(graine);
        installer(&mut etat, &mut des, "Cyberpunk").unwrap();
        (etat, des)
    }

    fn resume(etat: &Monde) -> Vec<String> {
        etat.quartiers
            .keys()
            .map(|q| {
                let lieux: Vec<String> = du_quartier(etat, Some(q), true)
                    .into_iter()
                    .map(|l| format!("{} ({}, {})", l.nom, l.tenancier.nom, l.tenancier.menace))
                    .collect();
                format!("{q} : {}", lieux.join(" ; "))
            })
            .collect()
    }

    /// L'empreinte SHA-256 du JSON compact (`json.dumps(…, ensure_ascii=False, separators=(",", ":"))` en Python).
    fn empreinte(valeur: &serde_json::Value) -> String {
        use sha2::{Digest, Sha256};
        let texte = serde_json::to_string(valeur).unwrap();
        Sha256::digest(texte.as_bytes())
            .iter()
            .map(|o| format!("{o:02x}"))
            .collect()
    }

    #[test]
    fn la_graine_7_tire_les_memes_lieux_que_python() {
        let (etat, mut des) = carte_tiree(7);
        assert_eq!(resume(&etat), RESUME_7);
        // le JSON entier, octet pour octet : types, ce qu'on y vend, lieux cachés, sexes et traits des tenanciers
        assert_eq!(
            empreinte(etat.autres.get("lieux").unwrap()),
            "2e25647a81ab8588d91826f93fa64f67a701a2d4b97f66874ba6d4f29ed0dfed"
        );
        assert_eq!(des.d100(), 4); // le dé suivant : les deux moteurs en sont au même point
    }

    #[test]
    fn la_graine_123_tire_les_memes_lieux_que_python() {
        let (etat, mut des) = carte_tiree(123);
        assert_eq!(resume(&etat), RESUME_123);
        assert_eq!(
            empreinte(etat.autres.get("lieux").unwrap()),
            "44cf0afa301d0d6b885a6c1fe851efc70dbfb810a8a8ff0962afaee8c217f0a8"
        );
        assert_eq!(
            serde_json::to_string(&lire(&etat).unwrap().connus).unwrap(),
            r#"["D"]"#
        );
        assert_eq!(noms::lire(&etat).unwrap().pris, PRIS_123);
        assert_eq!(des.d100(), 18);
    }

    const VUE_B_0: &str = r#"{"lieu":"bar Néon bleu","tenancier":"Haruto Tanaka","role":"commerçant","attitude":"neutre","caractere":"méfiant","signe":"un œil cybernétique qui ne cligne pas","on_y_trouve":["boire"]}"#;

    const RESUME_7: [&str; 4] = [
        "A : clinique Phare éteint (Ryota Tanaka, faible) ; station Statique (Daichi Okabe, faible) ; club Aube \
         chimique (Tomoe Tanaka, faible) ; commissariat Chrome et Soie (Naomi Suzuki, moyenne) ; armurerie Écran \
         mort (Tetsuo Kimura, faible) ; tripot clandestin Point mort (Emi Takahashi, faible)",
        "B : clinique Verre pilé (César Navarro, forte) ; tripot Angle mort (Ji-ho Song, forte) ; bar Sous-sol 3 \
         (Rémi Fontaine, faible) ; hôtel Circuit fermé (Sakura Nakamura, faible) ; quartier général de Rats (Nour, \
         forte) ; tripot clandestin Marée basse (Haruto Kimura, faible)",
        "C : station Tension nominale (Yoko Takahashi, faible) ; marché Grand Bleu (Nanami Okabe, faible) ; tripot \
         Carpe koï (Ae-ri Hwang, moyenne) ; club Bonsaï d'acier (Aoi Kato, faible) ; garage Terminus (Seo-yeon \
         Kwon, faible)",
        "D : station Néon bleu (Riku Nakamura, faible) ; club Fil rouge (Ai-ling Wu, faible) ; charcudoc Bout du \
         quai (Fang Chen, faible) ; armurerie Lotus blanc (Zhen Sun, faible) ; marché Onde courte (Rémi Delmas, \
         faible) ; quartier général de Helix (Vera, forte)",
    ];

    const RESUME_123: [&str; 4] = [
        "A : entrepôt Neuvième Vague (Rin Suzuki, moyenne) ; charcudoc Ombre portée (Riku Yoshida, moyenne) ; \
         marché Lotus blanc (Yoko Sasaki, faible) ; clinique sans licence Mille Soleils (Esteban Martínez, faible)",
        "B : squat Kabuki (Riku Watanabe, faible) ; hôtel Bout du quai (Manon Faure, faible) ; armurerie Grand Bleu \
         (Izumi Hayashi, faible) ; entrepôt Signal faible (Hyo-rin Lee, forte) ; tripot Zone grise (Chiyo Yoshida, \
         moyenne) ; quartier général de Rats (Nour, forte) ; tripot clandestin Tension nominale (Reiko Takahashi, \
         faible)",
        "C : squat Hirondelle (Emi Kimura, faible) ; station Fumée bleue (Zhen He, faible) ; atelier Fleur de sel \
         (Walid Saïdi, faible) ; garage Point mort (Yui Watanabe, moyenne) ; clinique Dixième Étage (Ting Wang, \
         faible) ; planque Phare éteint (Goro Yoshida, faible)",
        "D : commissariat Marée basse (Noboru Sato, moyenne) ; entrepôt Court-Circuit (Chiyo Kobayashi, moyenne) ; \
         charcudoc Statique (Sakura Okabe, faible) ; temple Dernière Dose (Kazuki Sasaki, faible) ; squat Circuit \
         fermé (Soo-ah Song, faible) ; bar Nuit blanche (Gustavo Espinoza, faible) ; armurerie Zéro Absolu (Hélène \
         Faure, faible) ; marché Encre noire (Soraya Tahiri, faible) ; quartier général de Helix (Vera, forte)",
    ];

    const PRIS_123: [&str; 27] = [
        "Nour",
        "Rin",
        "Vera",
        "Rin Suzuki",
        "Riku Yoshida",
        "Yoko Sasaki",
        "Riku Watanabe",
        "Manon Faure",
        "Izumi Hayashi",
        "Hyo-rin Lee",
        "Chiyo Yoshida",
        "Emi Kimura",
        "Zhen He",
        "Walid Saïdi",
        "Yui Watanabe",
        "Ting Wang",
        "Noboru Sato",
        "Chiyo Kobayashi",
        "Sakura Okabe",
        "Kazuki Sasaki",
        "Soo-ah Song",
        "Gustavo Espinoza",
        "Hélène Faure",
        "Soraya Tahiri",
        "Esteban Martínez",
        "Reiko Takahashi",
        "Goro Yoshida",
    ];
}
