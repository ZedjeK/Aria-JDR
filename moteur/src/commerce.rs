//! Acheter, vendre, payer (REGLES.md 13.3, 13.6, 13.7 et 13.10).
//!
//! Le MJ ne manie jamais un nombre : il nomme un article, un service ou un palier, et le moteur vérifie, calcule,
//! débite, crédite ou refuse.
//!
//! L'inventaire emprunte la fiche du personnage : les fonctions qui touchent aux deux (acheter, vendre, livrer les
//! commandes) passent par l'inventaire pour changer l'argent. Ce que l'univers met en vente arrive par
//! [`Assortiment`].

use std::collections::HashSet;

use serde::Serialize;
use serde_json::Value;
use thiserror::Error;

use crate::des::Des;
use crate::economie::{self, Assortiment, COURANT, MILITAIRE, Marchandise, RESTREINT, decaler};
use crate::equipement::Arme;
use crate::hasard::Hasard;
use crate::implants::Implant;
use crate::inventaire::{self as inv, Famille, Inventaire, InventaireImpossible};
use crate::personnage::{Dict, Personnage};
use crate::resolution::{Degre, Difficulte, Resultat, tester};

pub const BOITE: &str = "Boîte de cartouches";
pub const CHARGEUR: &str = "Chargeur";
pub const NEUF: &str = "neuf";
pub const OCCASION: &str = "occasion";
pub const MARQUE: &str = "marque";
pub const MARCHE_NOIR: &str = "marché noir";
/// Chez un receleur : deux paliers sous la valeur.
pub const REVENTE: i32 = -2;
/// Le prix d'une boîte de cartouches, par catégorie d'arme (50 pour les autres).
pub const PRIX_BOITE: [(&str, i64); 6] = [
    ("armes de poing", 20),
    ("armes intelligentes", 20),
    ("fusils", 50),
    ("fusils de précision", 100),
    ("armes lourdes", 200),
    ("armes de trait", 20),
];
pub const SERVICES: [(&str, i64); 7] = [
    ("un trajet en taxi", 20),
    ("un repas correct", 20),
    ("une consultation ou un soin", 100),
    ("une séance de thérapie", 200),
    ("soigner une blessure grave", 500),
    ("poser une modification", 100),
    ("une soirée de détente", 200),
];
pub const DETENTE: &str = "une soirée de détente";
/// Une information, un pot-de-vin : au choix du MJ.
pub const PALIERS_LIBRES: [i64; 6] = [50, 100, 200, 500, 1000, 2000];
pub const POSE_IMPLANT: [(&str, i64); 3] = [("standard", 500), ("avancée", 2000), ("militaire", 5000)];
pub const POSE_SANS_GAMME: i64 = 500;
/// Où l'on peut trouver du matériel restreint, et la difficulté d'y passer commande (aucune : nulle part).
pub const LIEUX: [(&str, Option<Difficulte>); 3] = [
    ("grande ville", Some(Difficulte::Normale)),
    ("petite ville", Some(Difficulte::Difficile)),
    ("village ou nature", None),
];
pub const ATTITUDES: [(&str, Difficulte); 3] = [
    ("amical", Difficulte::Facile),
    ("neutre", Difficulte::Normale),
    ("hostile", Difficulte::Difficile),
];
pub const PERSUASION: &str = "Persuasion";
pub const INTIMIDATION: &str = "Intimidation";
pub const OCCASIONS_PAR_BOUTIQUE: usize = 3;
pub const OBJETS_PAR_CONTACT: usize = 4;

// Les familles d'articles
pub const ARME: &str = "arme";
pub const ARMURE: &str = "armure";
pub const IMPLANT: &str = "implant";
pub const VEHICULE: &str = "véhicule";
pub const PORTAGE: &str = "portage";
pub const SAC: &str = "sac";
pub const OUTIL: &str = "outil";
pub const MUNITIONS: &str = "munitions";
pub const CHARGEUR_FAMILLE: &str = "chargeur";

/// Une transaction refusée : le message est renvoyé tel quel au MJ.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct CommerceImpossible(pub String);

fn impossible(message: impl Into<String>) -> CommerceImpossible {
    CommerceImpossible(message.into())
}

impl From<InventaireImpossible> for CommerceImpossible {
    fn from(e: InventaireImpossible) -> Self {
        CommerceImpossible(e.0)
    }
}

/// Le message de la 0.3 quand l'univers ne connaît pas une arme (`Univers.arme`).
fn arme_de<'u>(univers: &'u dyn Assortiment, nom: &str) -> Result<&'u Arme, CommerceImpossible> {
    univers
        .arme(nom)
        .ok_or_else(|| impossible(format!("Introuvable dans cet univers : arme « {nom} ».")))
}

/// La vérité d'une valeur JSON en Python : `null`, `false`, `0`, `""`, `[]` et `{}` sont faux.
pub(crate) fn vrai(valeur: Option<&Value>) -> bool {
    match valeur {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// Ce qui se vend : son nom, sa famille, son prix, sa disponibilité ; pour une boîte ou un chargeur, l'arme
/// concernée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Article {
    pub nom: String,
    /// Arme, armure, implant, véhicule, portage, sac, outil, munitions, chargeur.
    pub famille: &'static str,
    pub prix: i64,
    pub disponibilite: &'static str,
    pub arme: Option<String>,
}

impl Article {
    fn nouveau(nom: &str, famille: &'static str, prix: i64) -> Self {
        Self {
            nom: nom.to_string(),
            famille,
            prix,
            disponibilite: COURANT,
            arme: None,
        }
    }
}

/// Le prix d'une boîte de cartouches pour cette arme.
pub fn prix_boite(arme: &Arme) -> i64 {
    PRIX_BOITE
        .iter()
        .find(|(c, _)| *c == arme.categorie)
        .map_or(50, |(_, p)| *p)
}

/// Ce qui se vend sous ce nom dans l'univers. « Boîte de cartouches (Pistolet lourd) » et « Chargeur (Pistolet
/// lourd) » sont formés sur le nom de l'arme.
pub fn article(univers: &dyn Assortiment, nom: &str) -> Result<Article, CommerceImpossible> {
    for (prefixe, famille) in [(BOITE, MUNITIONS), (CHARGEUR, CHARGEUR_FAMILLE)] {
        let Some(dedans) = nom
            .strip_prefix(prefixe)
            .and_then(|reste| reste.strip_prefix(" ("))
            .and_then(|reste| reste.strip_suffix(')'))
        else {
            continue;
        };
        let Some(arme) = univers.arme(dedans) else {
            break;
        };
        if arme.munitions.is_none() || arme.usage_unique || arme.montee {
            break;
        }
        let prix = if famille == MUNITIONS {
            prix_boite(arme)
        } else {
            inv::PRIX_CHARGEUR
        };
        let disponibilite = if arme.categorie == "armes lourdes" {
            economie::disponibilite(Marchandise::Arme(arme), Some(univers))
        } else {
            COURANT
        };
        return Ok(Article {
            disponibilite,
            arme: Some(arme.nom.clone()),
            ..Article::nouveau(nom, famille, prix)
        });
    }
    let trouve = univers
        .arme(nom)
        .map(|o| (ARME, Marchandise::Arme(o)))
        .or_else(|| univers.armure(nom).map(|o| (ARMURE, Marchandise::Armure(o))))
        .or_else(|| univers.implant(nom).map(|o| (IMPLANT, Marchandise::Implant(o))))
        .or_else(|| {
            univers
                .vehicule(nom)
                .map(|o| (VEHICULE, Marchandise::Vehicule(o)))
        });
    if let Some((famille, objet)) = trouve {
        return Ok(Article {
            disponibilite: economie::disponibilite(objet, Some(univers)),
            ..Article::nouveau(nom, famille, economie::prix(objet, Some(univers)))
        });
    }
    if let Some(p) = inv::portage(nom) {
        return Ok(Article::nouveau(nom, PORTAGE, p.prix));
    }
    if let Some(s) = inv::sac(nom) {
        return Ok(Article::nouveau(nom, SAC, s.prix));
    }
    if let Some((_, prix)) = inv::OUTILS.iter().find(|(o, _)| *o == nom) {
        return Ok(Article::nouveau(nom, OUTIL, *prix));
    }
    Err(impossible(format!(
        "« {nom} » ne se vend pas dans {}.",
        univers.nom()
    )))
}

/// Les noms de tout ce qui peut s'acheter : pour la liste fermée de l'outil. Les boîtes et les chargeurs ne sont
/// proposés que pour les armes que le personnage possède.
pub fn catalogue(univers: &dyn Assortiment, inventaire: Option<&Inventaire>) -> Vec<String> {
    let mut noms: Vec<String> = univers
        .armes()
        .iter()
        .filter(|a| !a.montee)
        .map(|a| a.nom.clone())
        .chain(univers.armures().iter().map(|a| a.nom.clone()))
        .chain(univers.vehicules().iter().map(|v| v.nom.clone()))
        .collect();
    noms.extend(inv::PORTAGES.iter().map(|p| p.nom.to_string()));
    noms.extend(inv::SACS.iter().map(|s| s.nom.to_string()));
    noms.extend(inv::OUTILS.iter().map(|(o, _)| o.to_string()));
    for arme in inventaire.map(Inventaire::armes).unwrap_or_default() {
        if arme.munitions.is_some() && !arme.usage_unique {
            noms.push(format!("{BOITE} ({})", arme.nom));
            noms.push(format!("{CHARGEUR} ({})", arme.nom));
        }
    }
    noms
}

// --- Le marchandage (13.10) -----------------------------------------------------------------------------

/// Un marchandage : le test, et la compétence qui l'a mené.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marchandage {
    pub test: Resultat,
    pub competence: String,
}

impl Marchandage {
    pub fn degre(&self) -> Degre {
        self.test.degre
    }

    /// Une maladresse : le vendeur refuse.
    pub fn refus(&self) -> bool {
        self.degre() == Degre::Maladresse
    }

    /// Une réussite : un geste du vendeur.
    pub fn geste(&self) -> bool {
        self.degre() >= Degre::Complication
    }

    pub fn critique(&self) -> bool {
        self.degre() == Degre::Critique
    }

    /// Par la menace, le PNJ en veut au personnage, réussite ou non.
    pub fn attitude_baisse(&self) -> bool {
        self.competence == INTIMIDATION
    }
}

/// La difficulté de marchander avec un PNJ de cette attitude.
pub fn difficulte_d_attitude(attitude: &str) -> Option<Difficulte> {
    ATTITUDES.iter().find(|(a, _)| *a == attitude).map(|(_, d)| *d)
}

/// Un test de Persuasion (ou d'Intimidation), une seule fois par transaction.
pub fn marchander(
    des: &mut Des,
    valeur: i32,
    attitude: &str,
    competence: &str,
) -> Result<Marchandage, CommerceImpossible> {
    let difficulte = difficulte_d_attitude(attitude)
        .ok_or_else(|| impossible(format!("Attitude inconnue : « {attitude} ».")))?;
    Ok(Marchandage {
        test: tester(des, valeur, difficulte, false, 0),
        competence: competence.to_string(),
    })
}

// --- Acheter (13.3 et 13.7) -----------------------------------------------------------------------------

/// Ce qu'un achat a donné.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Achat {
    pub article: Article,
    pub etat: String,
    pub prix: i64,
    pub argent: i64,
    pub geste: String,
    pub refuse: bool,
}

/// Les paliers qu'un état ajoute au prix.
fn crans_d_etat(etat: &str) -> Option<i32> {
    match etat {
        NEUF | MARQUE => Some(0),
        OCCASION => Some(-1),
        MARCHE_NOIR => Some(1),
        _ => None,
    }
}

/// Usé : un palier en dessous. De marque ou au marché noir : un palier au-dessus.
pub fn prix_de_vente(a: &Article, etat: &str) -> Result<i64, CommerceImpossible> {
    let crans = crans_d_etat(etat).ok_or_else(|| impossible(format!("État inconnu : « {etat} ».")))?;
    Ok(decaler(a.prix, crans))
}

/// Les catégories de prix (REGLES.md 14.7) de chaque famille d'article.
pub const CATEGORIES_DE_PRIX: [(&str, &str); 4] = [
    (ARME, "armes"),
    (ARMURE, "armures"),
    (MUNITIONS, "munitions"),
    (CHARGEUR_FAMILLE, "munitions"),
];
pub const SOINS: [&str; 3] = [
    "une consultation ou un soin",
    "une séance de thérapie",
    "soigner une blessure grave",
];

/// Achète un article et le range dans l'inventaire. Le matériel restreint ne s'achète qu'au marché noir (dans le
/// stock d'un contact, ou sur commande) ; le matériel militaire, jamais. `decalage` : les paliers que le lieu ou un
/// événement ajoutent ou retirent au prix.
pub fn acheter(
    inventaire: &mut Inventaire,
    univers: &dyn Assortiment,
    nom: &str,
    etat: &str,
    marchandage: Option<&Marchandage>,
    decalage: i32,
) -> Result<Achat, CommerceImpossible> {
    let a = article(univers, nom)?;
    if a.famille == IMPLANT || a.famille == VEHICULE {
        return Err(impossible(
            "Un implant s'achète avec sa pose (poser_implant) ; un véhicule ne s'achète pas encore par cet outil.",
        ));
    }
    if a.disponibilite == MILITAIRE {
        return Err(impossible(format!(
            "« {nom} » est du matériel militaire : il ne se vend nulle part. On le gagne (une récompense de \
             mission) ou on le trouve."
        )));
    }
    if a.disponibilite == RESTREINT && etat != MARCHE_NOIR {
        return Err(impossible(format!(
            "« {nom} » est du matériel restreint : il passe par un contact (voir_boutique au marché noir, ou \
             commander)."
        )));
    }
    if marchandage.is_some_and(Marchandage::refus) {
        return Ok(Achat {
            article: a,
            etat: etat.to_string(),
            prix: 0,
            argent: inventaire.personnage().argent,
            geste: String::new(),
            refuse: true,
        });
    }
    let mut cout = decaler(prix_de_vente(&a, etat)?, decalage);
    if marchandage.is_some_and(Marchandage::critique) {
        cout = decaler(cout, -1);
    }
    let argent = inventaire.personnage().argent;
    if argent < cout {
        return Err(impossible(format!(
            "Pas assez d'argent pour « {nom} » : {}, et il n'a que {}.",
            economie::montant(cout, univers.monnaie()),
            economie::montant(argent, univers.monnaie())
        )));
    }
    let mut geste = livrer(inventaire, univers, &a, etat)?;
    let du_vendeur = marchandage.is_some_and(Marchandage::geste);
    let boite = if du_vendeur && a.famille == ARME {
        univers
            .arme(nom)
            .filter(|arme| arme.munitions.is_some() && !arme.usage_unique)
    } else {
        None
    };
    if let Some(arme) = boite {
        inventaire.ajouter_cartouches(arme, inv::BOITE)?;
        geste = "une boîte de cartouches offerte".to_string();
    } else if du_vendeur {
        geste = "un geste du vendeur, à raconter (un conseil, un rabais sur la prochaine visite)".to_string();
    }
    let perso = inventaire.personnage_mut();
    perso.argent -= cout;
    Ok(Achat {
        article: a,
        etat: etat.to_string(),
        prix: cout,
        argent: perso.argent,
        geste,
        refuse: false,
    })
}

fn details(paires: &[(&str, Value)]) -> Dict {
    paires
        .iter()
        .map(|(cle, valeur)| (cle.to_string(), valeur.clone()))
        .collect()
}

/// Range l'article dans l'inventaire. Une arme est vendue chargée, avec son chargeur.
fn livrer(
    inventaire: &mut Inventaire,
    univers: &dyn Assortiment,
    a: &Article,
    etat: &str,
) -> Result<String, CommerceImpossible> {
    let mut qualite = Dict::new();
    if etat == OCCASION {
        qualite.insert("qualite".to_string(), Value::from("usé"));
    }
    match a.famille {
        ARME => {
            let arme = arme_de(univers, &a.nom)?;
            let charge = arme.chargeur().map_or(0, |c| c.capacite);
            let mut d = details(&[("charge", Value::from(charge))]);
            d.extend(qualite);
            inventaire.ajouter(&a.nom, Famille::Arme, None, d)?;
        }
        ARMURE => {
            inventaire.ajouter(&a.nom, Famille::Armure, None, qualite)?;
        }
        PORTAGE => {
            inventaire.ajouter(&a.nom, Famille::Portage, None, Dict::new())?;
        }
        SAC => {
            inventaire.ajouter(&a.nom, Famille::Sac, None, Dict::new())?;
        }
        OUTIL => {
            inventaire.ajouter(&a.nom, Famille::Outil, None, Dict::new())?;
        }
        MUNITIONS => {
            let arme = arme_de(univers, a.arme.as_deref().unwrap_or(""))?;
            inventaire.ajouter_cartouches(arme, inv::BOITE)?;
        }
        CHARGEUR_FAMILLE => {
            let arme = arme_de(univers, a.arme.as_deref().unwrap_or(""))?;
            inventaire.ajouter_chargeur(arme, Some(0), None)?;
        }
        _ => {}
    }
    Ok(String::new())
}

// --- Vendre (13.6) --------------------------------------------------------------------------------------

/// Ce qu'une vente a donné.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vente {
    pub nom: String,
    pub prix: i64,
    pub argent: i64,
    pub refuse: bool,
}

/// Ce qu'un receleur donne d'un objet de l'inventaire : deux paliers sous sa valeur (un de mieux si le
/// marchandage réussit).
pub fn prix_de_revente(
    univers: &dyn Assortiment,
    objet: &inv::Objet,
    marchandage: Option<&Marchandage>,
) -> Result<i64, CommerceImpossible> {
    let a = article(univers, &objet.nom)?;
    let use_ = objet.details.get("qualite").and_then(Value::as_str) == Some("usé");
    let valeur = if use_ { decaler(a.prix, -1) } else { a.prix };
    let crans = REVENTE + i32::from(marchandage.is_some_and(Marchandage::geste));
    Ok(decaler(valeur, crans))
}

/// Vend un objet de l'inventaire à un receleur, deux paliers sous sa valeur. Le matériel militaire, ou marqué, ne
/// se vend que par un contact.
pub fn vendre(
    inventaire: &mut Inventaire,
    univers: &dyn Assortiment,
    nom: &str,
    par_un_contact: bool,
    marchandage: Option<&Marchandage>,
) -> Result<Vente, CommerceImpossible> {
    let objet = inventaire.trouver(nom, None)?.clone();
    let refusee = |inventaire: &Inventaire| Vente {
        nom: nom.to_string(),
        prix: 0,
        argent: inventaire.personnage().argent,
        refuse: true,
    };
    if vrai(objet.details.get("valeur")) {
        // un objet de valeur trouvé en butin : il se revend à sa valeur
        if marchandage.is_some_and(Marchandage::refus) {
            return Ok(refusee(inventaire));
        }
        let valeur = objet.details.get("valeur").and_then(Value::as_i64).unwrap_or(0);
        inventaire.retirer(nom, None)?;
        let perso = inventaire.personnage_mut();
        perso.argent += valeur;
        return Ok(Vente {
            nom: nom.to_string(),
            prix: valeur,
            argent: perso.argent,
            refuse: false,
        });
    }
    if objet.famille == Famille::Objet {
        return Err(impossible(format!("« {nom} » n'a pas de valeur marchande.")));
    }
    if objet.portee() {
        return Err(impossible(format!(
            "« {nom} » est sur son dos : il faut d'abord l'enlever."
        )));
    }
    let a = article(univers, nom)?;
    if (a.disponibilite == MILITAIRE || vrai(objet.details.get("marque"))) && !par_un_contact {
        return Err(impossible(format!(
            "« {nom} » ne se vend pas au premier venu : il faut un contact."
        )));
    }
    if marchandage.is_some_and(Marchandage::refus) {
        return Ok(refusee(inventaire));
    }
    let gain = prix_de_revente(univers, &objet, marchandage)?;
    inventaire.retirer(nom, None)?;
    let perso = inventaire.personnage_mut();
    perso.argent += gain;
    Ok(Vente {
        nom: nom.to_string(),
        prix: gain,
        argent: perso.argent,
        refuse: false,
    })
}

// --- Payer un service (13.7) ----------------------------------------------------------------------------

/// Le prix d'un service de la liste.
pub fn prix_du_service(service: &str) -> Option<i64> {
    SERVICES.iter().find(|(s, _)| *s == service).map(|(_, p)| *p)
}

/// Débite une somme, qui doit être un palier. Renvoie ce qu'il reste.
pub fn payer(perso: &mut Personnage, somme: i64, monnaie: &str) -> Result<i64, CommerceImpossible> {
    if !economie::PALIERS.contains(&somme) {
        return Err(impossible(format!("{somme} n'est pas un palier de prix.")));
    }
    if perso.argent < somme {
        return Err(impossible(format!(
            "Pas assez d'argent : {} demandés, {} en poche.",
            economie::montant(somme, monnaie),
            economie::montant(perso.argent, monnaie)
        )));
    }
    perso.argent -= somme;
    Ok(perso.argent)
}

/// Une soirée, un plaisir, une offrande : 200 pour 1d6 de Santé mentale, une fois par semaine. Renvoie la Santé
/// mentale gagnée.
pub fn se_detendre(des: &mut Des, perso: &mut Personnage, jour: i64) -> Result<i32, CommerceImpossible> {
    if perso.derniere_detente != 0 && jour - perso.derniere_detente < economie::SEMAINE {
        return Err(impossible(format!(
            "{} s'est déjà détendu cette semaine (jour {}).",
            perso.nom, perso.derniere_detente
        )));
    }
    payer(perso, prix_du_service(DETENTE).unwrap_or(200), "")?;
    perso.derniere_detente = jour;
    let avant = perso.sm;
    let gain = des.lancer(6) as i32; // 1d6
    perso.sm = perso.sm_max().min(perso.sm + gain);
    Ok(perso.sm - avant)
}

/// La pose d'un implant, en plus de son prix. Une clinique clandestine : un palier de moins.
pub fn prix_de_pose(implant: &Implant, clandestine: bool) -> i64 {
    let pose = match implant.gamme.as_deref() {
        Some(gamme) if implant.cout() != 0 => POSE_IMPLANT
            .iter()
            .find(|(g, _)| *g == gamme)
            .map_or(POSE_SANS_GAMME, |(_, p)| *p),
        _ => POSE_SANS_GAMME,
    };
    if clandestine { decaler(pose, -1) } else { pose }
}

// --- Commander un objet restreint (13.3) ----------------------------------------------------------------

/// Ce qu'une commande a donné.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commande {
    pub test: Resultat,
    pub passee: bool,
    pub prix: i64,
    /// Le jour où l'objet arrive.
    pub jour: i64,
}

/// La difficulté de trouver un contact dans ce lieu : `Some(None)` là où personne ne peut fournir, `None` pour
/// un lieu inconnu.
pub fn difficulte_du_lieu(lieu: &str) -> Option<Option<Difficulte>> {
    LIEUX.iter().find(|(l, _)| *l == lieu).map(|(_, d)| *d)
}

/// Passe par un contact pour un objet restreint : un test, un délai de 1 à 3 jours, un palier au-dessus. La somme
/// est payée à la commande ; l'objet arrive tout seul le jour dit.
pub fn commander(
    des: &mut Des,
    perso: &mut Personnage,
    univers: &dyn Assortiment,
    nom: &str,
    valeur: i32,
    lieu: &str,
    jour: i64,
) -> Result<Commande, CommerceImpossible> {
    let a = article(univers, nom)?;
    if a.disponibilite == MILITAIRE {
        return Err(impossible(format!(
            "« {nom} » est du matériel militaire : aucun contact ne peut le fournir."
        )));
    }
    if a.disponibilite != RESTREINT {
        return Err(impossible(format!(
            "« {nom} » est en vente libre : il s'achète en boutique."
        )));
    }
    let difficulte = difficulte_du_lieu(lieu)
        .ok_or_else(|| impossible(format!("Lieu inconnu : « {lieu} ».")))?
        .ok_or_else(|| {
            impossible("Ici, personne ne peut fournir du matériel restreint : il faut une ville.")
        })?;
    let cout = prix_de_vente(&a, MARCHE_NOIR)?;
    if perso.argent < cout {
        return Err(impossible(format!(
            "Pas assez d'argent pour commander « {nom} » : {}.",
            economie::montant(cout, univers.monnaie())
        )));
    }
    let test = tester(des, valeur, difficulte, false, 0);
    if test.degre < Degre::Complication {
        return Ok(Commande {
            test,
            passee: false,
            prix: 0,
            jour: 0,
        });
    }
    let arrivee = jour + i64::from(des.lancer(3));
    perso.argent -= cout;
    perso.commandes.push(details(&[
        ("objet", Value::from(nom)),
        ("prix", Value::from(cout)),
        ("jour", Value::from(arrivee)),
    ]));
    Ok(Commande {
        test,
        passee: true,
        prix: cout,
        jour: arrivee,
    })
}

/// Les commandes arrivées : elles entrent dans l'inventaire (au risque de la surcharge). Renvoie leurs noms.
pub fn livrer_les_commandes(
    inventaire: &mut Inventaire,
    univers: &dyn Assortiment,
    jour: i64,
) -> Result<Vec<String>, CommerceImpossible> {
    let arrivees: Vec<Dict> = inventaire
        .personnage()
        .commandes
        .iter()
        .filter(|c| economie::nombre(c, "jour") <= jour)
        .cloned()
        .collect();
    let mut noms = Vec::with_capacity(arrivees.len());
    for commande in arrivees {
        let nom = economie::texte(&commande, "objet");
        let a = article(univers, &nom)?;
        livrer(inventaire, univers, &a, MARCHE_NOIR)?;
        let commandes = &mut inventaire.personnage_mut().commandes;
        if let Some(i) = commandes.iter().position(|c| *c == commande) {
            commandes.remove(i);
        }
        noms.push(nom);
    }
    Ok(noms)
}

// --- Le stock d'une boutique (13.7) ---------------------------------------------------------------------

/// Une ligne du stock d'un vendeur : `{"objet", "etat", "prix"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LigneDeStock {
    pub objet: String,
    pub etat: String,
    pub prix: i64,
}

/// `random.sample` de Python 3.11 : `k` éléments distincts, tirés dans l'ordre.
pub(crate) fn echantillon<T: Clone>(hasard: &mut Hasard, population: &[T], k: usize) -> Vec<T> {
    let n = population.len();
    let k = k.min(n);
    let mut taille_d_ensemble = 21;
    if k > 5 {
        let exposant = (((k * 3) as f64).ln() / 4f64.ln()).ceil() as u32;
        taille_d_ensemble += 4usize.pow(exposant);
    }
    let mut resultat = Vec::with_capacity(k);
    if n <= taille_d_ensemble {
        let mut reserve = population.to_vec();
        for i in 0..k {
            let j = hasard.en_dessous((n - i) as u64) as usize;
            // l'élément pris laisse sa place au dernier de la réserve, comme dans CPython
            if j < reserve.len() {
                resultat.push(reserve.swap_remove(j));
            }
        }
    } else {
        let mut pris = HashSet::new();
        for _ in 0..k {
            let mut j = hasard.en_dessous(n as u64) as usize;
            while pris.contains(&j) {
                j = hasard.en_dessous(n as u64) as usize;
            }
            pris.insert(j);
            if let Some(o) = population.get(j) {
                resultat.push(o.clone());
            }
        }
    }
    resultat
}

/// Ce qu'un vendeur a cette semaine, en plus du matériel courant : 3 occasions (usées ou de marque) pour une
/// boutique, 4 objets restreints pour un contact du marché noir. Le tirage ne dépend que de l'univers, du vendeur
/// et de la semaine : il se renouvelle tous les 7 jours, et reste le même d'ici là.
pub fn stock(
    univers: &dyn Assortiment,
    vendeur: &str,
    jour: i64,
    marche_noir: bool,
) -> Result<Vec<LigneDeStock>, CommerceImpossible> {
    let semaine = (jour - 1).div_euclid(economie::SEMAINE);
    let booleen = if marche_noir { "True" } else { "False" };
    let mut hasard = Hasard::avec_texte(&format!("{}|{vendeur}|{semaine}|{booleen}", univers.nom()));
    let vendables: Vec<Marchandise> = univers
        .armes()
        .iter()
        .filter(|a| !a.montee)
        .map(Marchandise::Arme)
        .chain(univers.armures().iter().map(Marchandise::Armure))
        .collect();
    let voulue = if marche_noir { RESTREINT } else { COURANT };
    let possibles: Vec<Marchandise> = vendables
        .into_iter()
        .filter(|o| economie::disponibilite(*o, Some(univers)) == voulue)
        .collect();
    let combien = if marche_noir {
        OBJETS_PAR_CONTACT
    } else {
        OCCASIONS_PAR_BOUTIQUE
    };
    let mut lignes = Vec::new();
    for o in echantillon(&mut hasard, &possibles, combien) {
        let etat = if marche_noir {
            MARCHE_NOIR
        } else if o.de_marque() {
            MARQUE
        } else {
            OCCASION
        };
        let prix = prix_de_vente(&article(univers, o.nom())?, etat)?;
        lignes.push(LigneDeStock {
            objet: o.nom().to_string(),
            etat: etat.to_string(),
            prix,
        });
    }
    Ok(lignes)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::economie::tests::{cyberpunk, empreinte, personnage};
    use crate::inventaire::equipement_de_depart;
    use crate::personnage::Caracteristique;

    /// Yuki, la Solo des tests Python (Force 60), avec cet argent.
    pub(crate) fn yuki(argent: i64) -> Personnage {
        let mut p = personnage("Solo", "établi");
        p.caracteristiques.insert(Caracteristique::Force, 60);
        p.argent = argent;
        p
    }

    /// Son inventaire de départ, comme `session(u)` dans les tests Python : le pistolet lourd, le gilet
    /// balistique et les deux objets de son métier.
    pub(crate) fn depart(p: &mut Personnage) -> Inventaire<'_> {
        let objets = [
            "chargeurs de rechange".to_string(),
            "lunettes de vision nocturne".to_string(),
        ];
        equipement_de_depart(
            p,
            cyberpunk(),
            Some("Pistolet lourd"),
            Some("Gilet balistique"),
            &objets,
        )
        .unwrap()
    }

    fn vrac(i: &Inventaire) -> i64 {
        i.vrac().values().sum()
    }

    #[test]
    fn les_articles() {
        let u = cyberpunk();
        assert_eq!(article(u, "Katana").unwrap().prix, 200);
        assert_eq!(article(u, "Gilet tactique lourd").unwrap().prix, 500);
        let boite = article(u, "Boîte de cartouches (Pistolet lourd)").unwrap();
        assert_eq!(
            (boite.famille, boite.prix, boite.arme.as_deref()),
            (MUNITIONS, 20, Some("Pistolet lourd"))
        );
        assert_eq!(
            article(u, "Boîte de cartouches (Fusil d'assaut)").unwrap().prix,
            50
        );
        assert_eq!(article(u, "Chargeur (Pistolet lourd)").unwrap().prix, 50);
        assert_eq!(article(u, inv::GARNISSEUR).unwrap().prix, 100);
        for nom in [
            "Sabre laser",
            "Boîte de cartouches (Katana)",
            "Chargeur (Sabre laser)",
        ] {
            assert!(article(u, nom).is_err(), "{nom}");
        }
        assert_eq!(
            article(u, "Sabre laser").unwrap_err().0,
            "« Sabre laser » ne se vend pas dans Néo-Tokyo 2087."
        );
    }

    #[test]
    fn les_boites_et_les_chargeurs_ne_valent_que_pour_ses_armes() {
        let u = cyberpunk();
        let sans = catalogue(u, None);
        assert!(sans.contains(&"Katana".to_string()) && !sans.iter().any(|n| n.starts_with(BOITE)));
        assert!(!sans.contains(&"Minigun".to_string())); // une arme montée ne se vend pas
        let mut p = yuki(0);
        let i = depart(&mut p);
        let avec = catalogue(u, Some(&i));
        assert!(avec.contains(&"Boîte de cartouches (Pistolet lourd)".to_string()));
        assert!(avec.contains(&"Chargeur (Pistolet lourd)".to_string()));
        assert!(!avec.contains(&"Boîte de cartouches (Katana)".to_string()));
    }

    #[test]
    fn acheter_du_materiel_courant() {
        let u = cyberpunk();
        let mut p = yuki(1000);
        let mut i = depart(&mut p);
        let r = acheter(&mut i, u, "Katana", NEUF, None, 0).unwrap();
        assert!(!r.refuse && r.prix == 200 && r.argent == 800 && i.a("Katana", Some(Famille::Arme)));
        let r = acheter(&mut i, u, "Boîte de cartouches (Pistolet lourd)", NEUF, None, 0).unwrap();
        assert_eq!(r.argent, 780);
        assert_eq!(vrac(&i), 40);
        assert_eq!(
            acheter(&mut i, u, "Chargeur (Pistolet lourd)", NEUF, None, 0)
                .unwrap()
                .argent,
            730
        );
        let cartouches: Vec<i64> = i.chargeurs().iter().map(|c| c.cartouches).collect();
        assert_eq!(cartouches, [8, 0]); // un chargeur se vend vide
        acheter(&mut i, u, "Gilet tactique moyen", NEUF, None, 0).unwrap();
        acheter(&mut i, u, inv::GARNISSEUR, NEUF, None, 0).unwrap();
        assert!(i.a("Gilet tactique moyen", Some(Famille::Portage)));
        assert!(i.a(inv::GARNISSEUR, Some(Famille::Outil)));
        assert_eq!(i.personnage().argent, 430);
        let refus = acheter(&mut i, u, "Pistolet lourd", NEUF, None, 0).unwrap_err();
        assert_eq!(
            refus.0,
            "Pas assez d'argent pour « Pistolet lourd » : 1 000 crédits, et il n'a que 430 crédits."
        );
        assert_eq!(i.personnage().argent, 430); // rien n'est débité quand l'achat échoue
        // un événement qui fait monter les prix d'un palier
        assert_eq!(acheter(&mut i, u, "Couteau", NEUF, None, 1).unwrap().prix, 100);
    }

    #[test]
    fn le_restreint_et_le_militaire_ne_sont_pas_en_boutique() {
        let u = cyberpunk();
        let mut p = yuki(10000);
        {
            let mut i = depart(&mut p);
            assert!(
                acheter(&mut i, u, "Fusil d'assaut", NEUF, None, 0)
                    .unwrap_err()
                    .0
                    .contains("restreint")
            );
            assert!(
                acheter(&mut i, u, "Lance-roquettes", NEUF, None, 0)
                    .unwrap_err()
                    .0
                    .contains("militaire")
            );
            assert!(
                acheter(&mut i, u, "Neuroport", NEUF, None, 0)
                    .unwrap_err()
                    .0
                    .contains("poser_implant")
            );
            assert!(acheter(&mut i, u, "Sabre laser", NEUF, None, 0).is_err());
            assert!(!i.a("Fusil d'assaut", None));
        }
        let mut des = Des::truques(&[]);
        let r = commander(&mut des, &mut p, u, "Lance-roquettes", 50, "grande ville", 1);
        assert!(r.unwrap_err().0.contains("militaire"));
        assert_eq!(p.argent, 10000);
    }

    /// Relevé avec le moteur Python de la 0.3 : l'empreinte des lignes « vendeur|jour|marché noir=objet/état/prix;… »
    /// de `commerce.stock(u, vendeur, jour, marche_noir)`, pour 4 vendeurs, 6 jours, en boutique et au marché noir.
    const STOCKS_DE_LA_0_3: &str = "687ada6da2a803f02d965d44b2bee90f342940378b6c07fab0314cf531fad713";

    fn ligne_de_stock(vendeur: &str, jour: i64, noir: bool) -> String {
        let lignes: Vec<String> = stock(cyberpunk(), vendeur, jour, noir)
            .unwrap()
            .iter()
            .map(|l| format!("{}/{}/{}", l.objet, l.etat, l.prix))
            .collect();
        let noir = if noir { "True" } else { "False" };
        format!("{vendeur}|{jour}|{noir}={}", lignes.join(";"))
    }

    #[test]
    fn le_stock_des_vendeurs_est_celui_de_la_0_3() {
        assert_eq!(
            ligne_de_stock("armurier_okabe", 1, false),
            "armurier_okabe|1|False=Kunai/occasion/10;Shuriken/occasion/10;Combinaison de motard/occasion/100"
        );
        assert_eq!(
            ligne_de_stock("armurier_okabe", 7, true),
            "armurier_okabe|7|True=Gilet balistique Militech/marché noir/10000;Grenade flash/marché noir/50;\
             Pistolet-mitrailleur/marché noir/2000;Fusil à pompe automatique/marché noir/2000"
        );
        let mut tout = Vec::new();
        for vendeur in ["armurier_okabe", "autre_boutique", "contact_ryo", "un_autre"] {
            for jour in [1, 3, 7, 8, 15, 100] {
                for noir in [false, true] {
                    tout.push(ligne_de_stock(vendeur, jour, noir));
                }
            }
        }
        assert_eq!(empreinte(&tout.join("\n")), STOCKS_DE_LA_0_3);
    }

    #[test]
    fn le_stock_d_un_vendeur_est_tire_et_dure_une_semaine() {
        let u = cyberpunk();
        let occasions = stock(u, "armurier_okabe", 3, false).unwrap();
        assert_eq!(occasions.len(), 3);
        assert_eq!(stock(u, "armurier_okabe", 7, false).unwrap(), occasions); // la même semaine
        assert_ne!(stock(u, "armurier_okabe", 8, false).unwrap(), occasions);
        assert_ne!(stock(u, "autre_boutique", 3, false).unwrap(), occasions);
        assert!(occasions.iter().all(|l| l.etat == OCCASION || l.etat == MARQUE));
        let noir = stock(u, "contact_ryo", 3, true).unwrap();
        assert!(noir.len() == 4 && noir.iter().all(|l| l.etat == MARCHE_NOIR));
        assert_eq!(
            serde_json::to_value(&noir[0]).unwrap(),
            serde_json::json!({"objet": noir[0].objet, "etat": "marché noir", "prix": noir[0].prix})
        );
        let mut p = yuki(50000);
        let mut i = depart(&mut p);
        let choisi = &noir[0];
        let r = acheter(&mut i, u, &choisi.objet, MARCHE_NOIR, None, 0).unwrap();
        assert_eq!(r.prix, choisi.prix);
        assert_eq!(r.prix, decaler(article(u, &choisi.objet).unwrap().prix, 1));
        if let Some(occasion) = occasions.iter().find(|l| l.etat == OCCASION) {
            let r = acheter(&mut i, u, &occasion.objet, OCCASION, None, 0).unwrap();
            assert_eq!(r.prix, decaler(article(u, &occasion.objet).unwrap().prix, -1));
            assert_eq!(
                i.trouver(&occasion.objet, None).unwrap().qualite().as_deref(),
                Some("usé")
            );
        }
    }

    #[test]
    fn vendre_a_un_receleur() {
        let u = cyberpunk();
        let mut p = yuki(0);
        let mut i = depart(&mut p);
        i.ajouter("Katana", Famille::Arme, None, Dict::new()).unwrap(); // vaut 200 : deux paliers en dessous, 50
        let v = vendre(&mut i, u, "Katana", false, None).unwrap();
        assert_eq!(
            (v.nom.as_str(), v.prix, v.argent, v.refuse),
            ("Katana", 50, 50, false)
        );
        let mut usee = Dict::new();
        usee.insert("qualite".to_string(), Value::from("usé"));
        i.ajouter("Katana", Famille::Arme, None, usee).unwrap(); // usé : 100, donc 20
        assert_eq!(vendre(&mut i, u, "Katana", false, None).unwrap().prix, 20);
        let objet = i.noms(Some(Famille::Objet))[0].to_string();
        assert!(
            vendre(&mut i, u, &objet, false, None)
                .unwrap_err()
                .0
                .contains("pas de valeur marchande")
        );
        assert!(
            vendre(&mut i, u, "Gilet balistique", false, None)
                .unwrap_err()
                .0
                .contains("sur son dos")
        );
        i.ajouter("Lance-roquettes", Famille::Arme, None, Dict::new())
            .unwrap();
        assert!(
            vendre(&mut i, u, "Lance-roquettes", false, None)
                .unwrap_err()
                .0
                .contains("contact")
        );
        assert_eq!(
            vendre(&mut i, u, "Lance-roquettes", true, None).unwrap().prix,
            5000
        );
        assert!(!i.a("Lance-roquettes", None));
        assert!(vendre(&mut i, u, "Katana", false, None).is_err()); // il n'en a plus
    }

    #[test]
    fn marchander_un_achat() {
        let u = cyberpunk();
        for (jet, achete, prix, geste) in [
            (1, true, 500, true),    // critique : un palier en dessous, et le geste
            (30, true, 1000, true),  // réussite : le geste du vendeur, une boîte offerte
            (90, true, 1000, false), // échec : le prix affiché
            (100, false, 0, false),  // maladresse : il refuse de vendre
        ] {
            let mut p = yuki(5000);
            p.competences.insert(PERSUASION.to_string(), 50);
            let mut des = Des::truques(&[jet]);
            let valeur = p.valeur(PERSUASION).unwrap();
            let m = marchander(&mut des, valeur, "neutre", PERSUASION).unwrap();
            let mut i = depart(&mut p);
            i.retirer("Pistolet lourd", None).unwrap();
            let r = acheter(&mut i, u, "Revolver lourd", NEUF, Some(&m), 0).unwrap();
            assert_eq!(
                (!r.refuse, r.prix, !r.geste.is_empty()),
                (achete, prix, geste),
                "jet {jet}"
            );
            assert_eq!(i.personnage().argent, 5000 - prix);
            if geste {
                assert_eq!(vrac(&i), 40); // la boîte de départ, et celle qu'il offre
                assert_eq!(r.geste, "une boîte de cartouches offerte");
            }
        }
    }

    #[test]
    fn marchander_une_revente_et_par_la_menace() {
        let u = cyberpunk();
        let mut p = yuki(0);
        p.competences.insert(PERSUASION.to_string(), 50);
        p.competences.insert(INTIMIDATION.to_string(), 50);
        let mut des = Des::truques(&[30, 45]);
        let persuasion = marchander(&mut des, 50, "neutre", PERSUASION).unwrap();
        let menace = marchander(&mut des, 50, "hostile", INTIMIDATION).unwrap();
        let mut i = depart(&mut p);
        i.ajouter("Katana", Famille::Arme, None, Dict::new()).unwrap();
        // un palier de mieux
        assert_eq!(
            vendre(&mut i, u, "Katana", false, Some(&persuasion))
                .unwrap()
                .prix,
            100
        );
        i.ajouter("Katana", Famille::Arme, None, Dict::new()).unwrap();
        // hostile : difficile, le test échoue ; et le PNJ lui en veut
        assert_eq!(
            vendre(&mut i, u, "Katana", false, Some(&menace)).unwrap().prix,
            50
        );
        assert!(menace.attitude_baisse() && !persuasion.attitude_baisse());
        let m = marchander(&mut Des::avec_graine(1), 50, "amical", PERSUASION).unwrap();
        assert!(!m.attitude_baisse());
        assert!(marchander(&mut Des::truques(&[]), 50, "furieux", PERSUASION).is_err());
    }

    #[test]
    fn payer_un_service() {
        let mut p = yuki(1000);
        assert_eq!(
            payer(&mut p, prix_du_service("un trajet en taxi").unwrap(), "").unwrap(),
            980
        );
        assert_eq!(
            payer(&mut p, prix_du_service("soigner une blessure grave").unwrap(), "").unwrap(),
            480
        );
        assert_eq!(
            payer(&mut p, 300, "").unwrap_err().0,
            "300 n'est pas un palier de prix."
        );
        assert_eq!(payer(&mut p, 200, "").unwrap(), 280);
        assert_eq!(
            payer(&mut p, 500, "crédits").unwrap_err().0,
            "Pas assez d'argent : 500 crédits demandés, 280 crédits en poche."
        );
        assert_eq!(p.argent, 280);
        assert!(PALIERS_LIBRES.iter().all(|s| economie::PALIERS.contains(s)));
    }

    #[test]
    fn se_detendre_une_fois_par_semaine() {
        let mut p = yuki(1000);
        p.sm -= 10;
        let avant = p.sm;
        assert_eq!(se_detendre(&mut Des::truques(&[4]), &mut p, 1).unwrap(), 4);
        assert!(p.sm == avant + 4 && p.argent == 800);
        let deja = se_detendre(&mut Des::truques(&[]), &mut p, 1).unwrap_err();
        assert_eq!(deja.0, "Yuki s'est déjà détendu cette semaine (jour 1).");
        se_detendre(&mut Des::truques(&[6]), &mut p, 8).unwrap();
        assert_eq!(p.argent, 600);
    }

    #[test]
    fn commander_un_objet_restreint() {
        let u = cyberpunk();
        let mut p = yuki(10000);
        p.competences.insert(PERSUASION.to_string(), 60);
        // le test réussit ; délai : 2 jours
        let r = commander(
            &mut Des::truques(&[30, 2]),
            &mut p,
            u,
            "Fusil d'assaut",
            60,
            "grande ville",
            1,
        )
        .unwrap();
        assert!(r.passee && r.prix == 5000 && r.jour == 3 && p.argent == 5000);
        assert_eq!(
            serde_json::to_string(&p.commandes).unwrap(),
            r#"[{"objet":"Fusil d'assaut","prix":5000,"jour":3}]"#
        );
        {
            let mut i = depart(&mut p);
            assert!(livrer_les_commandes(&mut i, u, 2).unwrap().is_empty());
            assert!(!i.a("Fusil d'assaut", None));
            assert_eq!(livrer_les_commandes(&mut i, u, 3).unwrap(), ["Fusil d'assaut"]);
            let fusil = i.trouver("Fusil d'assaut", None).unwrap();
            assert_eq!(fusil.details.get("charge"), Some(&Value::from(30))); // livré chargé
            assert!(i.personnage().commandes.is_empty());
        }
        let libre = commander(&mut Des::truques(&[]), &mut p, u, "Katana", 60, "grande ville", 3);
        assert!(libre.unwrap_err().0.contains("vente libre"));
        let loin = commander(
            &mut Des::truques(&[]),
            &mut p,
            u,
            "Fusil d'assaut",
            60,
            "village ou nature",
            3,
        );
        assert!(loin.unwrap_err().0.contains("il faut une ville"));
        let rate = commander(
            &mut Des::truques(&[95]),
            &mut p,
            u,
            "Fusil d'assaut",
            60,
            "petite ville",
            3,
        )
        .unwrap();
        assert!(!rate.passee && p.argent == 5000); // rien n'est payé si le contact ne trouve pas
    }

    #[test]
    fn la_pose_d_un_implant_se_paie() {
        let u = cyberpunk();
        let implant = |nom: &str| u.implants.iter().find(|i| i.nom == nom).unwrap();
        assert_eq!(prix_de_pose(implant("Neuroport"), false), 500); // 2 000 + 500 dans la 0.3
        assert_eq!(prix_de_pose(implant("Neuroport"), true), 200); // une clinique clandestine
        assert_eq!(prix_de_pose(implant("Sandevistan"), false), 5000);
        let esthetique = u
            .implants
            .iter()
            .find(|i| i.effet == crate::implants::ESTHETIQUE)
            .unwrap();
        assert_eq!(prix_de_pose(esthetique, false), POSE_SANS_GAMME);
    }
}
