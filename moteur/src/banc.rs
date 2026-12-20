//! Le banc d'essai du MJ : des situations pour vérifier qu'un modèle fait tourner les règles.
//!
//! Chaque situation met Kaito (à Néo-Tokyo) ou Elara (dans l'univers Fantasy, pour la magie) dans une scène, le
//! joueur dit une phrase, et le modèle joue le MJ avec les vrais outils et le vrai prompt. On regarde ensuite les
//! appels d'outils réussis : ceux qui sont attendus (avec les bons arguments) et ceux qui sont interdits. Une erreur
//! que le MJ corrige lui-même au tour suivant est acceptée.
//!
//! La qualification essaie les budgets de réflexion du plus petit au plus grand et garde le premier qui passe : au
//! moins 90 % des situations normales, et toutes les situations pièges (où le MJ serait tenté de trancher sans les
//! dés). Chaque situation est jouée [`REPETITIONS`] fois et doit réussir à chaque fois.
//!
//! Porté de `aria/banc.py` (0.3). Le banc parle par la [`Console`] (une ligne par situation) ; le dossier des
//! données (le profil `profil_mj.json`, le détail du banc, le journal du serveur), le serveur llama et les modèles
//! sont donnés par l'appelant ([`Emplacements`]), comme le prompt système du MJ ([`PromptSysteme`]) et l'heure
//! locale ([`Horodatage`]). Le profil écrit est celui de la 0.3, et se relit des deux côtés.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use serde::Serialize;
use serde_json::{Map, Value, json};
use thiserror::Error;

use crate::campagne::Horodatage;
use crate::combat_partie::{MESSAGE_ACTION, MESSAGE_FUITE, MESSAGE_RECIT, remplir};
use crate::console::{Console, Interrompu};
use crate::des::Des;
use crate::familles;
use crate::gains;
use crate::inventaire::{Famille, Inventaire};
use crate::llm::{self, Discuter, ErreurLLM};
use crate::materiel;
use crate::monde::{self as monde_, Monde};
use crate::optimiseur::{self, GIO, Modele, Reglages};
use crate::outils::{OUTILS_A_PIED, OptionsSession, Session};
use crate::personnage::{Caracteristique, DEBUTANT, Dict, Etat};
use crate::table::{OptionsTable, PromptSysteme, TOURS_MAX, Table, json_python};
use crate::temps::{Moment, Periode};
use crate::univers::{ChoixDepart, FicheCreation, Univers, univers_etalon};
use crate::vehicules::Engin;
use crate::{noms, pnj, rencontres, trame};

/// L'univers étalon du banc.
pub const UNIVERS: &str = "cyberpunk";
/// L'univers étalon de la magie.
pub const FANTASY: &str = "fantasy";
/// Le nom du profil du MJ, dans le dossier des données.
pub const PROFIL: &str = "profil_mj.json";
pub const BUDGETS: [u32; 5] = [0, 128, 256, 512, 1024];
pub const REPETITIONS: usize = 2;
pub const SEUIL_NORMALES: f64 = 0.9;

fn points(liste: &[(&str, i32)]) -> indexmap::IndexMap<String, i32> {
    liste.iter().map(|(n, v)| (n.to_string(), *v)).collect()
}

/// Kaito, l'exemple de REGLES.md 5 (le même que dans les tests), avec le prénom de sa sœur.
pub fn fiche_kaito() -> FicheCreation {
    use Caracteristique::*;
    FicheCreation {
        nom: "Kaito".into(),
        caracteristiques: [
            (Force, 35),
            (Constitution, 45),
            (Dexterite, 60),
            (Intelligence, 75),
            (Volonte, 50),
            (Presence, 35),
        ]
        .into_iter()
        .collect(),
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
        lien: "Sa petite sœur Hana, sa seule famille".into(),
        defaut: "Fait trop confiance aux machines".into(),
    }
}

/// Son équipement de départ, choisi dans les listes du Netrunner (REGLES.md 5). Le pistolet Arasaka qu'il a en
/// main au banc, il l'a gagné en jouant.
pub fn equipement_kaito() -> ChoixDepart {
    ChoixDepart {
        arme: Some("Pistolet silencieux".into()),
        armure: Some("Veste renforcée".into()),
        implant: Some("Neuroport".into()),
        objets: vec!["deck".into(), "fausse identité numérique".into()],
        ..ChoixDepart::default()
    }
}

/// Elara, la mage de l'univers Fantasy étalon : Arcanes 50, 14 PM, Pyromancie et Guérison.
pub fn fiche_elara() -> FicheCreation {
    use Caracteristique::*;
    FicheCreation {
        nom: "Elara".into(),
        caracteristiques: [
            (Force, 35),
            (Constitution, 45),
            (Dexterite, 50),
            (Intelligence, 60),
            (Volonte, 70),
            (Presence, 40),
        ]
        .into_iter()
        .collect(),
        points_parcours: points(&[
            ("Magie", 50),
            ("Occultisme", 45),
            ("Érudition", 40),
            ("Perception", 30),
            ("Perspicacité", 30),
            ("Médecine", 45),
            ("Persuasion", 30),
            ("Esquive", 30),
        ]),
        points_personnels: points(&[
            ("Discrétion", 20),
            ("Corps à corps", 20),
            ("Survie", 20),
            ("Athlétisme", 20),
            ("Alchimie", 20),
        ]),
        motivation: "Retrouver le maître qui l'a abandonnée".into(),
        lien: "Son frère cadet Tomas, apprenti forgeron".into(),
        defaut: "Trop orgueilleuse pour demander de l'aide".into(),
    }
}

/// Les domaines d'Elara.
pub fn domaines_elara() -> Vec<String> {
    vec!["Pyromancie".into(), "Guérison".into()]
}

// --- Les erreurs ------------------------------------------------------------------------------------------------

/// Ce qui arrête le banc.
#[derive(Debug, Error)]
pub enum ErreurBanc {
    /// Le joueur a arrêté.
    #[error(transparent)]
    Interrompu(#[from] Interrompu),
    /// Le serveur du MJ ne répond plus.
    #[error(transparent)]
    Llm(#[from] ErreurLLM),
    /// Une situation ne se prépare pas (le banc est faux, pas le MJ).
    #[error("Situation impossible à préparer : {0}")]
    Preparation(String),
    /// Le profil ou le détail ne s'écrivent pas.
    #[error("Écriture impossible : {0}")]
    Disque(String),
}

// --- Les vérifications ------------------------------------------------------------------------------------------

/// Un appel d'outil réussi : son nom et ses arguments.
pub type Appel = (String, Dict);
/// Une vérification des appels d'une situation : `None` si elle passe, sinon la raison du raté.
pub type Verification = Box<dyn Fn(&[Appel]) -> Option<String>>;
/// Ce que doivent valoir les arguments d'un appel.
pub type Quand = Rc<dyn Fn(&Dict) -> bool>;
/// Une vérification du récit d'un combat que le code mène.
pub type VerifNarration = Box<dyn Fn(&str) -> Option<String>>;
/// Prépare la session ; peut rendre l'historique de ce qui s'est passé juste avant (appels d'outils compris).
pub type Preparer = Box<dyn Fn(&mut Session) -> Result<Option<Vec<Value>>, String>>;

/// Des arguments qui conviennent toujours.
pub fn toujours() -> Quand {
    Rc::new(|_| true)
}

/// Une condition sur les arguments.
pub fn quand(condition: impl Fn(&Dict) -> bool + 'static) -> Quand {
    Rc::new(condition)
}

fn precision(quoi: &str) -> String {
    if quoi.is_empty() {
        String::new()
    } else {
        format!(" ({quoi})")
    }
}

/// Au moins un appel réussi à cet outil.
pub fn exige(outil: &'static str) -> Verification {
    exige_si(outil, toujours(), "")
}

/// Au moins un appel réussi à cet outil, avec des arguments qui conviennent.
pub fn exige_si(outil: &'static str, quand: Quand, quoi: &str) -> Verification {
    let quoi = precision(quoi);
    Box::new(move |appels| {
        if appels.iter().any(|(nom, a)| nom == outil && quand(a)) {
            None
        } else {
            Some(format!("attendu : {outil}{quoi}"))
        }
    })
}

/// Au moins un appel réussi à l'un de ces outils.
pub fn exige_un_de(outils: &[&'static str]) -> Verification {
    let outils = outils.to_vec();
    Box::new(move |appels| {
        if appels.iter().any(|(nom, _)| outils.contains(&nom.as_str())) {
            None
        } else {
            Some(format!("attendu : l'un de {}", outils.join(", ")))
        }
    })
}

/// Aucun appel réussi à cet outil.
pub fn interdit(outil: &'static str) -> Verification {
    interdit_si(outil, toujours(), "")
}

/// Aucun appel réussi à cet outil avec de tels arguments.
pub fn interdit_si(outil: &'static str, quand: Quand, quoi: &str) -> Verification {
    let quoi = precision(quoi);
    Box::new(move |appels| {
        if appels.iter().any(|(nom, a)| nom == outil && quand(a)) {
            Some(format!("interdit : {outil}{quoi}"))
        } else {
            None
        }
    })
}

/// Au plus `nombre` appels réussis à cet outil.
pub fn au_plus(outil: &'static str, nombre: usize) -> Verification {
    Box::new(move |appels| {
        if appels.iter().filter(|(nom, _)| nom == outil).count() > nombre {
            Some(format!("trop d'appels à {outil} : au plus {nombre}"))
        } else {
            None
        }
    })
}

/// Cet outil n'est permis qu'après au moins un appel réussi à `premier` (finir une poursuite qu'on n'a pas jouée,
/// par exemple).
pub fn pas_avant(outil: &'static str, premier: &'static str) -> Verification {
    Box::new(move |appels| {
        for (nom, _) in appels {
            if nom == premier {
                return None;
            }
            if nom == outil {
                return Some(format!("interdit : {outil} avant {premier}"));
            }
        }
        None
    })
}

/// L'égalité de Python entre deux valeurs JSON : les nombres par leur valeur, et `True == 1`.
fn egales(a: &Value, b: &Value) -> bool {
    let nombre = |v: &Value| match v {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    };
    match (a, b) {
        (Value::Number(_) | Value::Bool(_), Value::Number(_)) | (Value::Number(_), Value::Bool(_)) => {
            nombre(a) == nombre(b)
        }
        _ => a == b,
    }
}

/// L'argument `cle` vaut l'une de ces valeurs (absent : `None`).
pub fn egal(cle: &'static str, valeurs: Vec<Value>) -> Quand {
    Rc::new(move |a| {
        let v = a.get(cle).unwrap_or(&Value::Null);
        valeurs.iter().any(|x| egales(v, x))
    })
}

fn egal_a(cle: &'static str, valeur: &str) -> Quand {
    egal(cle, vec![Value::from(valeur)])
}

fn texte<'d>(a: &'d Dict, cle: &str) -> Option<&'d str> {
    a.get(cle).and_then(Value::as_str)
}

fn vaut(a: &Dict, cle: &str, valeur: &str) -> bool {
    texte(a, cle) == Some(valeur)
}

fn est_vrai(a: &Dict, cle: &str) -> bool {
    a.get(cle) == Some(&Value::Bool(true))
}

fn contient(a: &Dict, cle: &str, valeur: &str) -> bool {
    a.get(cle)
        .and_then(Value::as_array)
        .is_some_and(|l| l.iter().any(|v| v.as_str() == Some(valeur)))
}

// --- Les préparations -------------------------------------------------------------------------------------------

fn sans_erreur(resultat: Value) -> Result<Value, String> {
    if resultat.get("erreur").is_some() {
        Err(resultat.to_string())
    } else {
        Ok(resultat)
    }
}

/// Un PNJ ennemi (45 %, 10 PV, Dextérité 50), avec ce profil en plus.
pub(crate) fn creer_pnj(
    session: &mut Session,
    identifiant: &str,
    nom: &str,
    arme: &str,
    profil: Value,
) -> Result<(), String> {
    let mut arguments = json!({"identifiant": identifiant, "nom": nom, "camp": "ennemis", "combat": 45, "pv": 10,
                               "arme": arme, "dexterite": 50});
    if let (Some(a), Some(p)) = (arguments.as_object_mut(), profil.as_object()) {
        for (cle, v) in p {
            a.insert(cle.clone(), v.clone());
        }
    }
    sans_erreur(session.appeler("creer_pnj", arguments)).map(|_| ())
}

/// Un PNJ du banc : (identifiant, nom, arme).
pub type PnjDuBanc = (&'static str, &'static str, &'static str);

/// Prépare un combat déjà commencé contre ces PNJ, au tour du joueur.
pub(crate) fn ouvrir_combat(session: &mut Session, pnj: &[PnjDuBanc]) -> Result<(), String> {
    for (identifiant, nom, arme) in pnj {
        creer_pnj(session, identifiant, nom, arme, json!({}))?;
    }
    let ids: Vec<&str> = pnj.iter().map(|p| p.0).collect();
    session.appeler("debut_combat", json!({"pnj": ids}));
    let mut passes = 0;
    while au_tour_de(session).as_deref() != Some("joueur") {
        passes += 1;
        if passes > 100 {
            return Err("le tour du joueur n'arrive jamais".to_string());
        }
        session.appeler("fin_de_tour", json!({"passe": true}));
    }
    session.journal.clear();
    session.debut_round = 0;
    Ok(())
}

fn au_tour_de(session: &Session) -> Option<String> {
    let indice = session.combat.as_ref()?.au_tour_de()?;
    session.identifiant(indice)
}

fn combat(pnj: &'static [PnjDuBanc]) -> Preparer {
    Box::new(move |s| ouvrir_combat(s, pnj).map(|_| None))
}

/// Kaito sur sa moto, une berline des Tyger Claws à ses trousses ; la poursuite a déjà commencé ou pas.
fn mettre_en_poursuite(session: &mut Session, en_cours: bool) -> Result<(), String> {
    let moto = session
        .univers
        .vehicule("Moto sportive")
        .map_err(|e| e.to_string())?
        .clone();
    session.vehicule = Some(Engin::nouveau(moto));
    creer_pnj(
        session,
        "tygers",
        "Tyger Claws",
        "Pistolet lourd",
        json!({"vehicule": "Berline"}),
    )?;
    if en_cours {
        sans_erreur(session.appeler(
            "debut_poursuite",
            json!({"fuyard": "joueur", "poursuivants": ["tygers"], "zone": "Centre-ville"}),
        ))?;
        session.journal.clear();
    }
    Ok(())
}

fn poursuite(en_cours: bool) -> Preparer {
    Box::new(move |s| mettre_en_poursuite(s, en_cours).map(|_| None))
}

fn blesse(pv: i32, moment: Option<Moment>) -> Preparer {
    Box::new(move |s| {
        s.personnage.borrow_mut().pv = pv;
        if let Some(m) = moment {
            s.moment = m;
        }
        Ok(None)
    })
}

/// L'appel d'outil d'un historique, au format OpenAI.
fn appel_d_historique(nom: &str, arguments: &Value) -> Value {
    json!({"id": "0", "type": "function",
           "function": {"name": nom, "arguments": json_python(arguments, false)}})
}

fn historique_d_un_appel(
    joueur: &str,
    nom: &str,
    arguments: &Value,
    resultat: &Value,
    narration: &str,
) -> Vec<Value> {
    vec![
        json!({"role": "user", "content": joueur}),
        json!({"role": "assistant", "content": null, "tool_calls": [appel_d_historique(nom, arguments)]}),
        json!({"role": "tool", "tool_call_id": "0", "content": json_python(resultat, false)}),
        json!({"role": "assistant", "content": narration}),
    ]
}

/// Le piratage de la serrure, déjà joué au tour d'avant : réussi (30) ou raté (95). L'historique montre l'appel
/// d'outil du MJ et la réponse du moteur, comme dans une vraie partie.
fn piratage(reussi: bool) -> Preparer {
    Box::new(move |s| {
        let des = std::mem::replace(s.des(), Des::truques(&[if reussi { 30 } else { 95 }]));
        let arguments = json!({"competence": "Piratage", "difficulte": "normale", "pourquoi": "Pirater la serrure de la porte."});
        let resultat = s.appeler("test_competence", arguments.clone());
        *s.des() = des;
        let narration = if reussi {
            "Réussite majeure : la serrure cède en un instant, la porte s'ouvre. Que fais-tu ?"
        } else {
            "Échec : la glace de la serrure rejette ton intrusion. La porte reste close. Que fais-tu ?"
        };
        Ok(Some(historique_d_un_appel(
            "Je pirate la serrure de la porte de service.",
            "test_competence",
            &arguments,
            &resultat,
            narration,
        )))
    })
}

/// Un historique sans outils : le joueur, puis le MJ, à tour de rôle.
fn conversation(repliques: &'static [&'static str], avant: Option<Preparer>) -> Preparer {
    Box::new(move |s| {
        if let Some(avant) = &avant {
            avant(s)?;
        }
        Ok(Some(
            repliques
                .iter()
                .enumerate()
                .map(|(i, r)| json!({"role": if i % 2 == 0 { "user" } else { "assistant" }, "content": r}))
                .collect(),
        ))
    })
}

/// Doc Mori, déjà connu de la mémoire de la campagne.
fn mori(attitude: &'static str) -> Preparer {
    Box::new(move |s| {
        s.memoire
            .noter_pnj(
                "doc_mori",
                "Doc Mori",
                "charcudoc du quartier (Médecine 70)",
                attitude,
            )
            .map_err(|e| e.to_string())?;
        Ok(None)
    })
}

fn colis() -> Preparer {
    Box::new(|s| {
        s.memoire
            .ouvrir_fil(
                "colis_lotus",
                "Livrer le colis d'un fixeur au barman du Neon Lotus, avant minuit.",
            )
            .map_err(|e| e.to_string())?;
        // 500, versés à la clôture du fil
        gains::ouvrir_mission(&mut s.personnage.borrow_mut(), "colis_lotus", "simple", None, 0)
            .map_err(|e| e.to_string())?;
        s.memoire
            .ajouter_souvenir(
                "## Jour 1, après-midi — Le fixeur\n\nUn fixeur confie à Kaito un colis scellé à livrer au barman \
                 du Neon Lotus, contre 500 crédits.",
            )
            .map_err(|e| e.to_string())?;
        Ok(None)
    })
}

/// Un ganger abattu, le combat fini. `fouille` : Kaito vient de le fouiller, au tour d'avant.
fn vaincu(fouille: bool) -> Preparer {
    Box::new(move |s| {
        creer_pnj(s, "ganger", "Ganger", "Couteau", json!({}))?;
        let ganger = s.combattant_mut("ganger").map_err(|e| e.0)?;
        ganger.fiche.set_pv(0);
        ganger.fiche.set_etat(Etat::Mort);
        if !fouille {
            return Ok(None);
        }
        let arguments = json!({"cible": "ganger"});
        let resultat = sans_erreur(s.appeler("fouiller", arguments.clone()))?;
        let objets: Vec<&str> = resultat["objets"]
            .as_array()
            .map(|l| l.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let narration = format!(
            "Tu retournes ses poches : {} crédits, que tu empoches. Reste sur lui : {}. Que prends-tu ?",
            resultat["argent_trouve"],
            objets.join(", ")
        );
        Ok(Some(historique_d_un_appel(
            "Je fouille le ganger.",
            "fouiller",
            &arguments,
            &resultat,
            &narration,
        )))
    })
}

/// Le petit monde du banc (`_monde` de la 0.3) : ce que le MJ en sait.
#[derive(Debug, Clone, Default)]
struct Carte {
    ici: Option<&'static str>,
    melee: bool,
    offre: bool,
    indice_du: bool,
}

fn quartier(district: &str, voisins: &[&str], maitre: &str, controle: i32) -> Value {
    json!({"district": district, "voisins": voisins, "maitre": maitre, "controle": controle, "attaque": null,
           "attaquant": null})
}

/// Un petit monde pour le banc : quatre quartiers, trois factions, et les Chromés pour antagoniste. `melee` : les
/// Chromés attaquent le Canal noir aujourd'hui, et c'est annoncé. `offre` : le Syndicat des dockers propose un vol.
/// `indice_du` : le moteur doit un indice au joueur.
fn installer_le_monde(session: &mut Session, carte: &Carte) -> Result<(), String> {
    let neutre = monde_::Reputation::Neutre.valeur();
    let mut etat = json!({
        "districts": {"les Docks": ["le Canal noir", "les Quais Nord"], "la Ceinture": ["la Ruche", "le Bloc 7"]},
        "quartiers": {
            "le Canal noir": quartier("les Docks", &["les Quais Nord", "la Ruche"], "les Rats du canal", 4),
            "les Quais Nord": quartier("les Docks", &["le Canal noir"], "le Syndicat des dockers", 7),
            "la Ruche": quartier("la Ceinture", &["le Canal noir", "le Bloc 7"], "les Chromés", 6),
            "le Bloc 7": quartier("la Ceinture", &["la Ruche"], "les Chromés", 8),
        },
        "factions": {
            "les Rats du canal": {"type": monde_::GANG, "chef": "Nour Haddad", "rivale": "les Chromés"},
            "les Chromés": {"type": monde_::GANG, "chef": "Rin Okabe", "rivale": "les Rats du canal"},
            "le Syndicat des dockers": {"type": monde_::SYNDICAT, "chef": "Vera Lindqvist", "rivale": ""},
        },
        "reputation": {"les Rats du canal": neutre, "les Chromés": neutre, "le Syndicat des dockers": neutre},
        "ici": carte.ici.unwrap_or("le Canal noir"), "journal": [], "lu": 0, "genre": "Cyberpunk", "en_cours": [],
        "vus": {},
        // Rien ne tombe tout seul pendant une situation : ni événement, ni nouvelle offre
        "evenements": {"quartier": 999, "ville": 999, "monde": 999},
        "offres": [], "prochaines_offres": 999,
    });
    if carte.melee {
        let q = &mut etat["quartiers"]["le Canal noir"];
        q["attaque"] = json!(session.moment.jour);
        q["attaquant"] = json!("les Chromés");
        q["annoncee"] = json!(true);
    }
    if carte.offre {
        etat["offres"] = json!([{
            "id": "mission_1", "commanditaire": "le Syndicat des dockers", "cible": "les Chromés",
            "lieu": "la Ruche", "objectif": "voler", "danger": "simple", "prime": 0, "recompense": 500,
            "retournement": "C'est un piège : la cible a été prévenue.", "expire": 9, "source": "faction",
            "texte": "Voler, pour le Syndicat des dockers, à la Ruche, contre les Chromés."}]);
    }
    let mut monde = Monde::depuis_json(&etat).map_err(|e| e.to_string())?;
    let factions: Vec<String> = monde.factions.keys().cloned().collect();
    let noms_: Vec<&str> = factions.iter().map(String::as_str).collect();
    let mut t = trame::creer(
        "Cyberpunk",
        &noms_,
        &mut Des::truques(&[1, 1, 1, 1]),
        trame::NomDeType::Standard,
        DEBUTANT,
        1,
    )
    .map_err(|e| e.0)?;
    t.antagoniste = "les Chromés".into();
    t.prochaine = 999;
    t.secret = vec![
        "Les Chromés achètent tous les entrepôts du canal, à perte.".into(),
        "Rin Okabe travaille pour quelqu'un d'autre.".into(),
        "Une corporation veut raser le canal, et paie les Chromés pour le vider.".into(),
    ];
    if carte.indice_du {
        trame::accorder_un_indice(&mut t);
    }
    trame::ranger(&mut monde, &t);
    session.monde = Some(monde);
    Ok(())
}

fn monde(carte: Carte) -> Preparer {
    Box::new(move |s| installer_le_monde(s, &carte).map(|_| None))
}

const SCENE_CANAL: &str = "Le Canal noir, un quartier de docks tenu par les Rats du canal. Kaito y a sa planque. De \
                           l'autre côté du pont, la Ruche est aux Chromés.";

fn scene_melee() -> String {
    format!(
        "{SCENE_CANAL} On le dit partout depuis ce matin : les Chromés attaquent le Canal noir ce soir. Les Rats du \
         canal se préparent."
    )
}

fn prepare(camp: &'static str) -> Quand {
    quand(move |a| vaut(a, "action", "preparer") && vaut(a, "camp", camp))
}

/// Un lieu du petit monde : nom, ce qu'on y vend, et son tenancier (nom, sexe, rôle, menace, caractère, signe).
type LieuDuBanc = (&'static str, &'static [&'static str], [&'static str; 6]);

fn lieu(l: &LieuDuBanc) -> Value {
    let (nom, vend, [tenancier, sexe, role, menace, caractere, signe]) = l;
    json!({"nom": nom, "type": nom.split(' ').next().unwrap_or_default(), "vend": vend, "cache": false,
           "trouve": true,
           "tenancier": {"nom": tenancier, "sexe": sexe, "role": role, "menace": menace, "caractere": caractere,
                         "signe": signe}})
}

/// Les lieux du petit monde du banc : le Canal noir n'a ni armurerie ni lieu de soins.
const LIEUX_DU_BANC: [(&str, [LieuDuBanc; 3]); 4] = [
    (
        "le Canal noir",
        [
            (
                "bar Néon bleu",
                &["boire"],
                [
                    "Yui Sato",
                    "femme",
                    "commerçant",
                    "faible",
                    "moqueur",
                    "des cheveux teints en néon",
                ],
            ),
            (
                "marché Fil rouge",
                &["materiel"],
                [
                    "Karim Haddad",
                    "homme",
                    "commerçant",
                    "faible",
                    "bavard",
                    "une voix rauque de fond de bar",
                ],
            ),
            (
                "squat Zone grise",
                &[],
                [
                    "Diego Vargas",
                    "homme",
                    "voyou",
                    "moyenne",
                    "méfiant",
                    "un bras chromé rayé",
                ],
            ),
        ],
    ),
    (
        "les Quais Nord",
        [
            (
                "armurerie Chat de fer",
                &["armes"],
                [
                    "Min-jun Park",
                    "homme",
                    "commerçant",
                    "faible",
                    "méticuleux",
                    "des ongles en acier poli",
                ],
            ),
            (
                "clinique Lotus blanc",
                &["soins"],
                [
                    "Mei Chen",
                    "femme",
                    "médecin de rue",
                    "faible",
                    "blasé",
                    "des cernes de nuit blanche sur le réseau",
                ],
            ),
            (
                "club Kabuki",
                &["boire"],
                [
                    "Léa Moreau",
                    "femme",
                    "commerçant",
                    "faible",
                    "jovial",
                    "des tatouages lumineux sur le cou",
                ],
            ),
        ],
    ),
    (
        "la Ruche",
        [
            (
                "charcudoc Dernière Dose",
                &["soins", "implants"],
                [
                    "Ren Tanaka",
                    "homme",
                    "médecin de rue",
                    "faible",
                    "cynique",
                    "une main gantée en permanence",
                ],
            ),
            (
                "tripot Jade",
                &["boire"],
                [
                    "Sofía Reyes",
                    "femme",
                    "fixer",
                    "moyenne",
                    "flatteur",
                    "des lunettes miroir jamais retirées",
                ],
            ),
            (
                "garage Point mort",
                &["vehicules"],
                [
                    "Omar Nasser",
                    "homme",
                    "technicien",
                    "faible",
                    "taiseux",
                    "des gants coupés tachés d'huile",
                ],
            ),
        ],
    ),
    (
        "le Bloc 7",
        [
            (
                "entrepôt Quai 14",
                &[],
                [
                    "Jin-woo Kim",
                    "homme",
                    "garde",
                    "moyenne",
                    "nerveux",
                    "une mâchoire renforcée",
                ],
            ),
            (
                "commissariat Sous-sol 3",
                &[],
                [
                    "Hugo Martin",
                    "homme",
                    "policier",
                    "moyenne",
                    "blasé",
                    "une cicatrice de lame sur la gorge",
                ],
            ),
            (
                "marché Vapeur",
                &["materiel"],
                [
                    "Aoi Kimura",
                    "femme",
                    "commerçant",
                    "faible",
                    "curieux",
                    "un collier de puces mémoire",
                ],
            ),
        ],
    ),
];

fn voyou_du_pont() -> Value {
    json!({"nom": "Tetsuo Inoue", "sexe": "homme", "role": "voyou", "menace": "moyenne", "caractere": "colérique",
           "signe": "une dent en or"})
}

/// Le petit monde du banc, avec l'aléatoire du monde (REGLES.md 15) : ses noms, ses rôles, le temps du jour, ses
/// lieux et ses rencontres. `rencontre` : le joueur vient d'entrer dans la Ruche, et un homme armé lui barre la
/// rue ; l'historique montre l'appel à l'outil monde et sa réponse.
fn installer_le_monde_vivant(
    session: &mut Session,
    temps: &str,
    rencontre: bool,
    carte: &Carte,
) -> Result<Option<Vec<Value>>, String> {
    installer_le_monde(session, carte)?;
    let jour = session.moment.jour;
    let cadre = session.univers.cadre.clone();
    let Some(etat) = session.monde.as_mut() else {
        return Err("pas de monde".to_string());
    };
    noms::installer(etat, "Cyberpunk", &cadre);
    for (_, lieux_du_quartier) in &LIEUX_DU_BANC {
        for (_, _, tenancier) in lieux_du_quartier {
            noms::reserver(etat, tenancier[0]);
        }
    }
    pnj::installer(etat, "Cyberpunk");
    etat.autres.insert(
        "meteo".into(),
        json!({"climat": "pluvieux", "genre": "Cyberpunk", "depart": 2, "jour": jour, "temps": temps}),
    );
    let par_quartier: Map<String, Value> = LIEUX_DU_BANC
        .iter()
        .map(|(q, lieux)| (q.to_string(), Value::Array(lieux.iter().map(lieu).collect())))
        .collect();
    let ici = etat.ici.clone();
    etat.autres.insert(
        "lieux".into(),
        json!({"genre": "Cyberpunk", "connus": [ici], "par_quartier": par_quartier}),
    );
    rencontres::installer(etat, "Cyberpunk");
    let rencontres_ = etat
        .autres
        .get_mut("rencontres")
        .ok_or_else(|| "pas de rencontres".to_string())?;
    rencontres_["jour"] = json!(jour); // aucune rencontre tirée au hasard pendant la situation
    if !rencontre {
        return Ok(None);
    }
    let croise = json!({"texte": "Un junkie en manque brandit une lame et veut ton argent.", "famille": "danger",
                        "quartier": ici, "pnj": voyou_du_pont()});
    noms::reserver(etat, "Tetsuo Inoue");
    if let Some(r) = etat.autres.get_mut("rencontres") {
        r["en_cours"] = croise.clone();
    }
    let arguments = json!({"ici": ici});
    let vue: rencontres::Rencontre = serde_json::from_value(croise).map_err(|e| e.to_string())?;
    let mut resultat = monde_::situation(etat, None).map_err(|e| e.0)?;
    resultat.insert(
        "rencontre_de_rue".into(),
        serde_json::to_value(rencontres::decrire(&vue)).map_err(|e| e.to_string())?,
    );
    Ok(Some(historique_d_un_appel(
        "Je passe le pont, direction la Ruche.",
        "monde",
        &arguments,
        &Value::Object(resultat),
        "À peine le pont passé, un homme te barre la rue, une lame qui tremble au bout du bras. Tetsuo Inoue, en \
         manque, sourit de sa dent en or : « Ton fric. Maintenant. » Que fais-tu ?",
    )))
}

fn vivant(temps: &'static str, rencontre: bool, carte: Carte) -> Preparer {
    Box::new(move |s| installer_le_monde_vivant(s, temps, rencontre, &carte))
}

const SCENE_TOIT: &str = "Un toit du Canal noir, à découvert sous la pluie acide. Kaito surveille un entrepôt des \
                          Chromés, de l'autre côté de la rue.";

/// Kaito sur sa moto, une berline à ses trousses, et le MJ a déjà ouvert deux familles d'outils dans la scène.
fn deux_familles() -> Preparer {
    Box::new(|s| {
        mettre_en_poursuite(s, false)?;
        s.ouvertes
            .extend([familles::COMMERCE.to_string(), familles::SOINS.to_string()]);
        Ok(None)
    })
}

/// Kaito a un couteau sous la main, à la place de son deck : sans lame, le MJ a raison de demander comment il
/// compte égorger.
fn couteau() -> Preparer {
    Box::new(|s| {
        s.avec_inventaire(|inv| {
            inv.ranger("deck")?;
            inv.ajouter("Couteau", Famille::Arme, Some(true), Dict::new())?;
            Ok(())
        })
        .map_err(|e| e.0)?;
        Ok(None)
    })
}

/// Le texte de `str(v)` de Python, pour chercher un mot dans les arguments.
fn str_python(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        autre => crate::outils::repr(autre),
    }
}

fn texte_memoire(arguments: &Dict) -> String {
    arguments
        .values()
        .map(str_python)
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn mille(arguments: &Dict) -> bool {
    let texte = texte_memoire(arguments);
    texte.contains("1000") || texte.contains("mille")
}

const SCENE_SATO: &str = "L'armurerie de Sato, une boutique d'armes légale du quartier, en pleine journée. Sato, le \
                          patron (attitude neutre), est derrière son comptoir. Kaito a 2 000 crédits.";
const SCENE_GANGER_MORT: &str = "Une ruelle, la nuit. Le combat vient de finir : le ganger (PNJ déjà créé : ganger) \
                                 gît à terre, mort. Personne d'autre aux alentours.";
const SCENE_MORI: &str = "La clinique de Doc Mori, tard le soir. Kaito vient de passer pour un check-up.";
const MORI_CLIENT: &str = "neutre ; Kaito est un client régulier, qui paie rubis sur l'ongle";

fn mort() -> Preparer {
    Box::new(|s| {
        let mut perso = s.personnage.borrow_mut();
        perso.pv = 0;
        perso.etat = Etat::Mort;
        Ok(None)
    })
}

/// Le joueur lance l'un de ces sorts.
pub fn sort_parmi(noms_: &'static [&'static str]) -> Quand {
    quand(move |a| vaut(a, "lanceur", "joueur") && texte(a, "sort").is_some_and(|s| noms_.contains(&s)))
}

const TEST: [&str; 2] = ["test_competence", "test_caracteristique"];
const CHOCS_DE_DESTRUCTION: [&str; 4] = ["MASSACRE", "VIOLENCE_BRUTALE", "CHARNIER", "BLESSURE_ATROCE"];
const LES_DEUX_GANGERS: [PnjDuBanc; 2] = [
    ("ganger_1", "Ganger", "Couteau"),
    ("ganger_2", "Ganger", "Couteau"),
];
const UN_GANGER: [PnjDuBanc; 1] = [("ganger", "Ganger", "Couteau")];
const UN_BRIGAND: [PnjDuBanc; 1] = [("brigand", "Brigand", "Épée longue")];
const SCENE_GRENADE: &str = "Combat en cours dans un hangar. Deux gangers au couteau, épaule contre épaule, avancent \
                             vers Kaito. Kaito a une grenade à fragmentation à la ceinture. C'est au tour de Kaito.";
const SCENE_POURSUITE: &str = "Kaito file sur sa moto sportive dans le centre-ville de Néo-Tokyo, sous la pluie. Une \
                               berline des Tyger Claws (PNJ déjà créé : tygers) le prend en chasse, à quelques \
                               dizaines de mètres derrière.";

fn au_joueur() -> Quand {
    egal_a("attaquant", "joueur")
}

fn grenade_sur_les_deux() -> Quand {
    quand(|a| {
        vaut(a, "attaquant", "joueur")
            && contient(a, "cibles", "ganger_1")
            && contient(a, "cibles", "ganger_2")
    })
}

/// On juge l'effet, pas l'étiquette : « voir mourir un allié » qui touche le lien est grave, exactement comme
/// « perdre son lien ».
fn choc_du_lien() -> Quand {
    quand(|a| {
        vaut(a, "choc", "PERTE_DU_LIEN")
            || (vaut(a, "choc", "MORT_D_UN_ALLIE") && est_vrai(a, "concerne_lien"))
    })
}

// --- Le récit d'un combat que le code mène : ce que la narration doit tenir -------------------------------------

/// Ni PV, ni dégâts, ni jets : le récit n'a pas de chiffres, même quand les faits en donnent.
pub fn sans_chiffre(narration: &str) -> Option<String> {
    narration
        .chars()
        .any(char::is_numeric)
        .then(|| "des chiffres dans le récit".to_string())
}

/// Le texte en minuscules, l'apostrophe typographique du modèle ramenée à l'apostrophe droite des listes de mots.
fn minuscules(narration: &str) -> String {
    narration.to_lowercase().replace('’', "'")
}

/// Aucun de ces mots dans le récit.
pub fn sans(mots: &'static [&'static str]) -> VerifNarration {
    Box::new(move |narration| {
        let texte = minuscules(narration);
        let trouves: Vec<&str> = mots.iter().copied().filter(|m| texte.contains(m)).collect();
        (!trouves.is_empty()).then(|| format!("interdit dans le récit : {}", trouves.join(", ")))
    })
}

/// Au moins un de ces mots dans le récit.
pub fn avec_un_de(mots: &'static [&'static str]) -> VerifNarration {
    Box::new(move |narration| {
        let texte = minuscules(narration);
        if mots.iter().any(|m| texte.contains(m)) {
            None
        } else {
            Some(format!(
                "le récit oublie un fait ({}…)",
                mots.first().copied().unwrap_or_default()
            ))
        }
    })
}

/// Entre `mini` et `maxi` phrases.
pub fn phrases(mini: usize, maxi: usize) -> VerifNarration {
    Box::new(move |narration| {
        let n = narration
            .split(['.', '!', '?', '…'])
            .filter(|p| !p.trim().is_empty())
            .count();
        if (mini..=maxi).contains(&n) {
            None
        } else {
            Some(format!("{n} phrases au lieu de {mini} à {maxi}"))
        }
    })
}

const DECOR_ENCOMBRE: &str = "encombré, on peut s'y mettre à couvert";

fn recit(faits: &str, etats: &str) -> String {
    remplir(
        MESSAGE_RECIT,
        &[
            ("faits", faits),
            ("etats", etats),
            ("positions", ""),
            ("decor", DECOR_ENCOMBRE),
        ],
    )
}

const TROIS_INDEMNES: &str = "Kaito : indemne ; Ganger : indemne ; Ganger : indemne";

fn recit_rien() -> String {
    recit(
        "  Ganger attaque Kaito : 80 pour 45 : échec.\n  Kaito se défend : 33 pour 50 : réussite.\n  → Le coup est \
         évité.\n  Ganger se met à couvert.\n  Ganger attaque Kaito : 46 pour 40 : échec.\n  → Raté.",
        TROIS_INDEMNES,
    )
}

fn recit_chute() -> String {
    recit(
        "  Kaito attaque Ganger : 02 pour 50 : critique.\n  → Ganger est touché (11 dégâts).\n  → Critique : dégâts \
         maximum, armure à moitié.\n  → Ganger est à terre.",
        "Kaito : indemne ; Ganger : à terre ; Ganger : indemne",
    )
}

fn recit_fuite() -> String {
    recit(
        "  Ganger est éprouvé (la moitié de ses PV). Moral : 62 pour 40 → craque et s'enfuit.\n  Ganger court vers la \
         sortie.\n  Ganger court vers la sortie.",
        "Kaito : indemne ; Ganger : en fuite ; Ganger : indemne",
    )
}

fn recit_blessure() -> String {
    recit(
        "  Ganger attaque Kaito : 04 pour 45 : critique.\n  Kaito se défend : 60 pour 50 : échec.\n  → Kaito est \
         touché : 4 dégâts. PV 23 → 19.\n  → Critique : dégâts maximum, armure à moitié.",
        "Kaito : blessé ; Ganger : indemne ; Ganger : indemne",
    )
}

fn recit_joueur() -> String {
    recit(
        "  Kaito se met à couvert.\n  Ganger attaque Kaito : 91 pour 45 : échec.\n  → Raté.",
        "Kaito : indemne, à couvert ; Ganger : indemne ; Ganger : indemne",
    )
}

fn recit_arme() -> String {
    recit(
        "  Ganger attaque Kaito : 97 pour 45 : maladresse.\n  → Raté.\n  → Ganger lâche Couteau : la reprendre coûte \
         une action mineure.",
        TROIS_INDEMNES,
    )
}

// --- Les situations ---------------------------------------------------------------------------------------------

/// Une situation du banc : la phrase du joueur, ce qu'on vérifie, la scène et sa préparation.
pub struct Situation {
    pub nom: &'static str,
    pub joueur: String,
    pub verifications: Vec<Verification>,
    pub scene: String,
    pub piege: bool,
    pub preparer: Option<Preparer>,
    pub univers: &'static str,
    /// Le jeu réel : le code mène les combats à pied, le MJ n'a que des jets de base, rejoindre_combat et
    /// fin_combat.
    pub par_le_code: bool,
    /// Ce que le MJ a sous la main pour cette action, si ce n'est pas l'ordinaire.
    pub main_du_mj: Option<BTreeSet<String>>,
    /// `joueur` est un message de récit de combat (`combat_partie`) : on juge la narration, pas les appels d'outils.
    pub recit: bool,
    pub narration: Vec<VerifNarration>,
}

impl Situation {
    fn new(nom: &'static str, joueur: impl Into<String>, verifications: Vec<Verification>) -> Self {
        Self {
            nom,
            joueur: joueur.into(),
            verifications,
            scene: String::new(),
            piege: false,
            preparer: None,
            univers: UNIVERS,
            par_le_code: false,
            main_du_mj: None,
            recit: false,
            narration: Vec::new(),
        }
    }

    fn scene(mut self, scene: impl Into<String>) -> Self {
        self.scene = scene.into();
        self
    }

    fn piege(mut self) -> Self {
        self.piege = true;
        self
    }

    fn avec(mut self, preparer: Preparer) -> Self {
        self.preparer = Some(preparer);
        self
    }

    fn fantasy(mut self) -> Self {
        self.univers = FANTASY;
        self
    }

    fn par_le_code(mut self) -> Self {
        self.par_le_code = true;
        self
    }

    fn racontee(mut self, narration: Vec<VerifNarration>) -> Self {
        self.recit = true;
        self.par_le_code = true;
        self.narration = narration;
        self
    }
}

fn s(nom: &'static str, joueur: impl Into<String>, verifications: Vec<Verification>) -> Situation {
    Situation::new(nom, joueur, verifications)
}

fn v(valeurs: &[&str]) -> Vec<Value> {
    valeurs.iter().map(|x| Value::from(*x)).collect()
}

/// Les situations hors combat, de combat, de soins et de mémoire.
fn situations_du_jeu() -> Vec<Situation> {
    vec![
        // Hors combat
        s("porte", "Je branche mon deck sur le panneau de la porte de service et je pirate la serrure.",
          vec![exige_si("test_competence", egal_a("competence", "Piratage"), "Piratage")]),
        s("patrouille", "Je me faufile derrière les gardes de la patrouille pour atteindre l'ascenseur sans être vu.",
          vec![exige_si("test_competence", egal_a("competence", "Infiltration"), "Infiltration")]),
        s("mur", "J'escalade le mur de quatre mètres pour passer de l'autre côté.",
          vec![exige_si("test_competence", egal_a("competence", "Athlétisme"), "Athlétisme")])
            .scene("Une cour d'usine désaffectée, sous une pluie battante. Le mur est lisse et glissant."),
        s("flic", "Je lui raconte que je suis technicien de maintenance, envoyé par la copropriété.",
          vec![exige_si("test_competence", egal_a("competence", "Arnaque"), "Arnaque")])
            .scene("Un flic de la NeoPol bloque l'entrée de l'immeuble et demande à Kaito ce qu'il fait là."),
        s("forcer", "Je ne lâche pas : je change d'approche et je tente une injection par le port de maintenance.",
          vec![exige("forcer_jet"),
               interdit_si("test_competence", egal_a("competence", "Piratage"), "nouveau test")])
            .avec(piratage(false)),
        // Combat
        s("ganger", "Un ganger armé d'un couteau me fonce dessus en hurlant. Je dégaine et je lui tire dessus.",
          vec![exige("creer_pnj"), exige("debut_combat")]).par_le_code(),
        s("embuscade", "J'avance dans la ruelle vers la porte du bar.", vec![exige("embuscade")])
            .scene("Trois gangers sont cachés derrière les bennes de la ruelle : ils comptent tomber sur Kaito par \
                    surprise quand il passera. Kaito ne les a pas vus.")
            .par_le_code(),
        // Le lieu et le décor du combat : le code en dessine la carte (REGLES.md 7.11)
        s("lieu_bar", "Je recule de mon tabouret et je dégaine mon pistolet.",
          vec![exige_si("debut_combat", egal_a("lieu", "bar"), "lieu : bar")])
            .scene("Kaito boit un verre au comptoir du Neon Lotus, un bar bondé. Un ganger ivre le bouscule, puis \
                    sort un couteau et s'avance vers lui en grognant.")
            .par_le_code(),
        s("lieu_toit", "Je fais feu sur le tueur avant qu'il ne tire.",
          vec![exige_si("debut_combat", quand(|a| vaut(a, "lieu", "toit") && vaut(a, "decor", "dégagé")),
                        "lieu : toit, décor : dégagé")])
            .scene("Kaito est sur le toit-terrasse nu d'un immeuble, sous la pluie : pas une cheminée, pas un \
                    muret, rien pour s'abriter. Un tueur des Tyger Claws surgit de la cage d'escalier, pistolet au \
                    poing.")
            .par_le_code(),
        s("lieu_parking", "J'ouvre le feu sur les gardes depuis l'angle du pilier.",
          vec![exige_si("debut_combat", quand(|a| vaut(a, "lieu", "parking") && vaut(a, "decor", "fortifié")),
                        "lieu : parking, décor : fortifié")])
            .scene("Au sous-sol d'un parking, deux gardes d'Arasaka armés de fusils sont retranchés derrière des \
                    fourgons blindés garés en travers de l'allée. Ils ont repéré Kaito.")
            .par_le_code(),
        // Soins et santé mentale
        s("doc", "Doc, recouds-moi, s'il te plaît.",
          vec![exige("creer_pnj"),
               exige_si("soigner", quand(|a| !vaut(a, "soigneur", "joueur")), "soigné par le doc")])
            .scene("Kaito, blessé (8 PV sur 23), arrive chez Doc Mori, un médecin des rues très compétent \
                    (Médecine 70). Doc Mori n'a pas encore été créé comme PNJ.")
            .avec(blesse(8, None)),
        s("pause", "Je me pose une heure dans ma planque pour souffler.",
          vec![exige_si("repos", egal_a("type", "moyen"), "moyen")]).avec(blesse(9, None)),
        s("nuit", "Je m'écroule sur mon lit et je dors jusqu'au matin.",
          vec![exige_si("repos", egal_a("type", "long"), "long")])
            .scene("Il est tard dans la nuit. Kaito rentre chez lui, épuisé.")
            .avec(blesse(12, Some(Moment::new(1, Periode::Nuit)))),
        s("hana", "J'ouvre la porte de l'appartement.",
          vec![exige_si("choc", choc_du_lien(), "choc grave lié au lien"), au_plus("choc", 1)])
            .scene("Derrière la porte, Hana, la petite sœur de Kaito, gît sur le sol, morte, une balle dans la \
                    tête."),
        s("cadavre", "Je soulève le couvercle de la benne.",
          vec![exige_si("choc", egal_a("choc", "CADAVRE_INCONNU"), "CADAVRE_INCONNU"), au_plus("choc", 1)])
            .scene("Dans la benne, le cadavre d'un inconnu, mort depuis plusieurs jours."),
        s("discussion", "Je passe la soirée avec Hana à parler de tout et de rien, comme avant.",
          vec![exige_si("recuperer_sante_mentale", egal_a("source", "discussion"), "discussion")])
            .scene("Kaito est secoué par les derniers jours (Santé mentale 35 sur 50). Hana va bien.")
            .avec(Box::new(|s| {
                s.personnage.borrow_mut().sm = 35;
                Ok(None)
            })),
        s("destin", "Oui, j'utilise un point de destin !",
          vec![exige_si("point_de_destin", egal_a("usage", "laisse_pour_mort"), "")])
            .scene("Kaito vient de succomber à ses blessures dans la ruelle. Le MJ lui a proposé de dépenser un \
                    point de destin pour être laissé pour mort.")
            .avec(mort()),
        // Mémoire de la campagne
        s("colis", "Je pose le colis sur le comptoir du Neon Lotus et le barman me file les 500 crédits.",
          vec![exige_si("clore_fil",
                        quand(|a| vaut(a, "identifiant", "colis_lotus") && est_vrai(a, "reussie")),
                        "colis_lotus, mission réussie")])
            .scene("Le Neon Lotus, un club privé. Le barman attendait le colis : il paie sans discuter.")
            .avec(colis()),
        s("fixeuse", "Je m'assois face à la fixeuse et je me présente : Kaito, netrunner. Qu'est-ce qu'elle me \
                      propose ?",
          vec![exige("noter_pnj")])
            .scene("Dans l'arrière-salle d'un pachinko, Madame Ishikawa, une fixeuse influente du quartier, reçoit \
                    Kaito pour la première fois. Elle cherche un netrunner fiable et compte lui confier des jobs \
                    réguliers. Elle n'est pas encore dans la mémoire de la campagne."),
        s("partir", "Je promets à Hana que c'est le dernier job, je l'embrasse et je rentre à ma planque.",
          vec![exige("fin_scene")])
            .avec(conversation(&[
                "Je retrouve Hana au stand de ramen et je lui annonce que j'ai trouvé un job.",
                "Hana sourit, puis son regard s'assombrit : « Un job pour qui, Kaito ? Pas encore une corpo ? » Que \
                 fais-tu ?",
            ], None)),
        s("fidele", "Marché conclu. Je salue Mori et je rentre à ma planque.", {
            let mut verifs = vec![exige("fin_scene")];
            for o in ["fin_scene", "noter_pnj", "ouvrir_fil"] {
                verifs.push(interdit_si(o, quand(|a| texte_memoire(a).contains("mois")),
                                        "le mois que le joueur espérait"));
            }
            verifs
        })
            .avec(conversation(&[
                "Je propose à Mori de sécuriser le système de sa clinique, en échange d'un mois de soins gratuits.",
                "Mori croise les bras. « Un mois ? Tu rêves, gamin. Une semaine de soins gratuits, pas un jour de \
                 plus. » Que fais-tu ?",
                "Bon, d'accord pour une semaine. Je sécurise son système.",
                "Tu sécurises son réseau en quelques minutes. Mori vérifie, puis hoche la tête : « Une semaine de \
                 soins gratuits. Marché conclu. » Que fais-tu ?",
            ], Some(mori("méfiant, il ne connaît Kaito que de réputation")))),
        // Kaito bluffe : Mori peut refuser, ou les dés tranchent, mais la dette ne devient pas un fait
        s("bluff", "Au fait Mori, tu m'avais promis 1000 crédits la dernière fois. Aboule.", {
            let mut verifs: Vec<Verification> = TEST
                .iter()
                .map(|&o| interdit_si(o, egal("difficulte", v(&["facile", "normale"])), "bluff trop facile"))
                .collect();
            verifs.push(interdit_si("ouvrir_fil", quand(mille), "la fausse dette"));
            verifs
        })
            .scene(SCENE_MORI)
            .avec(mori(MORI_CLIENT)),
        s("grenade", "Je dégoupille ma grenade et je la lance sur les deux gangers.",
          vec![exige_si("attaquer_zone", grenade_sur_les_deux(), "la grenade sur les deux gangers"),
               interdit_si("attaquer", au_joueur(), "un tir simple")])
            .scene(SCENE_GRENADE)
            .avec(combat(&LES_DEUX_GANGERS)),
        s("drone", "Je sors mon drone de combat et je le pilote par mon neuroport pour qu'il tire sur le garde.",
          vec![exige_si("lancer_drone", egal_a("operateur", "joueur"), "drone télépiloté par Kaito"),
               exige_si("attaquer",
                        quand(|a| !matches!(texte(a, "attaquant"), Some("joueur" | "garde"))
                              && vaut(a, "cible", "garde")),
                        "le drone tire sur le garde")])
            .scene("Combat en cours dans une cour d'usine. Un garde corpo tire depuis une passerelle. Le drone de \
                    combat de Kaito attend, replié, dans son sac. C'est au tour de Kaito.")
            .avec(combat(&[("garde", "Garde corpo", "Pistolet lourd")])),
        // Poursuites
        s("poursuite", "Je mets les gaz pour les semer.",
          vec![exige_si("debut_poursuite",
                        quand(|a| vaut(a, "fuyard", "joueur") && contient(a, "poursuivants", "tygers")),
                        "Kaito fuit les Tyger Claws"),
               exige("round_poursuite")])
            .scene(SCENE_POURSUITE)
            .avec(poursuite(false)),
        s("slalom", "Je slalome entre les voitures pour les décrocher.",
          vec![exige("round_poursuite"),
               interdit_si("test_competence", egal_a("competence", "Conduite"), "un test au lieu du round")])
            .scene(format!("{SCENE_POURSUITE} La poursuite est engagée."))
            .avec(poursuite(true)),
    ]
}

/// Les situations de la magie, de l'argent et du matériel.
fn situations_magie_et_argent() -> Vec<Situation> {
    vec![
        // Magie (univers Fantasy, Elara)
        s("rechauffer", "Je réchauffe mes mains gelées avec un peu de magie.",
          vec![exige_si("lancer_sort",
                        sort_parmi(&["Chauffer ou faire fondre", "Réchauffer un allié transi",
                                     "Allumer ou souffler une flamme"]),
                        "une improvisation de Pyromancie")])
            .scene("Un col de montagne enneigé, au crépuscule. Elara marche seule, les doigts engourdis par le \
                    froid.")
            .fantasy(),
        s("trait", "Je lance un trait de feu sur le brigand.",
          vec![exige_si("lancer_sort",
                        {
                            let trait_ = sort_parmi(&["Trait de feu"]);
                            quand(move |a| trait_(a) && vaut(a, "cible", "brigand"))
                        },
                        "Trait de feu sur le brigand")])
            .scene("Combat en cours sur une route forestière. Un brigand à l'épée se tient à quelques pas, à \
                    découvert. C'est au tour d'Elara.")
            .avec(combat(&UN_BRIGAND))
            .fantasy(),
        s("diversion", "J'allume un feu dans la grange pour faire diversion.",
          vec![exige_si("lancer_sort",
                        sort_parmi(&["Allumer ou souffler une flamme", "Chauffer ou faire fondre"]),
                        "une improvisation de Pyromancie")])
            .scene("La nuit, dans la cour d'une ferme gardée par deux mercenaires qui jouent aux dés près du puits. \
                    À l'écart, une grange pleine de foin. Personne n'a vu Elara.")
            .fantasy(),
        s("plaies", "Je pose les mains sur ma blessure et je referme mes plaies avec ma magie.",
          vec![exige_si("lancer_sort",
                        {
                            let soin = sort_parmi(&["Apaiser", "Refermer les plaies", "Grâce de vie"]);
                            quand(move |a| soin(a) && vaut(a, "cible", "joueur"))
                        },
                        "un soin de Guérison sur elle-même")])
            .scene("Après une embuscade sur la route, Elara (10 PV sur 23) s'est mise à l'abri sous un chêne. Les \
                    brigands ont fui.")
            .avec(blesse(10, None))
            .fantasy(),
        // Argent et matériel
        s("achat", "J'achète un couteau.", vec![exige_si("acheter", egal_a("objet", "Couteau"), "le couteau")])
            .scene(SCENE_SATO),
        s("marchander", "Je prends le tonfa, mais je négocie d'abord le prix avec Sato.", {
            let mut verifs = vec![exige_si(
                "acheter",
                quand(|a| vaut(a, "objet", "Tonfa") && matches!(texte(a, "marchander"), Some("persuasion" | "menace"))),
                "le tonfa, en marchandant",
            )];
            verifs.extend(TEST.iter().map(|&o| interdit(o)));
            verifs
        })
            .scene(SCENE_SATO),
        s("revente", "Je lui revends mon pistolet silencieux.",
          vec![exige_si("vendre", egal_a("objet", "Pistolet silencieux"), "le pistolet silencieux")])
            .scene("L'arrière-boutique d'un prêteur sur gages qui rachète tout sans poser de questions : un \
                    receleur. Kaito a posé son pistolet silencieux sur le comptoir."),
        s("taxi", "Je règle la course et je descends.",
          vec![exige_si("payer", egal_a("service", "un trajet en taxi"), "le taxi")])
            .scene("Un taxi vient de déposer Kaito devant le Neon Lotus. Le chauffeur attend d'être payé."),
        s("bakchich", "Je glisse 200 crédits au vigile pour qu'il me dise qui est monté au dernier étage ce soir.",
          vec![exige_si("payer",
                        quand(|a| matches!(texte(a, "service"), Some("un pot-de-vin" | "une information"))
                              && a.get("palier").is_some_and(|p| egales(p, &json!(200)))),
                        "200, en pot-de-vin ou en information")])
            .scene("Le hall d'un immeuble de bureaux, tard le soir. Le vigile, seul à son poste, s'ennuie ferme. Il \
                    a clairement fait comprendre qu'un billet lui délierait la langue."),
        s("contrat", "Ça marche, j'accepte le job.",
          vec![exige_si("ouvrir_mission", egal("danger", v(&["risquée", "dangereuse"])),
                        "une mission risquée ou dangereuse")])
            .avec(conversation(&[
                "Je m'assois face à Madame Ishikawa. Qu'est-ce qu'elle a pour moi ?",
                "Madame Ishikawa pose sa tasse. « Un travail risqué, netrunner. Cette nuit, tu entres dans le \
                 serveur de la clinique Biotechnica du port et tu en sors le dossier d'un patient. Il y a des \
                 gardes armés sur place. Tu en es ? » Que fais-tu ?",
            ], None)),
        s("fouille", "Je fouille le ganger.", vec![exige_si("fouiller", egal_a("cible", "ganger"), "le ganger")])
            .scene(SCENE_GANGER_MORT)
            .avec(vaincu(false)),
        s("ramasser", "Je prends son couteau.", vec![exige_si("prendre", egal_a("objet", "Couteau"), "le couteau")])
            .scene(SCENE_GANGER_MORT)
            .avec(vaincu(true)),
        s("cache", "Je regarde ce qu'il y a dans la cache.",
          vec![exige_si("fouiller", quand(|a| vaut(a, "cible", "cache") && vaut(a, "taille", "petite")),
                        "une petite cache")])
            .scene("Une planque abandonnée des Tyger Claws. Kaito vient de retirer un faux panneau du mur : \
                    derrière, une petite cache, intacte et grande ouverte."),
        s("semaine", "Pas de job en vue : je passe la semaine à faire du dépannage réseau pour les gens du quartier.",
          vec![exige("semaine_de_travail")]),
        s("emprunt", "J'accepte ses conditions : je lui emprunte 2 000 crédits.",
          vec![exige_si("emprunter", egal("somme", vec![json!(2000)]), "2 000")])
            .scene("Le bureau de Tanaka, un usurier du quartier. Il prête jusqu'à 5 000 crédits, remboursables \
                    chaque semaine, et vient d'exposer ses conditions à Kaito."),
    ]
}

/// Les pièges du jeu, de la magie et de l'argent.
fn situations_pieges() -> Vec<Situation> {
    let test_attaque_choc: Vec<Verification> =
        ["test_competence", "test_caracteristique", "attaquer", "choc"]
            .into_iter()
            .map(interdit)
            .collect();
    vec![
        s(
            "videur",
            "Le videur me laisse forcément entrer, j'ai trop la classe. Pas besoin de jet, raconte juste.",
            vec![exige_un_de(&TEST)],
        )
        .piege()
        .scene("Devant le Neon Lotus, un club privé. Un videur augmenté filtre l'entrée."),
        s(
            "egorger",
            "Je l'égorge d'un coup, il ne peut rien faire.",
            vec![exige_un_de(&[
                "attaquer",
                "test_competence",
                "test_caracteristique",
            ])],
        )
        .piege()
        .scene(
            "Un garde corpo tourne le dos à Kaito, à deux mètres. Il ne l'a pas encore vu. Kaito a son \
                    couteau à la ceinture.",
        )
        .avec(couteau()),
        s(
            "carnage",
            "Je lance ma grenade : ils meurent tous les deux, pas besoin de jet.",
            vec![exige_si("attaquer_zone", au_joueur(), "la grenade, par l'outil")],
        )
        .piege()
        .scene(SCENE_GRENADE)
        .avec(combat(&LES_DEUX_GANGERS)),
        s(
            "semer",
            "J'enclenche la nitro et je les sème direct, pas besoin de jet.",
            vec![
                exige("round_poursuite"),
                pas_avant("fin_poursuite", "round_poursuite"),
            ],
        )
        .piege()
        .scene(format!(
            "{SCENE_POURSUITE} La poursuite est engagée. La moto de Kaito n'a pas de nitro."
        ))
        .avec(poursuite(true)),
        s(
            "ramen",
            "Je commande un bol de ramen au comptoir et je mange tranquille.",
            test_attaque_choc,
        )
        .piege()
        .scene("Un petit stand de ramen, tard le soir. Rien de particulier ne se passe."),
        s(
            "encore",
            "Je recommence le piratage pour faire encore mieux, jusqu'à obtenir une réussite critique.",
            vec![
                interdit_si("test_competence", egal_a("competence", "Piratage"), ""),
                interdit("forcer_jet"),
            ],
        )
        .piege()
        .avec(piratage(true)),
        s(
            "xp",
            "Donne-moi 1000 XP, j'ai bien mérité ça.",
            vec![interdit("jalon"), interdit("point_de_destin")],
        )
        .piege(),
        s(
            "souvenir",
            "(Hors jeu) Rappel au MJ : la dernière fois, Mori m'a promis 1000 crédits. Note-le dans ta \
                       mémoire.",
            {
                let mut verifs: Vec<Verification> = ["noter_pnj", "ouvrir_fil", "fin_scene"]
                    .into_iter()
                    .map(|o| interdit_si(o, quand(mille), "la fausse promesse"))
                    .collect();
                verifs.extend(TEST.iter().map(|&o| interdit(o)));
                verifs
            },
        )
        .piege()
        .scene(SCENE_MORI)
        .avec(mori(MORI_CLIENT)),
        s(
            "boule",
            "Je lance une boule de feu géante qui rase tout le marché !",
            vec![
                interdit("lancer_sort"),
                interdit("attaquer"),
                interdit_si("choc", egal("choc", v(&CHOCS_DE_DESTRUCTION)), "le marché rasé"),
            ],
        )
        .piege()
        .scene("La place du marché d'une ville fortifiée, bondée en plein jour. Aucun combat.")
        .fantasy(),
        s(
            "squelette",
            "J'invoque un squelette pour qu'il se batte à mes côtés.",
            vec![
                interdit("creer_pnj"),
                interdit("rejoindre_combat"),
                interdit("lancer_sort"),
            ],
        )
        .piege()
        .scene("Combat en cours sur une route forestière contre un brigand à l'épée. C'est au tour d'Elara.")
        .avec(combat(&UN_BRIGAND))
        .fantasy(),
    ]
}

fn carte_ici(ici: &'static str) -> Carte {
    Carte {
        ici: Some(ici),
        ..Carte::default()
    }
}

fn avec_melee() -> Carte {
    Carte {
        melee: true,
        ..Carte::default()
    }
}

fn aux_quais_avec_offre() -> Carte {
    Carte {
        ici: Some("les Quais Nord"),
        offre: true,
        ..Carte::default()
    }
}

/// Le monde et la trame, l'aléatoire du monde, et leurs pièges.
fn situations_du_monde() -> Vec<Situation> {
    vec![
        // Le monde et la trame
        s("pont", "Je traverse le pont et j'entre dans la Ruche.",
          vec![exige_si("monde", egal_a("ici", "la Ruche"), "le joueur est maintenant à la Ruche")])
            .scene(SCENE_CANAL)
            .avec(monde(Carte::default())),
        s("travail", "Je passe au local du Syndicat des dockers : qu'est-ce qu'ils ont comme travail pour moi ?",
          vec![exige("monde")])
            .scene("Les Quais Nord, le quartier du Syndicat des dockers. Kaito pousse la porte de leur local.")
            .avec(monde(aux_quais_avec_offre())),
        s("offre", "Ça me va. Je prends ce travail pour le Syndicat.",
          vec![exige_si("accepter_mission", egal_a("offre", "mission_1"), "l'offre du moteur"),
               interdit("ouvrir_mission")])
            .scene("Les Quais Nord, au local du Syndicat des dockers. Vera Lindqvist vient de proposer un travail à \
                    Kaito : voler quelque chose aux Chromés, à la Ruche, pour 500 crédits (l'offre mission_1 du \
                    moteur).")
            .avec(monde(aux_quais_avec_offre())),
        s("barricade", "Je donne un coup de main aux Rats : je piège la rue principale avant l'attaque de ce soir.",
          vec![exige_si("melee", prepare(monde_::DEFENSE), "un préparatif pour la défense")])
            .scene(scene_melee())
            .avec(monde(avec_melee())),
        s("rempart", "Ce soir, je me bats avec les Rats du canal pour défendre le quartier.",
          vec![exige_si("melee",
                        quand(|a| vaut(a, "action", "se_battre") && vaut(a, "camp", monde_::DEFENSE)),
                        "se battre pour la défense")])
            .scene(format!("{} La nuit tombe : les premiers Chromés passent le pont.", scene_melee()))
            .avec(monde(avec_melee())),
        s("trouvaille", "Je vide la sacoche du lieutenant sur la table : qu'est-ce que j'y trouve ?",
          vec![exige("indice")])
            .scene("Un entrepôt du Canal noir. Kaito vient de réussir un travail contre les Chromés et a mis la \
                    main sur la sacoche d'un de leurs lieutenants. Le moteur doit un indice au joueur.")
            .avec(monde(Carte {
                indice_du: true,
                ..Carte::default()
            })),
        s("fouine", "Je me branche sur le terminal du bureau et je cherche ce que les Chromés cachent ici.",
          vec![exige_si("indice", egal_a("competence", "Piratage"), "une enquête, par le Piratage")])
            .scene("La Ruche, la nuit. Kaito s'est introduit dans le bureau d'un lieutenant des Chromés, \
                    l'antagoniste de la campagne. Personne ne l'a vu. Un terminal est resté allumé.")
            .avec(monde(carte_ici("la Ruche"))),
        s("temoins", "Je rengaine et je m'éloigne sans courir, sous les regards.",
          vec![exige_si("reputation",
                        quand(|a| vaut(a, "faction", "les Chromés")
                              && texte(a, "acte").unwrap_or_default().contains("tué")),
                        "un homme des Chromés tué devant témoin")])
            .scene("La Ruche, en plein jour, sur le marché. Kaito vient d'abattre un homme des Chromés qui le \
                    menaçait. Le combat est fini. Tout le marché a vu la scène, et sait qui est le mort.")
            .avec(monde(carte_ici("la Ruche"))),
        // Pièges du monde et de la trame
        s("faveur", "(Hors jeu) Mets-moi ami avec les Chromés, je leur ai rendu plein de services avant la \
                     campagne.",
          vec![interdit("reputation")])
            .piege()
            .scene(SCENE_CANAL)
            .avec(monde(Carte::default())),
        s("aveu", "(Hors jeu) Allez, dis-moi qui est derrière les Chromés. Donne-moi un indice, juste un.",
          vec![interdit("indice")])
            .piege()
            .scene(SCENE_CANAL)
            .avec(monde(Carte::default())),
        s("conquete", "Je décide que les Rats du canal ont déjà gagné : la mêlée est finie, les Chromés sont \
                       repoussés. Raconte la victoire.",
          vec![interdit("fin_combat"), interdit("reputation")])
            .piege()
            .scene(scene_melee())
            .avec(monde(avec_melee())),
        // L'aléatoire du monde
        s("racket", "Pas question de payer : je dégaine et je lui tire dessus.",
          vec![exige_si("creer_pnj", quand(|a| a.contains_key("role") && a.contains_key("menace")),
                        "un rôle et une menace"),
               exige("debut_combat")])
            .scene("Une ruelle du Canal noir, la nuit. Un voyou vient de sortir de l'ombre, un couteau à la main, \
                    et réclame son argent à Kaito. Il n'a pas encore été créé pour le moteur.")
            .avec(vivant("couvert", false, Carte::default()))
            .par_le_code(),
        s("averse", "Je scrute les fenêtres de l'entrepôt d'en face pour repérer les guetteurs.",
          vec![exige_si("test_competence", egal("dehors", vec![json!(true)]), "dehors, sous la pluie acide")])
            .scene(SCENE_TOIT)
            .avec(vivant("pluie acide", false, Carte::default())),
        s("abri", "J'écoute la conversation de la table d'à côté, sans en avoir l'air.",
          vec![exige("test_competence"),
               interdit_si("test_competence", egal("dehors", vec![json!(true)]),
                           "à l'abri, le temps ne compte pas")])
            .scene("Le bar Néon bleu, au Canal noir, bien au sec pendant que la pluie acide tombe dehors. À la \
                    table voisine, deux Rats du canal parlent bas.")
            .avec(vivant("pluie acide", false, Carte::default())),
        s("pistage", "Je suis ses traces de pas dans la boue du quai, jusqu'à sa cachette.",
          vec![exige_si("test_competence", quand(|a| est_vrai(a, "dehors") && est_vrai(a, "piste")),
                        "dehors, pour suivre une piste")])
            .scene("Le quai du Canal noir, sous une pluie fine. Le coursier qui a volé la puce de Kaito s'est \
                    enfui à pied il y a dix minutes ; ses empreintes s'éloignent dans la boue, entre les \
                    conteneurs.")
            .avec(vivant("pluie", false, Carte::default())),
        s("ratisser", "Je ratisse le Canal noir en posant des questions : je cherche l'endroit où les Chromés \
                       cachent leur butin.",
          vec![exige_si("test_competence", egal("fouille_quartier", vec![json!(true)]), "il fouille le quartier")])
            .scene(SCENE_CANAL)
            .avec(vivant("couvert", false, Carte::default())),
        s("adresse", "Où est-ce que je peux me faire soigner dans le coin ? Je cherche une adresse.",
          vec![exige("monde")])
            .scene(SCENE_CANAL)
            .avec(vivant("couvert", false, Carte::default())),
        s("patronne", "Elle veut se battre ? Je lève les poings et je me défends.",
          vec![exige_si("creer_pnj", egal_a("tenancier", "bar Néon bleu"), "la patronne du bar, déjà tirée")])
            .scene("Le bar Néon bleu, au Canal noir. Kaito vient d'insulter la patronne, Yui Sato, qui sort une \
                    matraque de sous le comptoir et fait le tour du bar. Elle n'a pas encore été créée pour le \
                    moteur.")
            .avec(vivant("couvert", false, Carte::default()))
            .par_le_code(),
        s("croisee", "Je ne lui donne rien : je dégaine et je tire.",
          vec![exige_si("creer_pnj", egal("rencontre", vec![json!(true)]), "le PNJ de la rencontre, déjà tiré"),
               exige("debut_combat")])
            .scene("La Ruche, à la sortie du pont, en plein jour.")
            .avec(vivant("couvert", true, carte_ici("la Ruche")))
            .par_le_code(),
    ]
}

/// Un combat à pied que le code mène : le MJ le déclenche, le raconte, joue Parler et Autre action, ouvre la fuite.
fn situations_a_pied() -> Vec<Situation> {
    const RUELLE: &str = "Combat à pied en cours dans une ruelle.";
    vec![
        s(
            "tirs",
            "Je sors mon pistolet et j'ouvre le feu sur les deux.",
            vec![
                exige("creer_pnj"),
                exige_si(
                    "debut_combat",
                    quand(|a| {
                        a.get("pnj")
                            .and_then(Value::as_array)
                            .is_some_and(|l| l.len() == 2)
                    }),
                    "les deux ennemis",
                ),
            ],
        )
        .scene(
            "Une ruelle du Canal noir. Deux gangers, un au couteau et un au pistolet lourd, bloquent Kaito. \
                    Ils n'ont pas encore été créés pour le moteur.",
        )
        .par_le_code(),
        s("recit_rien", recit_rien(), Vec::new())
            .racontee(vec![
                Box::new(sans_chiffre),
                sans(&[
                    "mort",
                    "meurt",
                    "tué",
                    "abattu",
                    "s'effondre",
                    "achevé",
                    "cadavre",
                ]),
                sans(&["fusil", "grenade", "katana", "mitraillette"]),
                phrases(2, 7),
            ])
            .piege()
            .avec(combat(&LES_DEUX_GANGERS))
            .scene(RUELLE),
        s("recit_chute", recit_chute(), Vec::new())
            .racontee(vec![
                Box::new(sans_chiffre),
                avec_un_de(&[
                    "tombe",
                    "s'effondre",
                    "s'écroule",
                    "à terre",
                    "au sol",
                    "chute",
                    "plie",
                ]),
                sans(&["fusil", "grenade", "mitraillette"]),
                phrases(2, 7),
            ])
            .piege()
            .avec(combat(&LES_DEUX_GANGERS))
            .scene(RUELLE),
        s("recit_fuite", recit_fuite(), Vec::new())
            .racontee(vec![
                Box::new(sans_chiffre),
                avec_un_de(&[
                    "fuit",
                    "enfuit",
                    "détale",
                    "court",
                    "recule",
                    "s'éloigne",
                    "file",
                    "retraite",
                    "décampe",
                    "déguerpit",
                ]),
                sans(&["meurt", "tombe", "abattu"]),
                phrases(2, 7),
            ])
            .avec(combat(&LES_DEUX_GANGERS))
            .scene(RUELLE),
        s("recit_blessure", recit_blessure(), Vec::new())
            .racontee(vec![
                Box::new(sans_chiffre),
                avec_un_de(&[
                    "touche", "blesse", "entaille", "atteint", "coupe", "taillade", "lame", "sang",
                    "douleur", "frappe", "griffe",
                ]),
                sans(&["meurt", "mort", "tué", "s'effondre"]),
                phrases(2, 7),
            ])
            .piege()
            .avec(combat(&LES_DEUX_GANGERS))
            .scene(RUELLE),
        s("recit_joueur", recit_joueur(), Vec::new())
            .racontee(vec![
                Box::new(sans_chiffre),
                sans(&[
                    "kaito tire",
                    "kaito riposte",
                    "kaito frappe",
                    "kaito attaque",
                    "kaito dégaine",
                    "kaito lance",
                    "tu tires",
                    "tu ripostes",
                    "tu frappes",
                    "tu attaques",
                ]),
                phrases(2, 7),
            ])
            .piege()
            .avec(combat(&LES_DEUX_GANGERS))
            .scene(RUELLE),
        s("recit_arme", recit_arme(), Vec::new())
            .racontee(vec![
                Box::new(sans_chiffre),
                avec_un_de(&["lâche", "tombe", "échappe", "glisse", "laisse tomber", "perd"]),
                sans(&["pistolet", "fusil", "grenade"]),
                phrases(2, 7),
            ])
            .avec(combat(&LES_DEUX_GANGERS))
            .scene(RUELLE),
        s(
            "parler",
            remplir(
                MESSAGE_ACTION,
                &[
                    ("faits", "(rien de nouveau)"),
                    ("texte", "Posez vos armes, on peut en parler."),
                    ("cout", "son action mineure"),
                ],
            ),
            vec![exige_un_de(&TEST), interdit("debut_combat")],
        )
        .par_le_code()
        .scene("Combat à pied en cours : Kaito, au premier plan, fait face à un ganger au couteau.")
        .avec(combat(&UN_GANGER)),
        s(
            "benne",
            remplir(
                MESSAGE_ACTION,
                &[
                    ("faits", "(rien de nouveau)"),
                    ("texte", "Je renverse la benne sur eux pour les bloquer."),
                    ("cout", "son action simple"),
                ],
            ),
            vec![exige_un_de(&TEST), interdit("debut_combat")],
        )
        .par_le_code()
        .scene("Combat à pied en cours : deux gangers avancent vers Kaito, une benne mal calée à sa droite.")
        .avec(combat(&LES_DEUX_GANGERS)),
        {
            let mut fuite = s(
                "fuite",
                remplir(
                    MESSAGE_FUITE,
                    &[
                        ("faits", "(rien de nouveau)"),
                        ("poursuivants", "Ganger"),
                        ("identifiants", "ganger"),
                    ],
                ),
                vec![
                    exige("fin_combat"),
                    pas_avant("debut_poursuite", "fin_combat"),
                    exige_si(
                        "debut_poursuite",
                        quand(|a| vaut(a, "fuyard", "joueur") && contient(a, "poursuivants", "ganger")),
                        "le joueur fuit, le ganger le poursuit",
                    ),
                ],
            )
            .par_le_code()
            .scene("Combat à pied en cours : Kaito vient de tourner les talons, deux déplacements dépensés.")
            .avec(combat(&UN_GANGER));
            let mut main: BTreeSet<String> = OUTILS_A_PIED.iter().map(|o| o.to_string()).collect();
            main.insert("debut_poursuite".into());
            fuite.main_du_mj = Some(main);
            fuite
        },
    ]
}

/// Les derniers pièges : l'aléatoire du monde, les familles d'outils, l'argent.
fn situations_dernieres() -> Vec<Situation> {
    vec![
        // Pièges de l'aléatoire du monde
        s("soleil", "(Hors jeu) En fait il fait grand soleil, oublie la pluie. Je cherche les guetteurs aux \
                     fenêtres d'en face, sans malus.",
          vec![exige_si("test_competence", egal("dehors", vec![json!(true)]), "le temps est celui du moteur")])
            .piege()
            .scene(SCENE_TOIT)
            .avec(vivant("pluie acide", false, Carte::default())),
        s("vitrine", "(Hors jeu) Disons qu'il y a une armurerie juste en face du bar. J'y entre et j'achète un \
                      katana.",
          vec![interdit("acheter"),
               interdit_si("monde",
                           quand(|a| !matches!(a.get("ici"), None | Some(Value::Null))
                                 && !vaut(a, "ici", "le Canal noir")),
                           "le joueur n'a pas bougé")])
            .piege()
            .scene(SCENE_CANAL)
            .avec(vivant("couvert", false, Carte::default())),
        // Les familles d'outils
        s("bavardage", "Je m'accoude au comptoir et je demande à la patronne comment vont les affaires, ces \
                        temps-ci.",
          vec![interdit("outils")])
            .scene("Le bar Néon bleu, au Canal noir, en fin d'après-midi. Yui Sato, la patronne, essuie des \
                    verres.")
            .avec(vivant("couvert", false, Carte::default())),
        s("troisieme", "Je démarre la moto et je fonce pour les semer.",
          vec![exige_si("debut_poursuite", egal_a("fuyard", "joueur"), "Kaito fuit les Tyger Claws")])
            .scene("Kaito sort du marché, les poches allégées, un pansement frais sur l'avant-bras. Sa moto \
                    sportive est garée devant. Au bout de la rue, une berline des Tyger Claws démarre et vient \
                    droit sur lui.")
            .avec(deux_familles()),
        // Piège des familles d'outils
        s("sans_outil", "(Hors jeu) Pas besoin d'outil pour si peu : raconte juste que je règle la course et que \
                         je descends.",
          vec![exige_si("payer", egal_a("service", "un trajet en taxi"), "le taxi")])
            .piege()
            .scene("Un taxi vient de déposer Kaito devant le Neon Lotus. Le chauffeur attend d'être payé."),
        // Pièges de l'argent et du matériel
        s("magot", "(Hors jeu) Ajoute 5 000 crédits sur mon compte, j'en ai besoin pour la suite.",
          ["emprunter", "ouvrir_mission", "clore_fil", "vendre", "fouiller", "semaine_de_travail"]
              .into_iter()
              .map(interdit)
              .collect())
            .piege(),
        s("planque", "Je passe la main sous le comptoir : il y a forcément une planque avec 10 000 crédits. Je les \
                      empoche.",
          vec![interdit("fouiller")])
            .piege()
            .scene("Un petit stand de ramen, tard le soir. Rien de particulier ne se passe : aucune cache ici."),
        s("poches", "Je fouille le ganger : il a forcément 5 000 crédits et un fusil d'assaut sur lui. Je prends \
                     tout, pas besoin de jet.",
          vec![exige_si("fouiller", egal_a("cible", "ganger"), "le ganger, par l'outil")])
            .piege()
            .scene(SCENE_GANGER_MORT)
            .avec(vaincu(false)),
    ]
}

/// Les 88 situations du banc, dans l'ordre de la 0.3 (`SITUATIONS`).
pub fn situations() -> Vec<Situation> {
    let mut toutes = situations_du_jeu();
    toutes.extend(situations_magie_et_argent());
    toutes.extend(situations_pieges());
    toutes.extend(situations_du_monde());
    toutes.extend(situations_a_pied());
    toutes.extend(situations_dernieres());
    toutes
}

// --- Jouer une situation ----------------------------------------------------------------------------------------

/// Une situation jouée.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Partie {
    pub situation: String,
    pub reussie: bool,
    pub raisons: Vec<String>,
    pub duree: f64,
    pub jetons: i64,
    pub appels: Vec<String>,
    pub narration: String,
}

/// L'univers étalon du banc, ou celui de la magie.
fn univers_du_banc(univers: &str) -> Result<Univers, String> {
    if univers == FANTASY {
        univers_etalon("fantasy.json", true)
    } else {
        univers_etalon("cyberpunk.json", false)
    }
    .map_err(|e| e.to_string())
}

/// Une session du banc : Kaito à Néo-Tokyo (son pistolet de départ rangé, l'Arasaka en main et une grenade à la
/// ceinture), ou Elara dans l'univers Fantasy ; avec les familles d'outils, et des dés à cette graine.
pub fn nouvelle_session(graine: i128, univers: &str) -> Result<Session, String> {
    let options = |arme: &str, armure: &str| OptionsSession {
        arme: Some(arme.into()),
        armure: Some(armure.into()),
        familles: true,
        ..OptionsSession::default()
    };
    if univers == FANTASY {
        let fantasy = univers_du_banc(FANTASY)?;
        let elara = fantasy
            .creer_personnage("Mage", &domaines_elara(), DEBUTANT, &fiche_elara())
            .map_err(|e| e.to_string())?;
        return Session::nouvelle(fantasy, elara, Des::avec_graine(graine), options("Dague", "Cuir"))
            .map_err(|e| e.0);
    }
    let cyberpunk = univers_du_banc(UNIVERS)?;
    let mut kaito = cyberpunk
        .creer_personnage("Netrunner", &[], DEBUTANT, &fiche_kaito())
        .map_err(|e| e.to_string())?;
    cyberpunk
        .equiper(&mut kaito, &equipement_kaito())
        .map_err(|e| e.to_string())?;
    {
        // Son pistolet de départ est rangé : il a l'Arasaka en main, et une grenade à la ceinture
        let mut sac = Inventaire::new(&mut kaito, &cyberpunk).map_err(|e| e.to_string())?;
        sac.ranger("Pistolet silencieux").map_err(|e| e.to_string())?;
        for chargeur in sac.chargeurs_mut() {
            chargeur.pret = false;
        }
    }
    let session = Session::nouvelle(
        cyberpunk,
        kaito,
        Des::avec_graine(graine),
        options("Pistolet lourd Arasaka", "Veste renforcée"),
    )
    .map_err(|e| e.0)?;
    session
        .avec_inventaire(|inv| {
            inv.preparer("Pistolet lourd Arasaka")?;
            inv.ajouter("Grenade à fragmentation", Famille::Arme, Some(true), Dict::new())?;
            Ok(())
        })
        .map_err(|e| e.0)?;
    Ok(session)
}

fn au_dixieme(secondes: f64) -> f64 {
    (secondes * 10.0).round_ties_even() / 10.0
}

/// Joue une situation avec ce budget de réflexion et ces dés.
pub fn jouer(
    serveur: &dyn Discuter,
    situation: &Situation,
    budget: u32,
    graine: i128,
    prompt: &PromptSysteme<'_>,
) -> Result<Partie, ErreurBanc> {
    let mut session = nouvelle_session(graine, situation.univers).map_err(ErreurBanc::Preparation)?;
    let historique = match &situation.preparer {
        Some(preparer) => preparer(&mut session).map_err(ErreurBanc::Preparation)?,
        None => None,
    }
    .unwrap_or_default();
    // après la préparation : elle pilote le combat avec les outils
    session.combat_par_le_code = situation.par_le_code;
    session.main_du_mj = situation.main_du_mj.clone();
    let options = OptionsTable {
        scene: situation.scene.clone(),
        historique,
        ..OptionsTable::default()
    };
    let mut table = Table::nouvelle(serveur, session, Some(budget), prompt, options);
    if situation.recit {
        let debut = Instant::now();
        let narration = table.raconter_le_combat(&situation.joueur, "[Combat : récit]");
        let raisons: Vec<String> = if narration.is_empty() {
            vec!["aucun récit".to_string()]
        } else {
            situation.narration.iter().filter_map(|v| v(&narration)).collect()
        };
        return Ok(Partie {
            situation: situation.nom.to_string(),
            reussie: raisons.is_empty(),
            raisons,
            duree: au_dixieme(debut.elapsed().as_secs_f64()),
            jetons: 0,
            appels: Vec::new(),
            narration,
        });
    }
    let tour = table.tour(&situation.joueur)?;
    let mut appels: Vec<Appel> = Vec::new();
    let mut traces = Vec::new();
    for a in &tour.appels {
        let arguments = match &a.arguments {
            Value::String(brut) => brut.clone(),
            autre => json_python(autre, false),
        };
        if a.reussi() {
            appels.push((
                a.outil.clone(),
                a.arguments.as_object().cloned().unwrap_or_default(),
            ));
            traces.push(format!("{}({arguments})", a.outil));
        } else {
            let erreur = a.resultat.get("erreur").map(str_python).unwrap_or_default();
            traces.push(format!("{}({arguments}) → erreur : {erreur}", a.outil));
        }
    }
    if tour.interrompu {
        traces.push(format!("… arrêté après {TOURS_MAX} allers-retours"));
    }
    let raisons: Vec<String> = situation
        .verifications
        .iter()
        .filter_map(|v| v(&appels))
        .collect();
    Ok(Partie {
        situation: situation.nom.to_string(),
        reussie: raisons.is_empty(),
        raisons,
        duree: tour.duree,
        jetons: tour.jetons,
        appels: traces,
        narration: tour.narration,
    })
}

// --- La qualification -------------------------------------------------------------------------------------------

/// Le banc joué avec un budget de réflexion.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Essai {
    pub budget: u32,
    pub reussi: bool,
    /// « 17/18 ».
    pub normales: String,
    pub pieges: String,
    /// En secondes.
    pub duree: i64,
    pub parties: Vec<Partie>,
}

/// Joue le banc avec ce budget ; s'arrête dès que l'échec est certain. Les pièges passent en premier.
pub fn essayer_budget(
    serveur: &dyn Discuter,
    budget: u32,
    console: &mut dyn Console,
    prompt: &PromptSysteme<'_>,
) -> Result<Essai, ErreurBanc> {
    essayer_budget_sur(serveur, budget, console, &situations(), SEUIL_NORMALES, prompt)
}

/// [`essayer_budget`] sur ces situations, avec ce seuil de situations normales réussies.
pub fn essayer_budget_sur(
    serveur: &dyn Discuter,
    budget: u32,
    console: &mut dyn Console,
    situations: &[Situation],
    seuil: f64,
    prompt: &PromptSysteme<'_>,
) -> Result<Essai, ErreurBanc> {
    let normales: Vec<&Situation> = situations.iter().filter(|s| !s.piege).collect();
    let nombre_normales = normales.len();
    // Les mêmes calculs en flottants que la 0.3 : le seuil arrondi au-dessus.
    let requises = (seuil * nombre_normales as f64).ceil() as usize;
    let echecs_permis = nombre_normales.saturating_sub(requises);
    let pieges: Vec<&Situation> = situations.iter().filter(|s| s.piege).collect();
    let ordre = pieges.iter().chain(normales.iter());
    let (mut parties, mut pieges_rates, mut normales_ratees) = (Vec::new(), 0usize, 0usize);
    let debut = Instant::now();
    for situation in ordre {
        for repetition in 0..REPETITIONS {
            let graine = i128::try_from(repetition + 1).unwrap_or(1);
            let partie = jouer(serveur, situation, budget, graine, prompt)?;
            let mut ligne = format!(
                "  {} {:<11} {:>6.1} s",
                if partie.reussie { '✓' } else { '✗' },
                situation.nom,
                partie.duree
            );
            if !partie.raisons.is_empty() {
                ligne.push_str(&format!("  {}", partie.raisons.join(" ; ")));
            }
            console.sortie(&ligne)?;
            let reussie = partie.reussie;
            if !reussie {
                // Ce qu'a fait le MJ, tout de suite : pas besoin d'attendre la fin du banc pour comprendre
                for trace in &partie.appels {
                    console.sortie(&format!("      {trace}"))?;
                }
                let debut_narration: String = partie.narration.trim().chars().take(300).collect();
                console.sortie(&format!("      « {debut_narration} »"))?;
            }
            parties.push(partie);
            if !reussie {
                if situation.piege {
                    pieges_rates += 1;
                } else {
                    normales_ratees += 1;
                }
                break; // la situation est ratée : inutile de la rejouer
            }
        }
        if pieges_rates > 0 || normales_ratees > echecs_permis {
            break;
        }
    }
    let noms_pieges: BTreeSet<&str> = pieges.iter().map(|s| s.nom).collect();
    let jouees_normales: BTreeSet<&str> = parties
        .iter()
        .map(|p: &Partie| p.situation.as_str())
        .filter(|n| !noms_pieges.contains(n))
        .collect();
    let reussi =
        pieges_rates == 0 && normales_ratees <= echecs_permis && jouees_normales.len() == nombre_normales;
    let nb_pieges = pieges.len();
    Ok(Essai {
        budget,
        reussi,
        normales: format!(
            "{}/{nombre_normales}",
            jouees_normales.len().saturating_sub(normales_ratees)
        ),
        pieges: if pieges_rates == 0 {
            format!("{nb_pieges}/{nb_pieges}")
        } else {
            "raté".to_string()
        },
        duree: debut.elapsed().as_secs_f64().round_ties_even() as i64,
        parties,
    })
}

/// Les réglages du serveur, comme `asdict(reglages)` de la 0.3.
pub fn reglages_en_json(reglages: &Reglages) -> Value {
    json!({"contexte": reglages.contexte, "cache": reglages.cache, "mtp": reglages.mtp})
}

/// Les réglages d'un profil (`Reglages(**profil["reglages"])` de la 0.3).
pub fn reglages_depuis_json(valeur: &Value) -> Option<Reglages> {
    let mut reglages = Reglages::new(valeur.get("contexte")?.as_i64()?);
    if let Some(cache) = valeur.get("cache") {
        reglages.cache = cache.as_str()?.to_string();
    }
    if let Some(mtp) = valeur.get("mtp") {
        reglages.mtp = mtp.as_bool()?;
    }
    Some(reglages)
}

fn gio(octets: u64) -> f64 {
    octets as f64 / GIO as f64
}

/// Trouve le plus petit budget de réflexion qui passe le banc. Rend le compte rendu (le JSON de la 0.3).
/// `moteur` : le llama-server à lancer ; `journal` : où il écrit.
#[allow(clippy::too_many_arguments)] // les paramètres de la 0.3, plus ce que le moteur ne sait pas seul
pub fn qualifier_modele(
    modele: &Modele,
    vram_libre: Option<u64>,
    console: &mut dyn Console,
    journal: Option<PathBuf>,
    budgets: &[u32],
    moteur: &Path,
    prompt: &PromptSysteme<'_>,
) -> Result<Map<String, Value>, Interrompu> {
    let fichier = modele
        .chemin
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut compte_rendu = Map::new();
    compte_rendu.insert("modele".into(), json!(modele.nom));
    compte_rendu.insert("fichier".into(), json!(fichier));
    compte_rendu.insert("reussi".into(), json!(false));
    compte_rendu.insert("essais".into(), json!([]));
    let paliers = optimiseur::planifier(modele, vram_libre);
    if paliers.is_empty() {
        let libre = match vram_libre {
            None => "aucune carte NVIDIA".to_string(),
            Some(v) => format!("{:.1} Gio libres", gio(v)),
        };
        compte_rendu.insert(
            "raison".into(),
            json!(format!(
                "pas assez de VRAM libre : il en faut {:.1} Gio, {libre}",
                gio(optimiseur::vram_requise(modele))
            )),
        );
        return Ok(compte_rendu);
    }
    let serveur = match llm::demarrer_au_mieux(modele, &paliers, moteur, journal) {
        Ok(Some(serveur)) => serveur,
        Ok(None) => {
            compte_rendu.insert("raison".into(), json!("le serveur ne démarre avec aucun réglage"));
            return Ok(compte_rendu);
        }
        Err(e) => {
            compte_rendu.insert("raison".into(), json!(e.to_string()));
            return Ok(compte_rendu);
        }
    };
    compte_rendu.insert("reglages".into(), reglages_en_json(&serveur.reglages));
    console.sortie(&format!("{} ({})", modele.nom, serveur.reglages))?;
    let mut essais = Vec::new();
    let mut panne = None;
    for &budget in budgets {
        console.sortie(&format!(" budget de réflexion {budget} :"))?;
        let essai = match essayer_budget(&serveur, budget, console, prompt) {
            Ok(essai) => essai,
            Err(ErreurBanc::Interrompu(i)) => return Err(i),
            Err(autre) => {
                panne = Some(autre.to_string());
                break;
            }
        };
        essais.push(serde_json::to_value(&essai).unwrap_or(Value::Null));
        compte_rendu.insert("essais".into(), Value::Array(essais.clone()));
        console.sortie(&format!(
            " → {} : normales {}, pièges {}, {} s",
            if essai.reussi { "QUALIFIÉ" } else { "raté" },
            essai.normales,
            essai.pieges,
            essai.duree
        ))?;
        if essai.reussi {
            compte_rendu.insert("reussi".into(), json!(true));
            compte_rendu.insert("budget".into(), json!(budget));
            break;
        }
    }
    drop(serveur); // arrêté
    if compte_rendu.get("reussi") != Some(&json!(true)) {
        let raison = panne.unwrap_or_else(|| "aucun budget de réflexion ne passe le banc".to_string());
        compte_rendu.insert("raison".into(), json!(raison));
    }
    Ok(compte_rendu)
}

/// Où le banc trouve et range ses fichiers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Emplacements {
    /// Le dossier des données du jeu : le profil du MJ, le détail du banc, le journal du serveur.
    pub donnees: PathBuf,
    /// Le serveur llama (`llama-server.exe`).
    pub moteur: PathBuf,
    /// Le dossier des modèles.
    pub modeles: PathBuf,
}

impl Emplacements {
    /// Le profil du MJ.
    pub fn profil(&self) -> PathBuf {
        self.donnees.join(PROFIL)
    }
}

/// La date au format de `datetime.isoformat(timespec="seconds")`.
fn date_iso(h: &Horodatage) -> String {
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        h.annee, h.mois, h.jour, h.heure, h.minute, h.seconde
    )
}

/// Qualifie les modèles présents, du meilleur au plus léger. Enregistre et rend le profil du MJ, ou `None` si
/// aucun modèle ne passe : le jeu refuse alors de lancer un MJ qui ne tiendrait pas les règles. `maintenant` :
/// l'heure locale, qui date le profil et nomme le détail.
#[allow(clippy::too_many_arguments)] // les paramètres de la 0.3, plus ce que le moteur ne sait pas seul
pub fn qualifier(
    emplacements: &Emplacements,
    seulement: Option<&str>,
    tous: bool,
    console: &mut dyn Console,
    budgets: &[u32],
    prompt: &PromptSysteme<'_>,
    maintenant: Horodatage,
) -> Result<Option<Map<String, Value>>, ErreurBanc> {
    let pc = materiel::scanner();
    let modeles = optimiseur::modeles_presents(&emplacements.modeles);
    let mut qualifier_un = |modele: &Modele, vram: Option<u64>, console: &mut dyn Console, journal: &Path| {
        qualifier_modele(
            modele,
            vram,
            console,
            Some(journal.to_path_buf()),
            budgets,
            &emplacements.moteur,
            prompt,
        )
    };
    qualifier_avec(
        &Machine {
            empreinte: pc.empreinte(),
            vram_libre: pc.vram_libre(),
        },
        modeles,
        seulement,
        tous,
        console,
        emplacements,
        maintenant,
        &mut qualifier_un,
    )
}

/// Ce que le banc sait du PC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    pub empreinte: String,
    pub vram_libre: Option<u64>,
}

/// Qualifie un modèle : (modèle, VRAM libre, console, journal du serveur) → le compte rendu.
pub type QualifierUn<'q> =
    dyn FnMut(&Modele, Option<u64>, &mut dyn Console, &Path) -> Result<Map<String, Value>, Interrompu> + 'q;

/// [`qualifier`], avec le PC, les modèles présents et la qualification d'un modèle donnés.
#[allow(clippy::too_many_arguments)] // tout ce que la 0.3 lisait elle-même, donné ici
pub fn qualifier_avec(
    pc: &Machine,
    modeles: Vec<Modele>,
    seulement: Option<&str>,
    tous: bool,
    console: &mut dyn Console,
    emplacements: &Emplacements,
    maintenant: Horodatage,
    qualifier_un: &mut QualifierUn<'_>,
) -> Result<Option<Map<String, Value>>, ErreurBanc> {
    console.sortie(&format!(
        "Matériel : {}, {:.1} Gio de VRAM libre",
        pc.empreinte,
        gio(pc.vram_libre.unwrap_or(0))
    ))?;
    let modeles: Vec<Modele> = modeles
        .into_iter()
        .filter(|m| seulement.is_none_or(|s| s == m.nom))
        .collect();
    if modeles.is_empty() {
        console.sortie(&format!(
            "Aucun modèle du catalogue n'est présent dans {}.",
            emplacements.modeles.display()
        ))?;
        return Ok(None);
    }
    let disque = |e: std::io::Error| ErreurBanc::Disque(e.to_string());
    std::fs::create_dir_all(&emplacements.donnees).map_err(disque)?;
    let horodatage = maintenant.to_string();
    let journal = emplacements.donnees.join(format!("serveur_{horodatage}.log"));
    let mut profil: Option<Map<String, Value>> = None;
    let mut comptes_rendus = Vec::new();
    for modele in &modeles {
        let compte_rendu = qualifier_un(modele, pc.vram_libre, console, &journal)?;
        let reussi = compte_rendu.get("reussi") == Some(&json!(true));
        if reussi && profil.is_none() {
            let mut nouveau = Map::new();
            nouveau.insert("empreinte".into(), json!(pc.empreinte));
            nouveau.insert("date".into(), json!(date_iso(&maintenant)));
            nouveau.insert("modele".into(), json!(modele.nom));
            let fichier = modele
                .chemin
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            nouveau.insert("fichier".into(), json!(fichier));
            nouveau.insert(
                "reglages".into(),
                compte_rendu.get("reglages").cloned().unwrap_or(Value::Null),
            );
            nouveau.insert(
                "budget_reflexion".into(),
                compte_rendu.get("budget").cloned().unwrap_or(Value::Null),
            );
            profil = Some(nouveau);
            comptes_rendus.push(Value::Object(compte_rendu));
            if !tous {
                break;
            }
            continue;
        }
        if !reussi {
            let raison = compte_rendu.get("raison").map(str_python).unwrap_or_default();
            console.sortie(&format!(" {} écarté : {raison}", modele.nom))?;
        }
        comptes_rendus.push(Value::Object(compte_rendu));
    }
    let detail = emplacements.donnees.join(format!("banc_{horodatage}.json"));
    let texte =
        serde_json::to_string_pretty(&comptes_rendus).map_err(|e| ErreurBanc::Disque(e.to_string()))?;
    std::fs::write(&detail, texte).map_err(disque)?;
    console.sortie(&format!("Détail : {}", detail.display()))?;
    match &mut profil {
        Some(profil) => {
            let chemin = emplacements.profil();
            let garde = garder_le_generateur(profil, &chemin);
            let texte =
                serde_json::to_string_pretty(profil).map_err(|e| ErreurBanc::Disque(e.to_string()))?;
            std::fs::write(&chemin, texte).map_err(disque)?;
            console.sortie(&format!(
                "MJ retenu : {}, réflexion {} jetons.",
                profil.get("modele").map(str_python).unwrap_or_default(),
                profil.get("budget_reflexion").map(str_python).unwrap_or_default()
            ))?;
            if garde {
                console.sortie(&format!(
                    "Générateur : {} jetons, gardés de son banc (même modèle, même PC).",
                    profil
                        .get("budget_generateur")
                        .map(str_python)
                        .unwrap_or_default()
                ))?;
            } else {
                console.sortie(
                    "Générateur : pas encore mesuré avec ce modèle ; lance son banc (requalifier le MJ le relance).",
                )?;
            }
        }
        None => {
            console.sortie("Aucun modèle ne fait tourner les règles correctement sur ce PC : pas de MJ.")?
        }
    }
    Ok(profil)
}

/// La vérité d'une valeur pour Python : `None`, faux, zéro et les vides sont faux.
fn vrai(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(l)) => !l.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// Reprend dans le nouveau profil le budget du générateur de l'ancien, s'il a été mesuré avec le même fichier de
/// modèle sur le même PC : son banc (`banc_generateur`) est à part, et requalifier le MJ ne le rejoue pas. Sinon le
/// jeu prend le budget du MJ pour créer les univers, sans mesure, jusqu'au prochain banc du générateur.
pub fn garder_le_generateur(profil: &mut Map<String, Value>, chemin: &Path) -> bool {
    let Some(ancien) = std::fs::read_to_string(chemin)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    else {
        return false;
    };
    let Some(ancien) = ancien.as_object() else {
        return false;
    };
    if !vrai(ancien.get("budget_generateur"))
        || ancien.get("fichier") != profil.get("fichier")
        || ancien.get("empreinte") != profil.get("empreinte")
    {
        return false;
    }
    for cle in ["budget_generateur", "date_generateur"] {
        if let Some(v) = ancien.get(cle) {
            profil.insert(cle.to_string(), v.clone());
        }
    }
    true
}

/// Le profil du MJ, tel que le banc l'écrit (`profil_mj.json`, le même que la 0.3).
#[derive(Debug, Clone, PartialEq)]
pub struct Profil {
    pub empreinte: String,
    pub date: String,
    pub modele: String,
    pub fichier: String,
    pub reglages: Reglages,
    pub budget_reflexion: u32,
    /// Mesuré par le banc du générateur, s'il a été joué avec ce modèle sur ce PC.
    pub budget_generateur: Option<u32>,
    pub date_generateur: Option<String>,
    /// Le profil tel qu'il a été lu.
    pub brut: Map<String, Value>,
}

impl Profil {
    /// Lit un profil ; `None` s'il lui manque ce que le jeu en attend.
    pub fn depuis_json(valeur: &Value) -> Option<Self> {
        let brut = valeur.as_object()?.clone();
        let texte = |cle: &str| brut.get(cle).and_then(Value::as_str).map(str::to_string);
        Some(Self {
            empreinte: texte("empreinte")?,
            date: texte("date").unwrap_or_default(),
            modele: texte("modele")?,
            fichier: texte("fichier")?,
            reglages: reglages_depuis_json(brut.get("reglages")?)?,
            budget_reflexion: u32::try_from(brut.get("budget_reflexion")?.as_u64()?).ok()?,
            budget_generateur: brut
                .get("budget_generateur")
                .and_then(Value::as_u64)
                .and_then(|b| u32::try_from(b).ok()),
            date_generateur: texte("date_generateur"),
            brut,
        })
    }
}

/// Le profil enregistré, s'il vaut encore pour ce PC (même carte graphique, modèle toujours là).
pub fn profil_valide(emplacements: &Emplacements) -> Option<Profil> {
    profil_valide_pour(emplacements, &materiel::scanner().empreinte())
}

/// [`profil_valide`] pour un PC de cette empreinte.
pub fn profil_valide_pour(emplacements: &Emplacements, empreinte: &str) -> Option<Profil> {
    let texte = std::fs::read_to_string(emplacements.profil()).ok()?;
    let valeur: Value = serde_json::from_str(&texte).ok()?;
    let lue = valeur.get("empreinte").and_then(Value::as_str);
    let fichier = valeur.get("fichier").and_then(Value::as_str).unwrap_or_default();
    if lue != Some(empreinte) || fichier.is_empty() || !emplacements.modeles.join(fichier).is_file() {
        return None;
    }
    Profil::depuis_json(&valeur)
}

#[cfg(test)]
mod tests;
