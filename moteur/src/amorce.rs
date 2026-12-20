//! L'amorce d'une campagne : ce qui existe avant la première scène.
//!
//! Juste après la création du personnage (REGLES.md 5), le LLM écrit son passé, le lieu de départ, la situation
//! d'ouverture, les PNJ qu'il connaît déjà (dont celui de son lien) et les fils ouverts (dont un tiré de sa
//! motivation). Le code vérifie, puis range le tout dans la mémoire de la campagne : le MJ commence la première
//! scène en sachant d'où vient le personnage.
//!
//! L'amorce part d'un plan, en une phrase : l'idée du joueur, ou, quand il n'est pas inspiré, un plan tiré dans la
//! bibliothèque (`bibliotheque/amorces.json` : les plans de tous les genres, ceux du genre de l'univers) et corsé
//! par une complication tirée à part. Avec une trame (REGLES.md 14.10), le secret s'écrit en trois couches.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::OnceLock;

use indexmap::IndexMap;
use serde::Serialize;
use serde_json::{Value, json};
use thiserror::Error;

use crate::campagne::{blancs_resserres, ecrire_atomique, lire_texte};
use crate::commerce::vrai;
use crate::generateur::{arguments_de, interroger, texte_python};
use crate::hasard::Hasard;
use crate::llm::{Discuter, ErreurLLM};
use crate::memoire::{LONGUEURS, Memoire, MemoireRefusee, verifier_identifiant};
use crate::personnage::{Dict, Personnage};
use crate::ressources;
use crate::temps::Moment;
use crate::univers::Univers;

/// Les caractères de l'idée du joueur.
pub const PLAN_MAX: usize = 300;
pub const TEXTES: [(&str, usize); 4] = [("passe", 500), ("lieu", 400), ("situation", 400), ("secret", 160)];
/// Avec une trame : les deux premières couches du secret.
pub const COUCHES: [(&str, usize); 2] = [("soupcon", 160), ("coupable", 160)];
/// Le secret est un fil, que le MJ clôt quand le personnage le découvre.
pub const FIL_SECRET: &str = "secret_de_depart";
pub const NB_PNJ: (usize, usize) = (2, 4);
pub const NB_FILS: (usize, usize) = (1, 3);
pub const ESSAIS: usize = 2;
pub const TITRE: &str = "Avant la campagne";

fn longueur_memoire(libelle: &str) -> usize {
    LONGUEURS
        .iter()
        .find(|(l, _)| *l == libelle)
        .map_or(0, |(_, m)| *m)
}

fn longueur(texte: &str) -> usize {
    texte.chars().count()
}

// --- Les plans de la bibliothèque ------------------------------------------------------------------------

/// `bibliotheque/amorces.json` est mal formé (le `ValueError` de la 0.3).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("bibliotheque/amorces.json : {}", .erreurs.join(" ; "))]
pub struct AmorcesInvalides {
    pub erreurs: Vec<String>,
}

/// Les plans d'amorce : ceux de tous les genres, ceux de chaque genre, et les complications.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plans {
    pub plans: Vec<String>,
    pub plans_par_genre: IndexMap<String, Vec<String>>,
    pub complications: Vec<String>,
}

fn lire_plans() -> Result<Plans, AmorcesInvalides> {
    let invalide = |e: String| AmorcesInvalides { erreurs: vec![e] };
    let donnees: Value =
        ressources::lire_bibliotheque("amorces.json").map_err(|e| invalide(e.to_string()))?;
    let liste = |v: Option<&Value>, cle: &str| -> Result<Vec<Value>, AmorcesInvalides> {
        v.and_then(Value::as_array)
            .cloned()
            .ok_or_else(|| invalide(format!("'{cle}'")))
    };
    let plans = liste(donnees.get("plans"), "plans")?;
    let complications = liste(donnees.get("complications"), "complications")?;
    let mut par_genre: IndexMap<String, Vec<Value>> = IndexMap::new();
    for (genre, plans) in donnees
        .get("plans_par_genre")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        par_genre.insert(genre.clone(), liste(Some(plans), genre)?);
    }
    let tous: Vec<&Value> = plans
        .iter()
        .chain(par_genre.values().flatten())
        .chain(&complications)
        .collect();
    let mut erreurs: Vec<String> = tous
        .iter()
        .filter(|p| !p.as_str().is_some_and(|t| (1..=PLAN_MAX).contains(&longueur(t))))
        .map(|p| format!("texte vide ou trop long : « {} »", texte_python(Some(p))))
        .collect();
    let mut vus: Vec<&Value> = Vec::new();
    let mut doublon = false;
    for p in &tous {
        if vus.contains(p) {
            doublon = true;
        }
        vus.push(p);
    }
    if doublon {
        erreurs.push("des textes sont en double".to_string());
    }
    if !erreurs.is_empty() {
        return Err(AmorcesInvalides { erreurs });
    }
    let textes = |liste: &[Value]| -> Vec<String> {
        liste
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect()
    };
    Ok(Plans {
        plans: textes(&plans),
        plans_par_genre: par_genre.iter().map(|(g, p)| (g.clone(), textes(p))).collect(),
        complications: textes(&complications),
    })
}

/// `bibliotheque/amorces.json`, vérifié une fois : les plans de tous les genres, ceux de chaque genre, les
/// complications. Rend [`AmorcesInvalides`] s'il est mal formé.
pub fn charger() -> Result<&'static Plans, AmorcesInvalides> {
    static PLANS: OnceLock<Result<Plans, AmorcesInvalides>> = OnceLock::new();
    PLANS.get_or_init(lire_plans).as_ref().map_err(Clone::clone)
}

/// Les plans d'amorce pour un univers de ce genre : ceux de tous les genres, puis les siens.
pub fn charger_plans(genre: &str) -> Result<Vec<String>, AmorcesInvalides> {
    let donnees = charger()?;
    let mut plans = donnees.plans.clone();
    plans.extend(donnees.plans_par_genre.get(genre).cloned().unwrap_or_default());
    Ok(plans)
}

/// Les complications qui corsent un plan.
pub fn charger_complications() -> Result<Vec<String>, AmorcesInvalides> {
    Ok(charger()?.complications.clone())
}

/// Un plan de la bibliothèque. `vus` : le fichier des plans déjà piochés, toutes campagnes confondues ; tant qu'il
/// reste des plans neufs, aucun ne revient. Quand tout a été vu, on repart de zéro.
pub fn tirer_plan(genre: &str, hasard: &mut Hasard, vus: Option<&Path>) -> Result<String, AmorcesInvalides> {
    let plans = charger_plans(genre)?;
    let mut deja = lire_vus(vus);
    let mut restants: Vec<String> = plans.iter().filter(|p| !deja.contains(p)).cloned().collect();
    if restants.is_empty() {
        deja.retain(|p| !plans.contains(p));
        restants = plans;
    }
    let plan = hasard
        .choisir(&restants)
        .cloned()
        .ok_or_else(|| AmorcesInvalides {
            erreurs: vec!["aucun plan".to_string()],
        })?;
    if let Some(vus) = vus {
        deja.push(plan.clone());
        // au pire, un plan reviendra plus tôt
        let _ = ecrire_vus(vus, &deja);
    }
    Ok(plan)
}

/// La liste des plans vus, en JSON indenté d'une espace (`json.dumps(…, indent=1)`).
fn ecrire_vus(vus: &Path, plans: &[String]) -> io::Result<()> {
    if let Some(parent) = vus.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut octets = Vec::new();
    let formateur = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut serialiseur = serde_json::Serializer::with_formatter(&mut octets, formateur);
    plans.serialize(&mut serialiseur).map_err(io::Error::other)?;
    let texte = String::from_utf8(octets).map_err(io::Error::other)?;
    ecrire_atomique(vus, &texte)
}

/// Les plans déjà piochés ; vide si le fichier manque ou est abîmé.
pub fn lire_vus(vus: Option<&Path>) -> Vec<String> {
    let Some(vus) = vus.filter(|v| v.is_file()) else {
        return Vec::new();
    };
    let Ok(texte) = lire_texte(vus) else {
        return Vec::new();
    };
    match serde_json::from_str::<Value>(&texte) {
        Ok(Value::Array(lus)) => lus.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        _ => Vec::new(),
    }
}

/// Ce qui corse le plan : tirée à part, elle multiplie les débuts possibles.
pub fn tirer_complication(hasard: &mut Hasard) -> Result<String, AmorcesInvalides> {
    let complications = charger_complications()?;
    hasard
        .choisir(&complications)
        .cloned()
        .ok_or_else(|| AmorcesInvalides {
            erreurs: vec!["aucune complication".to_string()],
        })
}

// --- L'amorce ----------------------------------------------------------------------------------------------

/// Un PNJ que le personnage connaît déjà.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PnjDeDepart {
    pub identifiant: String,
    pub nom: String,
    pub role: String,
    pub attitude: String,
}

/// Un fil déjà ouvert.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FilDeDepart {
    pub identifiant: String,
    pub texte: String,
}

/// Ce qui existe avant la première scène.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Amorce {
    pub plan: String,
    pub passe: String,
    pub lieu: String,
    pub situation: String,
    /// Ce que le personnage ignore : pour le MJ seulement, jamais montré au joueur.
    pub secret: String,
    pub pnj: Vec<PnjDeDepart>,
    pub fils: Vec<FilDeDepart>,
    /// Avec une trame, la première couche du secret : ce qui cloche.
    pub soupcon: String,
    /// La deuxième : qui est derrière. La troisième est le secret entier.
    pub coupable: String,
}

/// L'amorce n'a pas pu être rangée dans la mémoire.
#[derive(Debug, Error)]
pub enum ErreurAmorce {
    #[error(transparent)]
    Memoire(#[from] MemoireRefusee),
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl Amorce {
    /// Les trois couches du secret (REGLES.md 14.10) ; vide pour une amorce sans trame.
    pub fn couches(&self) -> Vec<String> {
        if !self.soupcon.is_empty() && !self.coupable.is_empty() {
            vec![self.soupcon.clone(), self.coupable.clone(), self.secret.clone()]
        } else {
            Vec::new()
        }
    }

    /// Ce que le MJ sait de la première scène. Avec une trame, il ne reçoit que la première couche du secret : la
    /// suite lui viendra quand le joueur aura réuni ses indices.
    pub fn scene(&self) -> String {
        if self.couches().is_empty() {
            format!(
                "{}\n\n{}\n\nCe que le personnage ignore encore : {}",
                self.lieu, self.situation, self.secret
            )
        } else {
            format!("{}\n\n{}", self.lieu, self.situation)
        }
    }

    /// L'amorce, montrée au joueur : tout ce que son personnage sait déjà (le secret n'en fait pas partie).
    pub fn lignes(&self) -> Vec<String> {
        let mut lignes = vec![
            format!("Son passé : {}", self.passe),
            format!("Où tout commence : {}", self.lieu),
            "Les gens de sa vie :".to_string(),
        ];
        lignes.extend(
            self.pnj
                .iter()
                .map(|p| format!("  - {}, {} — {}", p.nom, p.role.trim_end_matches('.'), p.attitude)),
        );
        lignes.push("Ce qui l'occupe :".to_string());
        lignes.extend(self.fils.iter().map(|f| format!("  - {}", f.texte)));
        lignes
    }

    /// Écrit l'amorce dans la mémoire de la campagne.
    pub fn ranger(&self, memoire: &mut Memoire, moment: &Moment) -> Result<(), ErreurAmorce> {
        for p in &self.pnj {
            memoire.noter_pnj(&p.identifiant, &p.nom, &p.role, &p.attitude)?;
        }
        for f in &self.fils {
            memoire.ouvrir_fil(&f.identifiant, &f.texte)?;
        }
        if self.couches().is_empty() {
            memoire.ouvrir_fil(
                FIL_SECRET,
                &format!("Secret, ignoré du personnage : {}", self.secret),
            )?;
        } else {
            // la trame tient le secret, couche par couche : le fil ne garde que la première
            memoire.ouvrir_fil(
                FIL_SECRET,
                &format!(
                    "Quelque chose cloche, que le personnage peut remarquer : {}",
                    self.soupcon
                ),
            )?;
        }
        memoire.ajouter_souvenir(&format!(
            "## {TITRE}\n\n{}\n\nLa campagne commence ici, {moment} : {}\n",
            self.passe, self.lieu
        ))?;
        Ok(())
    }
}

/// `" ".join(str(valeur or "").split())` en Python.
fn texte_de(valeur: Option<&Value>) -> String {
    if vrai(valeur) {
        blancs_resserres(&texte_python(valeur))
    } else {
        String::new()
    }
}

/// Une entrée de la liste des PNJ ou des fils, nettoyée, ou la raison de son refus.
fn entree_propre(
    entree: &Dict,
    cle: &str,
    champs: &[(&str, &str)],
    vus: &[String],
) -> Result<IndexMap<String, String>, MemoireRefusee> {
    let identifiant = texte_de(entree.get("identifiant"));
    verifier_identifiant(&identifiant)?;
    if vus.contains(&identifiant) || identifiant == FIL_SECRET {
        return Err(MemoireRefusee(format!(
            "L'identifiant « {identifiant} » est en double dans « {cle} »."
        )));
    }
    let mut propre = IndexMap::new();
    propre.insert("identifiant".to_string(), identifiant.clone());
    for (champ, libelle) in champs {
        let texte = texte_de(entree.get(*champ));
        let maximum = longueur_memoire(libelle);
        if !(1..=maximum).contains(&longueur(&texte)) {
            return Err(MemoireRefusee(format!(
                "« {identifiant} », {libelle} : de 1 à {maximum} caractères ({} ici).",
                longueur(&texte)
            )));
        }
        propre.insert((*champ).to_string(), texte);
    }
    Ok(propre)
}

/// L'amorce proposée par le LLM, nettoyée, ou la liste de ses erreurs. `couches` : la campagne a une trame, le
/// secret s'écrit en trois couches.
pub fn verifier(donnees: &Dict, plan: &str, couches: bool) -> (Option<Amorce>, Vec<String>) {
    let mut erreurs = Vec::new();
    let mut limites: Vec<(&str, usize)> = TEXTES.to_vec();
    if couches {
        limites.extend(COUCHES);
    }
    let textes: IndexMap<&str, String> = limites
        .iter()
        .map(|(cle, _)| (*cle, texte_de(donnees.get(*cle))))
        .collect();
    for (cle, maximum) in &limites {
        let n = textes.get(cle).map_or(0, |t| longueur(t));
        if !(1..=*maximum).contains(&n) {
            erreurs.push(format!("« {cle} » : de 1 à {maximum} caractères ({n} ici)."));
        }
    }
    let mut listes: IndexMap<&str, Vec<IndexMap<String, String>>> = IndexMap::new();
    let pnj: &[(&str, &str)] = &[("nom", "nom"), ("role", "rôle"), ("attitude", "attitude")];
    let fils: &[(&str, &str)] = &[("texte", "fil")];
    for (cle, (mini, maxi), champs) in [("pnj", NB_PNJ, pnj), ("fils", NB_FILS, fils)] {
        let entrees: Vec<&Dict> = donnees
            .get(cle)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_object)
            .collect();
        if !(mini..=maxi).contains(&entrees.len()) {
            erreurs.push(format!("« {cle} » : de {mini} à {maxi} ({} ici).", entrees.len()));
        }
        let mut propres = Vec::new();
        let mut vus: Vec<String> = Vec::new();
        for entree in entrees {
            match entree_propre(entree, cle, champs, &vus) {
                Ok(propre) => {
                    vus.push(propre.get("identifiant").cloned().unwrap_or_default());
                    propres.push(propre);
                }
                Err(erreur) => erreurs.push(erreur.to_string()),
            }
        }
        listes.insert(cle, propres);
    }
    if !erreurs.is_empty() {
        return (None, erreurs);
    }
    let texte = |cle: &str| textes.get(cle).cloned().unwrap_or_default();
    let champ = |e: &IndexMap<String, String>, cle: &str| e.get(cle).cloned().unwrap_or_default();
    let amorce = Amorce {
        plan: plan.to_string(),
        passe: texte("passe"),
        lieu: texte("lieu"),
        situation: texte("situation"),
        secret: texte("secret"),
        pnj: listes
            .get("pnj")
            .into_iter()
            .flatten()
            .map(|e| PnjDeDepart {
                identifiant: champ(e, "identifiant"),
                nom: champ(e, "nom"),
                role: champ(e, "role"),
                attitude: champ(e, "attitude"),
            })
            .collect(),
        fils: listes
            .get("fils")
            .into_iter()
            .flatten()
            .map(|e| FilDeDepart {
                identifiant: champ(e, "identifiant"),
                texte: champ(e, "texte"),
            })
            .collect(),
        soupcon: texte("soupcon"),
        coupable: texte("coupable"),
    };
    (Some(amorce), Vec::new())
}

/// Un texte de l'outil. Sa limite est écrite dans la description : sans elle, le LLM la dépasse une fois sur deux.
fn chaine(description: &str, maximum: usize) -> Value {
    json!({"type": "string", "description": format!("{description} {maximum} caractères au plus.")})
}

fn limite(liste: &[(&str, usize)], cle: &str) -> usize {
    liste.iter().find(|(c, _)| *c == cle).map_or(0, |(_, m)| *m)
}

/// L'outil de l'amorce (`amorcer_campagne`). Avec une trame, le secret s'écrit en trois couches : deux champs de
/// plus.
pub fn outil_amorce(couches: bool) -> Value {
    let texte = |cle: &str| limite(&TEXTES, cle);
    let memoire = longueur_memoire;
    let mut requis = vec!["passe", "lieu", "situation", "secret", "pnj", "fils"];
    let mut proprietes = Dict::new();
    proprietes.insert(
        "passe".into(),
        chaine(
            "Le passé du personnage, en deux ou trois phrases : d'où il vient, ce qui l'a mené là.",
            texte("passe"),
        ),
    );
    proprietes.insert(
        "lieu".into(),
        chaine(
            "Le lieu où la campagne commence, en une ou deux phrases concrètes.",
            texte("lieu"),
        ),
    );
    proprietes.insert(
        "situation".into(),
        chaine(
            "Ce qui se passe à l'instant où la campagne commence, en une ou deux phrases : un problème qui \
             demande une décision, sans la prendre à la place du joueur.",
            texte("situation"),
        ),
    );
    proprietes.insert(
        "secret".into(),
        chaine(
            "Ce que le personnage ignore et que seul le MJ sait, en une phrase courte : qui ment, qui tire les \
             ficelles, ce qui se cache derrière. Le joueur ne le lira pas.",
            texte("secret"),
        ),
    );
    proprietes.insert(
        "pnj".into(),
        json!({"type": "array", "minItems": NB_PNJ.0, "maxItems": NB_PNJ.1,
               "description": "Les gens vivants que le personnage connaît déjà.",
               "items": {"type": "object", "additionalProperties": false,
                         "required": ["identifiant", "nom", "role", "attitude"], "properties": {
                             "identifiant": chaine("Minuscules, chiffres et _ : par exemple doc_mori.", 40),
                             "nom": chaine("Son nom.", memoire("nom")),
                             "role": chaine("Qui il est et ce qu'il fait, en quelques mots.", memoire("rôle")),
                             "attitude": chaine("Ce qu'il pense du personnage, et pourquoi, en une phrase.",
                                                memoire("attitude"))}}}),
    );
    proprietes.insert(
        "fils".into(),
        json!({"type": "array", "minItems": NB_FILS.0, "maxItems": NB_FILS.1,
               "description": "Les fils de l'histoire déjà ouverts (quête, promesse, dette, menace), dont un tiré \
                               de la motivation du personnage.",
               "items": {"type": "object", "additionalProperties": false, "required": ["identifiant", "texte"],
                         "properties": {"identifiant": chaine("Minuscules, chiffres et _ : par exemple \
                                                               dette_arasaka.", 40),
                                        "texte": chaine("Le fil, en une phrase.", memoire("fil"))}}}),
    );
    if couches {
        requis.extend(COUCHES.iter().map(|(c, _)| *c));
        proprietes.insert(
            "soupcon".into(),
            chaine(
                "La première couche du secret : ce qui cloche, que le personnage pourrait remarquer sans \
                 comprendre. Une phrase courte, sans nommer le coupable.",
                limite(&COUCHES, "soupcon"),
            ),
        );
        proprietes.insert(
            "coupable".into(),
            chaine(
                "La deuxième couche : qui est derrière, sans dire pourquoi. Une phrase courte.",
                limite(&COUCHES, "coupable"),
            ),
        );
        proprietes.insert(
            "secret".into(),
            chaine(
                "La troisième couche : toute la vérité, le pourquoi, et ce qu'elle change pour le personnage. Une \
                 phrase courte. Le joueur ne le lira pas.",
                texte("secret"),
            ),
        );
    }
    json!({"type": "function", "function": {
        "name": "amorcer_campagne",
        "description": "Poser ce qui existe avant la première scène : le passé du personnage, le lieu, la \
                        situation, les gens qu'il connaît et ce qui l'occupe.",
        "parameters": {"type": "object", "additionalProperties": false, "required": requis,
                       "properties": proprietes}}})
}

/// La demande d'amorce au LLM. `ouverture` : la consigne du type de campagne ; `antagoniste` : avec une trame, la
/// phrase qui le présente.
pub fn demande(
    univers: &Univers,
    perso: &Personnage,
    plan: &str,
    erreurs: &[String],
    ouverture: &str,
    antagoniste: &str,
) -> Vec<Value> {
    let p = perso;
    let qui = match p.sexe.as_str() {
        "femme" => "une femme",
        "homme" => "un homme",
        _ => "un personnage",
    };
    let mut metiers: Vec<&String> = univers.parcours.keys().collect();
    metiers.sort();
    let mut texte = format!(
        "Univers : {} ({}). Cadre : {}\nLe personnage du joueur : {}, {qui}, {}. {}\nMotivation : {}\nLien : {}\n\
         Défaut : {}\n",
        univers.nom,
        univers.genre,
        univers.cadre,
        p.nom,
        p.parcours,
        univers.descriptions.get(&p.parcours).map_or("", String::as_str),
        p.motivation,
        p.lien,
        p.defaut
    );
    if !p.allure.is_empty() {
        texte += &format!("Allure : {}\n", p.allure);
    }
    if !p.objets.is_empty() {
        texte += &format!("Objets : {}\n", p.objets.join(", "));
    }
    texte += &format!(
        "Métiers de cet univers : {}.\n\nLe plan de départ de la campagne : {plan}\n",
        metiers.iter().map(|m| m.as_str()).collect::<Vec<_>>().join(", ")
    );
    if !ouverture.is_empty() {
        texte += &format!("{ouverture}\n");
    }
    if !antagoniste.is_empty() {
        texte += &format!(
            "{antagoniste} Le secret le concerne, et s'écrit en trois couches : soupcon (ce qui cloche), coupable \
             (qui), secret (toute la vérité). Chacune en dit plus que la précédente.\n"
        );
    }
    texte += "\nAppelle amorcer_campagne pour adapter ce plan au cadre et au personnage. Les PNJ sont des gens \
              vivants, qu'il peut croiser ; si son lien est une personne vivante, elle en fait partie. Un fil vient \
              de sa motivation. La situation se passe dans le lieu, lance le plan et laisse la décision au joueur, \
              sans lui poser de question. Ne recopie pas la complication : incarne-la dans un PNJ ou dans un fait \
              précis. Le passé, le lieu, la situation, les PNJ et les fils ne disent que ce que le personnage sait \
              ; ce qu'il ignore (un mensonge, un commanditaire caché) va dans le secret, et nulle part ailleurs. En \
              français, à la troisième personne (jamais « tu »), sans chiffres de jeu, sans rien décider à la place \
              du joueur. Des phrases courtes : chaque champ a une longueur maximum, respecte-la.";
    if !erreurs.is_empty() {
        texte += &format!(
            "\nTa proposition précédente a des erreurs : {}",
            erreurs.join(" ; ")
        );
    }
    vec![
        json!({"role": "system", "content": "Tu prépares le début d'une campagne de jeu de rôle en solo."}),
        json!({"role": "user", "content": texte}),
    ]
}

/// Ce que rend une demande d'amorce : l'amorce vérifiée, ou les raisons du dernier refus du code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Proposition {
    Valide(Amorce),
    /// Le LLM n'a rien proposé de valide après tous ses essais : les erreurs de son dernier essai.
    Refusee(Vec<String>),
}

/// L'amorce, par le LLM, vérifiée par le code. Refusée s'il n'y arrive pas : le MJ ouvrira seul la campagne.
/// `ouverture` : la consigne du type de campagne (au cœur du problème, ou sur le quotidien). `antagoniste` : avec
/// une trame, la phrase qui le présente ; le secret s'écrit alors en trois couches.
///
/// # Errors
///
/// [`ErreurLLM`] si le serveur ne répond pas.
pub fn proposer_amorce(
    serveur: &dyn Discuter,
    univers: &Univers,
    perso: &Personnage,
    plan: &str,
    budget: Option<u32>,
    ouverture: &str,
    antagoniste: &str,
) -> Result<Proposition, ErreurLLM> {
    let couches = !antagoniste.is_empty();
    let outil = outil_amorce(couches);
    let mut erreurs: Vec<String> = Vec::new();
    for _ in 0..ESSAIS {
        let messages = demande(univers, perso, plan, &erreurs, ouverture, antagoniste);
        let reponse = interroger(serveur, &messages, &outil, budget)?;
        let donnees = match arguments_de(&reponse, "amorcer_campagne") {
            None => {
                erreurs = vec!["tu n'as pas appelé l'outil amorcer_campagne".to_string()];
                continue;
            }
            Some(None) => {
                erreurs = vec!["arguments illisibles".to_string()];
                continue;
            }
            Some(Some(donnees)) => donnees,
        };
        let (amorce, refus) = verifier(&donnees, plan, couches);
        if let Some(amorce) = amorce {
            return Ok(Proposition::Valide(amorce));
        }
        erreurs = refus;
    }
    Ok(Proposition::Refusee(erreurs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campagne::Campagne;
    use crate::campagne::essai::DossierTemporaire;
    use crate::creation::tests::roleplay;
    use crate::creation::{Brouillon, Etape, proposer_chiffres};
    use crate::generateur::tests::{empreinte, outil};
    use crate::llm::{Replique, ServeurScripte};
    use crate::memoire::BLOC_MAX;
    use crate::temps::Periode;
    use crate::trame::NomDeType;
    use crate::univers::tests::cyberpunk;

    const PLAN: &str =
        "Une dette arrive à échéance aujourd'hui, et le créancier envoie quelqu'un la réclamer.";

    fn amorce_json() -> Value {
        json!({
            "passe": "Yuki a grandi dans les étages bas d'Osaka. Elle pirate pour payer les soins de sa mère.",
            "lieu": "Un comptoir à nouilles sous la voie rapide, à la tombée de la nuit.",
            "situation": "Un homme en costume pose une enveloppe devant elle : la dette est due ce soir.",
            "secret": "Tanaka travaille en réalité pour la corpo qui a rendu sa mère malade.",
            // les deux premières couches du secret, lues seulement s'il y a une trame
            "soupcon": "La dette de sa mère a été rachetée trois fois en un an.",
            "coupable": "Tanaka ne travaille pas pour l'usurier qu'il dit servir.",
            "pnj": [{"identifiant": "mere_sato", "nom": "Emi Sato", "role": "Sa mère, malade",
                     "attitude": "L'aime, s'inquiète."},
                    {"identifiant": "tanaka", "nom": "Tanaka", "role": "Recouvreur de dettes",
                     "attitude": "Poli, sans pitié."}],
            "fils": [{"identifiant": "dette_mere", "texte": "Racheter la dette de sa mère avant la fin du mois."}],
        })
    }

    fn amorce_avec(changements: Value) -> Dict {
        let mut d = amorce_json().as_object().unwrap().clone();
        for (cle, valeur) in changements.as_object().unwrap() {
            d.insert(cle.clone(), valeur.clone());
        }
        d
    }

    fn appel(changements: Value) -> Replique {
        outil("amorcer_campagne", Value::Object(amorce_avec(changements)))
    }

    fn yuki(univers: &Univers) -> Personnage {
        let mut b = Brouillon::new(univers);
        proposer_chiffres(&mut b, &mut Hasard::avec_graine(2), Some("Netrunner")).unwrap();
        b.fixer(Etape::Roleplay(roleplay(&[("sexe", "femme")]))).unwrap();
        b.finaliser().unwrap().0
    }

    fn demande_recue(serveur: &ServeurScripte, i: usize) -> String {
        serveur.recus.borrow()[i].0.last().unwrap()["content"]
            .as_str()
            .unwrap()
            .to_string()
    }

    // --- test_amorce.py ---

    #[test]
    fn les_plans_de_la_bibliotheque() {
        // pas encore de plans de Fantasy
        assert!(charger_plans("").unwrap().len() == 50 && charger_plans("Fantasy").unwrap().len() == 50);
        let plans = charger_plans("Cyberpunk").unwrap();
        let distincts: std::collections::HashSet<&String> = plans.iter().collect();
        assert!(plans.len() == 65 && distincts.len() == 65 && charger_complications().unwrap().len() == 20);
        let dossier = DossierTemporaire::new();
        let vus = dossier.chemin().join("plans_vus.json");
        let mut hasard = Hasard::avec_graine(1);
        let mut tires: Vec<String> = (0..65)
            .map(|_| tirer_plan("Cyberpunk", &mut hasard, Some(&vus)).unwrap())
            .collect();
        // les trois premiers, comme la 0.3 avec la même graine
        assert_eq!(
            tires[..3],
            [
                "Le lieu où vit le personnage va être rasé, vendu ou saisi dans la semaine.",
                "Le personnage est accusé d'une faute qu'il n'a pas commise, et la preuve semble solide.",
                "Un rival propose une trêve le temps d'affronter une menace commune.",
            ]
        );
        tires.sort();
        let mut tries = plans.clone();
        tries.sort();
        assert_eq!(tires, tries); // jamais deux fois le même tant qu'il en reste, d'une campagne à l'autre
        assert!(plans.contains(&tirer_plan("Cyberpunk", &mut hasard, Some(&vus)).unwrap())); // on repart de zéro
        assert_eq!(lire_vus(Some(&vus)).len(), 1);
        // le fichier de la 0.3 : du JSON indenté d'une espace
        assert!(lire_texte(&vus).unwrap().starts_with("[\n \""));
        fs::write(&vus, "pas du json").unwrap();
        let fantasy = tirer_plan("Fantasy", &mut hasard, Some(&vus)).unwrap();
        assert!(charger_plans("").unwrap().contains(&fantasy)); // un fichier abîmé n'empêche pas de jouer
        assert!(
            charger_complications()
                .unwrap()
                .contains(&tirer_complication(&mut hasard).unwrap())
        );
    }

    #[test]
    fn l_amorce_est_verifiee() {
        let (propre, erreurs) = verifier(&amorce_avec(json!({})), PLAN, false);
        let propre = propre.unwrap();
        assert!(erreurs.is_empty() && propre.plan == PLAN && propre.pnj.len() == 2);
        assert!(propre.scene().starts_with("Un comptoir") && propre.scene().contains("enveloppe"));
        let pnj = amorce_json()["pnj"].clone();
        let fils = amorce_json()["fils"].clone();
        let pnj_avec = |i: usize, champ: &str, valeur: Value| {
            let mut p = pnj.clone();
            p[i][champ] = valeur;
            p
        };
        let cas: Vec<(Value, String)> = vec![
            (json!({"passe": ""}), "« passe »".into()),
            (json!({"lieu": "x".repeat(401)}), "« lieu »".into()),
            (
                json!({"pnj": [pnj[0].clone()]}),
                format!("de {} à {}", NB_PNJ.0, NB_PNJ.1),
            ),
            (json!({"fils": []}), "« fils »".into()),
            (
                json!({"pnj": pnj_avec(0, "identifiant", json!("Mère Sato"))}),
                "Identifiant invalide".into(),
            ),
            (
                json!({"pnj": pnj_avec(1, "identifiant", json!("mere_sato"))}),
                "en double".into(),
            ),
            (
                json!({"pnj": pnj_avec(1, "nom", json!("x".repeat(41)))}),
                "nom".into(),
            ),
            (json!({"secret": ""}), "« secret »".into()),
            (
                json!({"fils": [{"identifiant": FIL_SECRET, "texte": fils[0]["texte"]}]}),
                "en double".into(),
            ),
            (json!({"fils": "une dette"}), "« fils »".into()),
        ];
        for (changement, attendu) in cas {
            let (propre, erreurs) = verifier(&amorce_avec(changement.clone()), "", false);
            assert!(
                propre.is_none() && erreurs.iter().any(|e| e.contains(&attendu)),
                "{changement}"
            );
        }
    }

    #[test]
    fn le_llm_propose_l_amorce() {
        let neo_tokyo = cyberpunk();
        let yuki = yuki(&neo_tokyo);
        let serveur = ServeurScripte::new(vec![appel(json!({"fils": []})), appel(json!({}))]); // il manquait un fil
        let Proposition::Valide(proposee) =
            proposer_amorce(&serveur, &neo_tokyo, &yuki, PLAN, None, "", "").unwrap()
        else {
            panic!("l'amorce devait être gardée");
        };
        assert_eq!(proposee.fils[0].identifiant, "dette_mere");
        let demande = demande_recue(&serveur, 0);
        assert!(demande.contains(PLAN) && demande.contains("une femme"));
        assert!(demande.contains(&yuki.lien) && demande.contains("Netrunner"));
        assert!(demande_recue(&serveur, 1).contains("« fils »"));
        let muet = ServeurScripte::new(vec![
            Replique::Texte("Hmm.".into()),
            Replique::Texte("Hmm.".into()),
        ]);
        // Refusée : les raisons du dernier essai restent, pour les dire au joueur
        assert_eq!(
            proposer_amorce(&muet, &neo_tokyo, &yuki, PLAN, None, "", "").unwrap(),
            Proposition::Refusee(vec!["tu n'as pas appelé l'outil amorcer_campagne".to_string()])
        );
    }

    #[test]
    fn l_amorce_remplit_la_memoire() {
        let dossier = DossierTemporaire::new();
        let campagne = Campagne::new(dossier.chemin());
        campagne.ouvrir().unwrap();
        let (proposee, _) = verifier(&amorce_avec(json!({})), PLAN, false);
        let proposee = proposee.unwrap();
        let mut memoire = Memoire::new(Some(campagne.clone())).unwrap();
        proposee
            .ranger(&mut memoire, &Moment::new(1, Periode::ApresMidi))
            .unwrap();
        let relue = Memoire::new(Some(campagne)).unwrap(); // relue depuis les fichiers
        assert!(relue.pnj["tanaka"].role == "Recouvreur de dettes" && relue.fils["dette_mere"].ouvert());
        assert!(relue.souvenirs[0].starts_with("## Avant la campagne"));
        assert!(relue.souvenirs[0].contains("comptoir à nouilles"));
        assert!(relue.souvenirs[0].contains("jour 1, après-midi"));
        let bloc = relue.bloc(BLOC_MAX);
        assert!(bloc.contains("Tanaka") && bloc.contains("Avant la campagne"));
        assert!(proposee.lignes().iter().any(|l| l.contains("Tanaka")));
        // Le secret : jamais montré au joueur, mais gardé pour le MJ, dans la scène et dans un fil qu'il pourra clore
        assert!(!proposee.lignes().iter().any(|l| l.contains("corpo qui a rendu")));
        assert!(proposee.scene().contains("corpo qui a rendu"));
        assert!(relue.fils[FIL_SECRET].texte.contains("corpo qui a rendu"));
    }

    #[test]
    fn la_fiche_du_mj_dit_le_sexe_et_l_allure() {
        use crate::mj::presenter;
        let neo_tokyo = cyberpunk();
        let mut yuki = yuki(&neo_tokyo);
        assert!(presenter(&yuki).contains("Yuki Sato, femme, Netrunner."));
        assert!(presenter(&yuki).contains("Allure : Cheveux argentés"));
        yuki.sexe = String::new();
        yuki.allure = String::new();
        assert!(
            presenter(&yuki).starts_with("Yuki Sato, Netrunner.") && !presenter(&yuki).contains("Allure")
        );
    }

    // --- test_trame.py : l'ouverture va dans la demande d'amorce ---

    #[test]
    fn l_ouverture_va_dans_la_demande_d_amorce() {
        let neo_tokyo = cyberpunk();
        let perso = yuki(&neo_tokyo);
        let texte = |ouverture: &str| {
            demande(&neo_tokyo, &perso, "Un plan.", &[], ouverture, "")[1]["content"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let sans = texte("");
        let avec = texte(NomDeType::Courte.fiche().consigne());
        assert!(avec.contains("cœur du problème") && !sans.contains("cœur du problème"));
    }

    // --- Avec une trame : le secret en trois couches (REGLES.md 14.10) ---

    #[test]
    fn avec_une_trame_le_secret_s_ecrit_en_trois_couches() {
        let (propre, erreurs) = verifier(&amorce_avec(json!({"soupcon": ""})), PLAN, true);
        assert!(propre.is_none() && erreurs.iter().any(|e| e.contains("« soupcon »")));
        let (propre, _) = verifier(&amorce_avec(json!({})), PLAN, true);
        let propre = propre.unwrap();
        assert_eq!(propre.couches().len(), 3);
        assert!(!propre.scene().contains("corpo qui a rendu")); // le MJ n'a que la première couche
        let sans_trame = verifier(&amorce_avec(json!({})), PLAN, false).0.unwrap();
        assert!(sans_trame.couches().is_empty() && sans_trame.soupcon.is_empty());
        let dossier = DossierTemporaire::new();
        let mut memoire = Memoire::new(Some(Campagne::new(dossier.chemin()))).unwrap();
        propre
            .ranger(&mut memoire, &Moment::new(1, Periode::Matin))
            .unwrap();
        assert!(memoire.fils[FIL_SECRET].texte.contains("rachetée trois fois"));
        let neo_tokyo = cyberpunk();
        let perso = yuki(&neo_tokyo);
        let texte =
            demande(&neo_tokyo, &perso, PLAN, &[], "", "Tanaka, le recouvreur.")[1]["content"].clone();
        assert!(
            texte
                .as_str()
                .unwrap()
                .contains("Tanaka, le recouvreur. Le secret le concerne")
        );
    }

    #[test]
    fn l_outil_de_l_amorce_est_celui_de_la_0_3() {
        assert_eq!(
            empreinte(&outil_amorce(false)),
            "181361b9249a7a3f9223a08f10d5d7e946fd62b2b0e389f293903eadf6d56906"
        );
        assert_eq!(
            empreinte(&outil_amorce(true)),
            "8bd51c0fb65f4a4add8151d3b302b1ecf7af0e7bc001810cca81843f14fbf6d7"
        );
    }
}
