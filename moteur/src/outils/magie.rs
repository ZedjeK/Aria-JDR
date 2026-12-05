//! Les outils de la magie et des implants : lancer un sort, poser un implant (`outils.py`, `lancer_sort` et
//! `poser_implant`, avec `_rapport_sort` et `_nom_exact`).

use std::collections::BTreeSet;

use serde_json::Value;

use super::argent::{exiger_un_lieu, nom_exact};
use super::combat::rapport_attaque;
use super::{
    Arguments, COUVERTS, ErreurOutil, JOUEUR, Outil, Place, Resultat_, Session, booleen, enum_, ids_schema,
    objet, proprietes, resume, texte_libre, valeur_de,
};
use crate::combat::{Combattant, Fiche, FichePnj};
use crate::commerce;
use crate::economie::{self, Marchandise};
use crate::implants;
use crate::lieux;
use crate::magie::{self, Effet, RapportSort, Scene};
use crate::personnage::Dict;

// --- Lancer un sort ------------------------------------------------------------------------------------------

/// Le rapport d'un sort, pour le MJ.
fn rapport_sort(r: &RapportSort) -> Dict {
    let s = &r.sort;
    let mut resultat = proprietes(vec![
        ("lanceur", Value::from(r.lanceur.as_str())),
        ("sort", Value::from(s.nom.as_str())),
        ("effet", Value::from(s.effet.valeur())),
        ("puissance", Value::from(s.puissance.valeur())),
        ("test", Value::Object(resume(&r.test))),
        ("pm_depenses", Value::from(r.pm_depenses)),
        ("pm_restants", Value::from(r.pm_restants)),
    ]);
    if r.pv_puises != 0 {
        resultat.insert("pv_puises".into(), Value::from(r.pv_puises));
    }
    if r.sm_perdue != 0 {
        resultat.insert("sm_perdue".into(), Value::from(r.sm_perdue));
    }
    let mut cibles = Vec::new();
    for c in &r.cibles {
        let cible = if let Some(attaque) = &c.attaque {
            let mut cible = match rapport_attaque(attaque).get("touche") {
                Some(Value::Object(touche)) => touche.clone(),
                _ => proprietes(vec![
                    ("qui", Value::from(c.qui.as_str())),
                    ("degats", Value::from(0)),
                ]),
            };
            if !c.effet.is_empty() {
                cible.insert("effet".into(), Value::from(c.effet.as_str()));
            }
            cible
        } else if s.effet == Effet::Soin {
            proprietes(vec![
                ("qui", Value::from(c.qui.as_str())),
                ("pv_gagnes", Value::from(c.gain)),
            ])
        } else if !c.effet.is_empty() {
            proprietes(vec![
                ("qui", Value::from(c.qui.as_str())),
                ("effet", Value::from(c.effet.as_str())),
            ])
        } else {
            continue;
        };
        cibles.push(Value::Object(cible));
    }
    if !cibles.is_empty() {
        resultat.insert("cibles".into(), Value::Array(cibles));
    }
    if !r.retour.is_empty() {
        resultat.insert("retour".into(), Value::from(r.retour.as_str()));
    }
    if s.effet == Effet::Utilitaire && r.test.reussi() {
        resultat.insert(
            "consigne".into(),
            Value::from(format!(
                "Raconte {}, et seulement ce que permet « {} » : aucun bonus chiffré.",
                s.puissance.ampleur(),
                s.nom
            )),
        );
    }
    resultat
}

/// Les sorts que connaissent le joueur et les PNJ, triés (« aucun » s'il n'y en a pas).
fn sorts_de_la_scene(s: &Session) -> Vec<String> {
    let mut noms: BTreeSet<String> = BTreeSet::new();
    for id in std::iter::once(JOUEUR.to_string()).chain(s.pnj()) {
        if let Ok(connus) = s.sorts_connus(&id) {
            noms.extend(connus.into_keys());
        }
    }
    if noms.is_empty() {
        vec!["aucun".to_string()]
    } else {
        noms.into_iter().collect()
    }
}

pub(super) const LANCER_SORT: Outil = Outil {
    nom: "lancer_sort",
    description: "Lancer un sort (en combat : une action simple). Seulement un sort que le lanceur connaît, sorts \
                  appris ou improvisations : le moteur lance le jet de Magie, fait payer les PM (ou des PV s'il en \
                  manque) et applique l'effet. Une attaque se lance en combat ; un sort de zone peut viser une \
                  deuxième cible.",
    parametres: |s| {
        objet(
            proprietes(vec![
                ("lanceur", ids_schema(s, "Qui lance le sort.")),
                ("sort", enum_(sorts_de_la_scene(s), "")),
                (
                    "cible",
                    ids_schema(
                        s,
                        "Qui le sort vise (le lanceur lui-même pour se soigner ou se protéger).",
                    ),
                ),
                (
                    "cible2",
                    ids_schema(s, "Seulement pour un sort de zone : la deuxième cible."),
                ),
                (
                    "couvert",
                    enum_(
                        COUVERTS.map(|(n, _)| n),
                        "Pour une attaque : le couvert de la cible (partiel −20, lourd −40).",
                    ),
                ),
            ]),
            &["lanceur", "sort"],
        )
    },
    fonction: lancer_sort,
    disponible: |s| s.a_la_magie(),
};

fn lancer_sort(session: &mut Session, a: &Arguments) -> Resultat_ {
    let lanceur = a.texte("lanceur")?;
    let nom_du_sort = a.texte("sort")?;
    let couvert = valeur_de(&COUVERTS, a.texte_ou("couvert", "aucun"))?;
    let en_combat = session.combat.is_some();
    // Comme le Python : en combat, chacun doit en faire partie ; hors combat, il suffit qu'il existe
    let trouver = |s: &Session, id: &str| -> Result<(), ErreurOutil> {
        if en_combat {
            s.participant(id).map(|_| ())
        } else {
            s.combattant(id).map(|_| ())
        }
    };
    trouver(session, lanceur)?;
    let nom_lanceur = session.combattant(lanceur)?.nom().to_string();
    let connus = session.sorts_connus(lanceur)?;
    let Some(sort) = connus.get(nom_du_sort).cloned() else {
        if connus.is_empty() {
            return Err(ErreurOutil(format!("{nom_lanceur} ne connaît aucun sort.")));
        }
        let mut noms: Vec<&String> = connus.keys().collect();
        noms.sort();
        let noms: Vec<&str> = noms.iter().map(|n| n.as_str()).collect();
        return Err(ErreurOutil(format!(
            "{nom_lanceur} ne connaît pas le sort « {nom_du_sort} ». Ses sorts : {}.",
            noms.join(", ")
        )));
    };
    let ids_cibles: Vec<&str> = [a.texte_opt("cible"), a.texte_opt("cible2")]
        .into_iter()
        .flatten()
        .filter(|i| !i.is_empty())
        .collect();
    for id in &ids_cibles {
        trouver(session, id)?;
    }
    let moment = Some(session.moment);
    let coute_sm = session.univers.genre == "Horreur";
    let rapport = if en_combat {
        let qui = session.participant(lanceur)?;
        let cibles = ids_cibles
            .iter()
            .map(|i| session.participant(i))
            .collect::<Result<Vec<_>, _>>()?;
        let combat = session.combat_en_cours_mut()?;
        magie::lancer(
            Scene::Combat(combat),
            qui,
            &sort,
            &cibles,
            couvert,
            moment,
            coute_sm,
        )?
    } else {
        lancer_hors_combat(session, lanceur, &ids_cibles, &sort, couvert, moment, coute_sm)?
    };
    Ok(rapport_sort(&rapport))
}

/// Hors combat : le lanceur et ses cibles sortent un instant de la session, le temps du sort, puis y retournent.
fn lancer_hors_combat(
    session: &mut Session,
    lanceur: &str,
    cibles: &[&str],
    sort: &magie::Sort,
    couvert: crate::combat::Couvert,
    moment: Option<crate::temps::Moment>,
    coute_sm: bool,
) -> Result<RapportSort, ErreurOutil> {
    let mut ids: Vec<String> = vec![lanceur.to_string()];
    for c in cibles {
        if !ids.iter().any(|i| i == c) {
            ids.push((*c).to_string());
        }
    }
    let indice = |id: &str| ids.iter().position(|i| i == id).unwrap_or(0);
    let indices: Vec<usize> = cibles.iter().map(|c| indice(c)).collect();
    let mut sortis: Vec<Combattant> = Vec::with_capacity(ids.len());
    let mut erreur = None;
    for id in &ids {
        let place = if id == JOUEUR {
            Some(&mut session.joueur)
        } else {
            session.pnj.get_mut(id)
        };
        match place.map(|p| std::mem::replace(p, Place::EnCombat(usize::MAX))) {
            Some(Place::Ici(c)) => sortis.push(*c),
            Some(autre) => {
                // déjà ailleurs : on le remet et on renonce
                if let Some(p) = if id == JOUEUR {
                    Some(&mut session.joueur)
                } else {
                    session.pnj.get_mut(id)
                } {
                    *p = autre;
                }
                erreur = Some(ErreurOutil(format!("« {id} » est introuvable.")));
                break;
            }
            None => {
                erreur = Some(ErreurOutil(format!("« {id} » est introuvable.")));
                break;
            }
        }
    }
    let rapport = match erreur {
        Some(e) => Err(e),
        None => {
            let scene = Scene::Hors {
                des: &mut session.des,
                combattants: &mut sortis,
            };
            magie::lancer(scene, 0, sort, &indices, couvert, moment, coute_sm).map_err(ErreurOutil::from)
        }
    };
    // Chacun retourne à sa place, quoi qu'il arrive
    for (id, c) in ids.iter().zip(sortis) {
        let place = if id == JOUEUR {
            Some(&mut session.joueur)
        } else {
            session.pnj.get_mut(id)
        };
        if let Some(p) = place {
            *p = Place::Ici(Box::new(c));
        }
    }
    rapport
}

// --- Poser un implant ----------------------------------------------------------------------------------------

pub(super) const POSER_IMPLANT: Outil = Outil {
    nom: "poser_implant",
    description: "Poser un implant au joueur, hors combat : le charcudoc (un PNJ, ou le joueur lui-même) fait un \
                  jet de Médecine ou de Cybernétique. Réussi, l'implant est posé et la Santé mentale maximum baisse \
                  de son prix. Les options demandent leur fondation (pas de lames-mantis sans bras cybernétique).",
    parametres: |s| {
        objet(
            proprietes(vec![
                (
                    "implant",
                    texte_libre(
                        "Son nom exact dans cet univers. S'il n'existe pas, le moteur te donne les noms proches.",
                    ),
                ),
                ("charcudoc", ids_schema(s, "Qui pose l'implant.")),
                (
                    "cote",
                    enum_(implants::COTES, "Pour un bras ou une main : quel côté."),
                ),
                (
                    "qualite",
                    enum_(
                        ["d'origine", "usé"],
                        "Usé : d'occasion ou du marché noir, il coûte 2 points de plus.",
                    ),
                ),
                (
                    "clandestine",
                    booleen("Une clinique clandestine : la pose coûte un palier de moins."),
                ),
                (
                    "offert",
                    booleen("Vrai si l'implant et la pose sont une récompense : rien à payer."),
                ),
            ]),
            &["implant", "charcudoc"],
        )
    },
    fonction: poser_implant,
    disponible: |s| !s.univers.implants.is_empty(),
};

fn poser_implant(session: &mut Session, a: &Arguments) -> Resultat_ {
    let charcudoc = a.texte("charcudoc")?;
    let cote = a.texte_opt("cote");
    let qualite = a.texte_ou("qualite", "d'origine");
    let clandestine = a.oui("clandestine");
    let offert = a.oui("offert");
    if session.combat.is_some() {
        return Err(ErreurOutil::new("On ne pose pas d'implant en plein combat."));
    }
    let connus: Vec<String> = session.univers.implants.iter().map(|i| i.nom.clone()).collect();
    let implant = nom_exact(a.texte("implant")?, &connus, "implant")?;
    if !offert {
        exiger_un_lieu(session, lieux::IMPLANTS)?;
    }
    let fiche = session.univers.implant(&implant)?.clone();
    let payer = session.a_un_inventaire() && !offert;
    let mut somme = 0;
    if payer {
        // L'implant et sa pose se paient avant le jet (REGLES.md 13.7) : on paie l'acte, pas le résultat
        let univers: &dyn economie::Assortiment = &session.univers;
        if economie::disponibilite(Marchandise::Implant(&fiche), Some(univers)) == economie::MILITAIRE {
            return Err(ErreurOutil(format!(
                "« {implant} » est un implant militaire : il ne s'achète pas. On le gagne ou on le trouve."
            )));
        }
        let prix_implant = economie::decaler(
            economie::prix(Marchandise::Implant(&fiche), Some(univers)),
            if qualite == "usé" { -1 } else { 0 },
        );
        somme = prix_implant + commerce::prix_de_pose(&fiche, clandestine);
        if session.personnage.borrow().argent < somme {
            return Err(ErreurOutil(format!(
                "Pas assez d'argent : l'implant et sa pose coûtent {}.",
                economie::montant(somme, &session.univers.monnaie)
            )));
        }
    }
    let catalogue = session.univers.catalogue();
    let perso = std::rc::Rc::clone(&session.personnage);
    let r = if charcudoc == JOUEUR {
        implants::se_poser(
            &mut session.des,
            &mut perso.borrow_mut(),
            &catalogue,
            &fiche,
            qualite,
            cote,
        )?
    } else {
        let mut doc: FichePnj = match &session.combattant(charcudoc)?.fiche {
            Fiche::Pnj(f) => (**f).clone(),
            Fiche::Personnage(p) => FichePnj::nouvelle(&p.borrow().nom, 0, 0),
        };
        implants::poser(
            &mut session.des,
            &mut doc,
            &mut perso.borrow_mut(),
            &catalogue,
            &fiche,
            qualite,
            cote,
        )?
    };
    let mut paye = Dict::new();
    if payer {
        let mut p = session.personnage.borrow_mut();
        p.argent -= somme;
        paye = proprietes(vec![
            ("prix", Value::from(somme)),
            ("argent", Value::from(p.argent)),
            ("monnaie", Value::from(session.univers.monnaie.as_str())),
        ]);
    }
    session.equiper_implants()?;
    let p = session.personnage.borrow();
    let mut resultat = proprietes(vec![("implant", Value::from(implant.as_str()))]);
    resultat = super::fusion(resultat, resume(&r.test));
    resultat.insert("pose".into(), Value::from(r.pose));
    resultat.insert("sm_max_perdue".into(), Value::from(r.sm_max_perdue));
    resultat.insert("sm_max".into(), Value::from(p.sm_max()));
    resultat.insert("sante_mentale".into(), Value::from(p.sm));
    Ok(super::fusion(resultat, paye))
}
