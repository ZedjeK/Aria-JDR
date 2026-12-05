//! Les outils de la mémoire de la campagne : finir une scène, noter un PNJ, ouvrir et clore un fil
//! (`outils.py`, de `fin_scene` à `clore_fil`).

use serde_json::{Value, json};

use super::combat::{capitaliser, champs_du_nom, moments_forts, nom_du_pnj, nom_requis};
use super::{
    Arguments, ErreurOutil, Outil, Resultat_, Session, en_json, enum_, fusion, objet, proprietes,
    texte_libre, toujours,
};
use crate::campagne::mots_python;
use crate::gains;
use crate::memoire::LONGUEURS;
use crate::missions;
use crate::pnj;
use crate::trame;

pub(super) const FIN_SCENE: Outil = Outil {
    nom: "fin_scene",
    description: "Terminer une scène qui a compté, quand le personnage quitte un lieu ou que le temps passe. Ses \
                  moments forts rejoignent les souvenirs de la campagne. Un combat se termine par fin_combat.",
    parametres: |_| {
        objet(
            proprietes(vec![
                (
                    "titre",
                    texte_libre("Quelques mots, par exemple « Chez Doc Mori »."),
                ),
                (
                    "moments_forts",
                    texte_libre("Ce qui s'est passé d'important, trois phrases au plus."),
                ),
            ]),
            &["titre", "moments_forts"],
        )
    },
    fonction: fin_scene,
    disponible: toujours,
};

fn longueur_max(champ: &str) -> usize {
    LONGUEURS.iter().find(|(c, _)| *c == champ).map_or(0, |(_, n)| *n)
}

fn fin_scene(session: &mut Session, a: &Arguments) -> Resultat_ {
    if session.combat.is_some() {
        return Err(ErreurOutil::new(
            "Un combat est en cours : termine-le avec fin_combat.",
        ));
    }
    let titre: Vec<&str> = mots_python(a.texte("titre")?).collect();
    let titre = titre.join(" ");
    let maximum = longueur_max("titre");
    if titre.is_empty() || titre.chars().count() > maximum {
        return Err(ErreurOutil(format!(
            "Le titre de la scène : quelques mots, {maximum} caractères au plus."
        )));
    }
    let texte = moments_forts(a.texte("moments_forts")?, "de la scène")?;
    let souvenir = format!(
        "## {} — {titre}\n\n{texte}\n",
        capitaliser(&session.moment.to_string())
    );
    session
        .memoire
        .ajouter_souvenir(&souvenir)
        .map_err(|erreur| ErreurOutil(format!("Le souvenir n'a pas pu être écrit ({erreur}).")))?;
    session.poursuite = None;
    session.pour_tous_les_engins(|engin| engin.nouvelle_scene()); // la nitro, les fumigènes et les leurres reviennent
    if let Some(monde) = session.monde.as_mut() {
        if let Some(mut t) = trame::trame_de(monde) {
            t.enquete = false; // une enquête par scène
            trame::ranger(monde, &t);
        }
        if pnj::actifs(Some(monde))
            && let Some(Value::Object(p)) = monde.autres.get_mut("pnj")
        {
            p.insert("elite".into(), Value::Null); // un seul PNJ d'élite par scène
        }
    }
    session.ouvertes.clear(); // les familles d'outils ouvertes par le MJ se referment avec la scène
    Ok(proprietes(vec![("souvenir", Value::from(souvenir))]))
}

pub(super) const NOTER_PNJ: Outil = Outil {
    nom: "noter_pnj",
    description: "Noter un PNJ qui compte (nommé, qui reviendra, qui a un avis sur le personnage), à la rencontre \
                  puis quand son attitude change. Le moteur le garde dans la mémoire de la campagne.",
    parametres: |s| {
        let mut props = proprietes(vec![(
            "identifiant",
            texte_libre("Court et unique, par exemple doc_mori."),
        )]);
        props = fusion(props, champs_du_nom(s));
        props.insert("role".into(), texte_libre("Qui il est, en quelques mots."));
        props.insert(
            "attitude".into(),
            texte_libre("Ce qu'il pense du personnage, et pourquoi."),
        );
        let mut requis = vec!["identifiant"];
        requis.extend(nom_requis(s));
        requis.extend(["role", "attitude"]);
        objet(props, &requis)
    },
    fonction: noter_pnj,
    disponible: toujours,
};

fn noter_pnj(session: &mut Session, a: &Arguments) -> Resultat_ {
    let identifiant = a.texte("identifiant")?;
    let nom = nom_du_pnj(
        session,
        identifiant,
        a.texte_opt("nom"),
        a.texte_opt("sexe"),
        a.texte_opt("origine"),
        a.texte_opt("faction"),
    )?;
    let pnj = session
        .memoire
        .noter_pnj(identifiant, &nom, a.texte("role")?, a.texte("attitude")?)?;
    Ok(proprietes(vec![
        ("pnj", Value::from(identifiant)),
        ("nom", Value::from(pnj.nom)),
        ("role", Value::from(pnj.role)),
        ("attitude", Value::from(pnj.attitude)),
        ("etat", Value::from(pnj.etat)),
    ]))
}

pub(super) const OUVRIR_FIL: Outil = Outil {
    nom: "ouvrir_fil",
    description: "Ouvrir un fil de l'histoire : une quête, une promesse, une dette ou une menace à suivre.",
    parametres: |_| {
        objet(
            proprietes(vec![
                (
                    "identifiant",
                    texte_libre("Court et unique, par exemple dette_mori."),
                ),
                ("fil", texte_libre("Le fil en une phrase.")),
            ]),
            &["identifiant", "fil"],
        )
    },
    fonction: ouvrir_fil,
    disponible: toujours,
};

fn ouvrir_fil(session: &mut Session, a: &Arguments) -> Resultat_ {
    let identifiant = a.texte("identifiant")?;
    let fil = session.memoire.ouvrir_fil(identifiant, a.texte("fil")?)?;
    Ok(proprietes(vec![
        ("fil", Value::from(identifiant)),
        ("texte", Value::from(fil.texte)),
    ]))
}

pub(super) const CLORE_FIL: Outil = Outil {
    nom: "clore_fil",
    description: "Clore un fil de l'histoire quand il se règle (réussi, raté, abandonné), avec son issue.",
    parametres: |s| {
        let mut ouverts: Vec<&String> = s
            .memoire
            .fils
            .iter()
            .filter(|(_, f)| f.ouvert())
            .map(|(i, _)| i)
            .collect();
        ouverts.sort();
        let ouverts: Vec<&str> = if ouverts.is_empty() {
            vec!["aucun"]
        } else {
            ouverts.iter().map(|i| i.as_str()).collect()
        };
        objet(
            proprietes(vec![
                ("identifiant", enum_(ouverts, "")),
                ("issue", texte_libre("Comment il s'est réglé, en une phrase.")),
                (
                    "reussie",
                    json!({"type": "boolean",
                           "description": "Pour une mission payée : est-elle réussie ? Le moteur verse alors la récompense."}),
                ),
            ]),
            &["identifiant", "issue"],
        )
    },
    fonction: clore_fil,
    disponible: toujours,
};

fn clore_fil(session: &mut Session, a: &Arguments) -> Resultat_ {
    let identifiant = a.texte("identifiant")?;
    let reussie = a.oui_opt("reussie");
    let mission = session.personnage.borrow().missions.get(identifiant).cloned();
    if mission.is_some() && reussie.is_none() {
        return Err(ErreurOutil(format!(
            "« {identifiant} » est une mission payée : précise « reussie » (vrai ou faux)."
        )));
    }
    let fil = session.memoire.clore_fil(identifiant, a.texte("issue")?)?;
    let mut resultat = proprietes(vec![
        ("fil", Value::from(identifiant)),
        ("texte", Value::from(fil.texte)),
        ("issue", en_json(&fil.issue)),
    ]);
    if let (Some(mission), Some(reussie)) = (mission, reussie) {
        let verse = gains::clore_mission(&mut session.personnage.borrow_mut(), identifiant, reussie)?;
        resultat = fusion(
            resultat,
            proprietes(vec![
                ("mission_reussie", Value::from(reussie)),
                ("recompense_versee", Value::from(verse)),
                ("argent", Value::from(session.personnage.borrow().argent)),
                ("monnaie", Value::from(session.univers.monnaie.as_str())),
            ]),
        );
        let offre = mission
            .get("offre")
            .and_then(Value::as_object)
            .filter(|o| !o.is_empty())
            .cloned();
        if let Some(offre) = offre
            && session.monde.is_some()
        {
            // une mission du générateur change le monde
            let jour = session.moment.jour;
            let Session {
                monde,
                combat,
                des,
                personnage,
                ..
            } = session;
            let Some(monde) = monde.as_mut() else {
                return Ok(resultat);
            };
            let changements = missions::conclure(monde, super::des_de(combat, des), &offre, reussie, jour);
            if !changements.is_empty() {
                resultat.insert("monde".into(), en_json(&changements));
            }
            let suite = trame::apres_mission(
                monde,
                super::des_de(combat, des),
                &offre,
                reussie,
                jour,
                &mut personnage.borrow_mut(),
            );
            if !suite.is_empty() {
                resultat.insert("trame".into(), Value::Object(suite));
            }
        }
    }
    Ok(resultat)
}
