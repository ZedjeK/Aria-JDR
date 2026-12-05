//! Les outils des véhicules et des poursuites (REGLES.md 12) : piloter, réparer, la poursuite, tirer sur un
//! véhicule, éperonner, les armes montées, les fumigènes et les drones (`outils.py`, de `piloter` à
//! `fin_poursuite`).

use indexmap::IndexMap;
use serde_json::{Value, json};

use super::combat::{identifiant_valide, rapport_attaque, rapport_zone, tireur};
use super::{
    Arguments, COUVERTS, DIFFICULTES, ErreurOutil, JOUEUR, Outil, Place, Resultat_, Session, charger, dehors,
    difficulte_schema, en_json, enum_, etat_combattant, etat_poursuite, fusion, ids_schema, liste_ids, objet,
    proprietes, resume, test, texte_ou_null, valeur_de,
};
use crate::combat::{
    self as combat_, Combattant, OptionsAttaque, OptionsZone, RapportBlessure, TypeAction, combattant_drone,
};
use crate::compte_rendu::Contexte;
use crate::des::Des;
use crate::meteo;
use crate::poursuite::{
    self as poursuite_, DISTANCES, Equipages, OptionsRound, Poursuite, RapportRound, ZONES,
};
use crate::reglages::Curseur;
use crate::vehicules::{self as vehicules_, Engin, RapportAccident};

// --- Les équipages de la session -----------------------------------------------------------------------------

/// Un combattant de la session, où qu'il soit (hors combat, ou dans les combattants du combat en cours).
fn trouver<'a>(
    joueur: &'a mut Place,
    pnj: &'a mut IndexMap<String, Place>,
    combattants: Option<&'a mut Vec<Combattant>>,
    identifiant: &str,
) -> Option<&'a mut Combattant> {
    let place = if identifiant == JOUEUR {
        joueur
    } else {
        pnj.get_mut(identifiant)?
    };
    match place {
        Place::Ici(c) => Some(c),
        Place::EnCombat(i) => combattants?.get_mut(*i),
    }
}

/// Les pilotes et les véhicules de la session, empruntés à part de ses dés : chacun conduit son véhicule (celui du
/// joueur, ou celui donné au PNJ à sa création), ou court.
struct Equipage<'a> {
    joueur: &'a mut Place,
    pnj: &'a mut IndexMap<String, Place>,
    combattants: Option<&'a mut Vec<Combattant>>,
    vehicule: &'a mut Option<Engin>,
    engins: &'a mut IndexMap<String, Engin>,
}

impl Equipages for Equipage<'_> {
    type Pilote = Combattant;

    fn equipage(&mut self, identifiant: &str) -> Option<(&mut Combattant, Option<&mut Engin>)> {
        let c = trouver(
            self.joueur,
            self.pnj,
            self.combattants.as_deref_mut(),
            identifiant,
        )?;
        let engin = if identifiant == JOUEUR {
            self.vehicule.as_mut()
        } else {
            self.engins.get_mut(identifiant)
        };
        Some((c, engin))
    }
}

/// La session éclatée : ses dés (ceux du combat s'il y en a un), ses équipages et le curseur de l'univers.
struct Eclats<'a> {
    des: &'a mut Des,
    equipage: Equipage<'a>,
    curseur: Curseur,
}

fn eclater(session: &mut Session) -> Eclats<'_> {
    let Session {
        joueur,
        pnj,
        combat,
        des,
        vehicule,
        engins,
        univers,
        ..
    } = session;
    let (des, combattants) = match combat {
        Some(c) => (&mut c.des, Some(&mut c.combattants)),
        None => (des, None),
    };
    Eclats {
        des,
        curseur: univers.curseur,
        equipage: Equipage {
            joueur,
            pnj,
            combattants,
            vehicule,
            engins,
        },
    }
}

/// Comment un accident blesse un occupant : la blessure grave et l'agonie du combat (`session.blesser`).
fn blessure(curseur: Curseur) -> impl FnMut(&mut Des, &mut Combattant, i32) -> RapportBlessure {
    move |des, victime, degats| combat_::blesser(des, curseur, victime, degats)
}

// --- Les rapports --------------------------------------------------------------------------------------------

fn rapport_accident(a: &RapportAccident<RapportBlessure>) -> Value {
    let occupants: Vec<Value> = a
        .occupants
        .iter()
        .map(|o| {
            let mut d = proprietes(vec![
                ("qui", Value::from(o.qui.as_str())),
                ("degats", Value::from(o.degats)),
            ]);
            if let Some(b) = &o.blessure {
                d.insert("pv".into(), Value::from(b.pv_apres));
                d.insert("blessure_grave".into(), Value::from(b.blessure_grave));
                d.insert("etat".into(), Value::from(b.etat.valeur()));
            }
            Value::Object(d)
        })
        .collect();
    json!({"vehicule": a.vehicule, "vitesse": a.vitesse, "structure_perdue": a.structure_perdue, "etat": a.etat,
           "occupants": occupants})
}

fn rapport_round(r: &RapportRound<RapportBlessure>, session: &Session) -> Resultat_ {
    let mut resultat = proprietes(vec![
        ("round", Value::from(r.round)),
        ("zone", Value::from(r.zone.as_str())),
        ("evenement", Value::from(r.evenement.valeur())),
    ]);
    if !r.obstacles.is_empty() {
        let obstacles: Vec<Value> = r
            .obstacles
            .iter()
            .map(|o| {
                let mut d = proprietes(vec![("qui", Value::from(o.qui.as_str()))]);
                d = fusion(d, resume(&o.test));
                d.insert("effet".into(), Value::from(o.effet.as_str()));
                Value::Object(d)
            })
            .collect();
        resultat.insert("obstacles".into(), Value::Array(obstacles));
    }
    let duels: Vec<Value> = r
        .duels
        .iter()
        .map(|d| {
            let mut duel = proprietes(vec![
                ("poursuivant", Value::from(d.poursuivant.as_str())),
                ("gagnant", texte_ou_null(d.gagnant.as_deref())),
                ("crans", Value::from(d.crans)),
                ("distance", Value::from(d.distance.as_str())),
            ]);
            if let Some(f) = &d.fuyard_test {
                duel.insert("fuyard".into(), Value::Object(resume(f)));
                let p = d
                    .poursuivant_test
                    .as_ref()
                    .map_or(Value::Null, |p| Value::Object(resume(p)));
                duel.insert("jet_poursuivant".into(), p);
            }
            if !d.effets.is_empty() {
                duel.insert("effets".into(), en_json(&d.effets));
            }
            Value::Object(duel)
        })
        .collect();
    if !duels.is_empty() {
        resultat.insert("duels".into(), Value::Array(duels));
    }
    if !r.accidents.is_empty() {
        resultat.insert(
            "accidents".into(),
            Value::Array(r.accidents.iter().map(rapport_accident).collect()),
        );
    }
    if !r.effets.is_empty() {
        resultat.insert("effets".into(), en_json(&r.effets));
    }
    if let Some(zone) = &r.nouvelle_zone {
        resultat.insert("nouvelle_zone".into(), Value::from(zone.as_str()));
    }
    let distances = etat_poursuite(session)
        .get("distances")
        .cloned()
        .unwrap_or(Value::Null);
    resultat.insert("distances".into(), distances);
    if let Some(issue) = &r.issue {
        resultat.insert("issue".into(), Value::from(issue.as_str()));
    }
    Ok(resultat)
}

fn vehicule_du_joueur(session: &Session) -> Result<&Engin, ErreurOutil> {
    session
        .vehicule
        .as_ref()
        .ok_or_else(|| ErreurOutil::new("Le joueur n'a pas de véhicule."))
}

/// Le véhicule de quelqu'un, ou le refus s'il n'en a pas.
fn engin_de<'a>(session: &'a Session, identifiant: &str) -> Result<&'a Engin, ErreurOutil> {
    match session.engin(identifiant)? {
        Some(e) => Ok(e),
        None => Err(ErreurOutil(format!(
            "{} n'a pas de véhicule.",
            session.nom_du_combattant(identifiant)
        ))),
    }
}

/// Le véhicule de quelqu'un, pris à part du reste de la session.
fn engin_mut<'a>(
    vehicule: &'a mut Option<Engin>,
    engins: &'a mut IndexMap<String, Engin>,
    identifiant: &str,
) -> Option<&'a mut Engin> {
    if identifiant == JOUEUR {
        vehicule.as_mut()
    } else {
        engins.get_mut(identifiant)
    }
}

/// Les véhicules de deux combattants différents, pris ensemble.
fn deux_engins<'a>(
    vehicule: &'a mut Option<Engin>,
    engins: &'a mut IndexMap<String, Engin>,
    a: &str,
    b: &str,
) -> (Option<&'a mut Engin>, Option<&'a mut Engin>) {
    if a == b {
        return (engin_mut(vehicule, engins, a), None);
    }
    if a == JOUEUR {
        return (vehicule.as_mut(), engins.get_mut(b));
    }
    if b == JOUEUR {
        return (engins.get_mut(a), vehicule.as_mut());
    }
    let [x, y] = engins.get_disjoint_mut([a, b]);
    (x, y)
}

fn en_combat_avec_vehicules(s: &Session) -> bool {
    s.combat.is_some() && !s.univers.vehicules.is_empty()
}

fn armes_montees(s: &Session) -> Vec<String> {
    let noms: std::collections::BTreeSet<String> = s
        .univers
        .vehicules
        .iter()
        .flat_map(|v| v.armes_montees.iter())
        .filter_map(|m| m.get("arme").and_then(Value::as_str).map(str::to_string))
        .collect();
    noms.into_iter().collect()
}

fn drones(s: &Session) -> Vec<String> {
    s.univers
        .vehicules
        .iter()
        .filter(|v| v.drone())
        .map(|v| v.nom.clone())
        .collect()
}

// --- Piloter, réparer ----------------------------------------------------------------------------------------

pub(super) const PILOTER: Outil = Outil {
    nom: "piloter",
    description: "Une manœuvre risquée au volant ou en selle (dérapage, se faufiler, sauter un obstacle, vitesse \
                  excessive) : jet de Pilotage plus la maniabilité. Conduire normalement ne demande aucun jet. En \
                  combat, c'est une action simple. Maladresse : l'accident.",
    parametres: |_| objet(proprietes(vec![("difficulte", difficulte_schema())]), &[]),
    fonction: piloter,
    disponible: |s| s.vehicule.is_some(),
};

fn piloter(session: &mut Session, a: &Arguments) -> Resultat_ {
    vehicule_du_joueur(session)?;
    let difficulte = valeur_de(&DIFFICULTES, a.texte_ou("difficulte", "normale"))?;
    if session.combat.is_some() {
        let i = session.participant(JOUEUR)?;
        session.combat_en_cours_mut()?.action_simple(i)?;
    }
    let r = {
        let Eclats {
            des,
            mut equipage,
            curseur,
        } = eclater(session);
        let mut blesser = blessure(curseur);
        let joueur = trouver(
            equipage.joueur,
            equipage.pnj,
            equipage.combattants.as_deref_mut(),
            JOUEUR,
        )
        .ok_or_else(|| ErreurOutil::new("Le joueur est introuvable."))?;
        let engin = equipage
            .vehicule
            .as_mut()
            .ok_or_else(|| ErreurOutil::new("Le joueur n'a pas de véhicule."))?;
        vehicules_::piloter(des, joueur, engin, difficulte, &mut [], Some(&mut blesser))?
    };
    let mut resultat = proprietes(vec![("vehicule", Value::from(r.vehicule.as_str()))]);
    resultat = fusion(resultat, test(&r.test));
    if r.cale {
        resultat.insert(
            "cale".into(),
            Value::from("Le moteur cale : le véhicule usé refuse de repartir pour l'instant."),
        );
    }
    if let Some(accident) = &r.accident {
        resultat.insert("accident".into(), rapport_accident(accident));
    }
    Ok(resultat)
}

pub(super) const REPARER: Outil = Outil {
    nom: "reparer",
    description: "Réparer le véhicule du joueur (ou soigner sa monture), hors combat : une fois par demi-journée. \
                  Facile en atelier ; une épave ne se répare qu'en atelier.",
    parametres: |s| {
        objet(
            proprietes(vec![
                (
                    "reparateur",
                    ids_schema(s, "Qui répare : le joueur ou un PNJ (mécano, palefrenier)."),
                ),
                ("atelier", super::booleen("Dans un atelier (ou une écurie) ?")),
            ]),
            &["reparateur"],
        )
    },
    fonction: reparer,
    disponible: |s| s.vehicule.is_some(),
};

fn reparer(session: &mut Session, a: &Arguments) -> Resultat_ {
    if session.combat.is_some() {
        return Err(ErreurOutil::new("On ne répare pas en plein combat."));
    }
    vehicule_du_joueur(session)?;
    let reparateur = a.texte("reparateur")?;
    session.combattant(reparateur)?;
    let moment = session.moment;
    let (r, etat) = {
        let Eclats {
            des, mut equipage, ..
        } = eclater(session);
        let qui = trouver(
            equipage.joueur,
            equipage.pnj,
            equipage.combattants.as_deref_mut(),
            reparateur,
        )
        .ok_or_else(|| ErreurOutil(format!("« {reparateur} » est introuvable.")))?;
        let engin = equipage
            .vehicule
            .as_mut()
            .ok_or_else(|| ErreurOutil::new("Le joueur n'a pas de véhicule."))?;
        let r = vehicules_::reparer(des, qui, engin, moment, a.oui("atelier"))?;
        (r, engin.etat())
    };
    let mut resultat = proprietes(vec![("vehicule", Value::from(r.vehicule.as_str()))]);
    resultat = fusion(resultat, resume(&r.test));
    resultat.insert("structure_rendue".into(), Value::from(r.structure_rendue));
    resultat.insert("structure".into(), Value::from(r.structure));
    resultat.insert("etat".into(), Value::from(etat));
    Ok(resultat)
}

// --- La poursuite --------------------------------------------------------------------------------------------

pub(super) const DEBUT_POURSUITE: Outil = Outil {
    nom: "debut_poursuite",
    description: "Commencer une poursuite, en véhicule, en selle ou à pied. Le fuyard et ses poursuivants : chacun \
                  avec son véhicule (celui du joueur, ou celui donné au PNJ à sa création), sinon à pied. Elle \
                  commence en général à « proche ». Ensuite, un round_poursuite par round.",
    parametres: |s| {
        let base = proprietes(vec![
            ("fuyard", ids_schema(s, "Celui qui fuit.")),
            (
                "poursuivants",
                json!({"type": "array", "items": enum_(s.ids(), ""), "description": "Ceux qui le poursuivent."}),
            ),
            (
                "zone",
                enum_(
                    ZONES.iter().map(|(z, _)| *z),
                    "Où commence la poursuite (le décor suit le genre).",
                ),
            ),
            ("distance", enum_(&DISTANCES[..3], "La distance de départ.")),
        ]);
        objet(
            fusion(base, dehors(s, "la poursuite a lieu")),
            &["fuyard", "poursuivants", "zone"],
        )
    },
    fonction: debut_poursuite,
    disponible: |s| s.poursuite.is_none(),
};

fn debut_poursuite(session: &mut Session, a: &Arguments) -> Resultat_ {
    let fuyard = a.texte("fuyard")?;
    let poursuivants = a.textes("poursuivants");
    let zone = a.texte("zone")?;
    let distance = a.texte_ou("distance", "proche");
    if poursuivants.iter().any(|p| p == fuyard) {
        return Err(ErreurOutil::new("Le fuyard ne se poursuit pas lui-même."));
    }
    session.engin(fuyard)?;
    let mut uniques: Vec<&str> = Vec::new();
    for p in &poursuivants {
        session.engin(p)?;
        if !uniques.contains(&p.as_str()) {
            uniques.push(p);
        }
    }
    let cran = DISTANCES
        .iter()
        .position(|d| *d == distance)
        .ok_or_else(|| ErreurOutil(format!("'{distance}' is not in list")))? as i32;
    let distances: IndexMap<String, i32> = poursuivants.iter().map(|p| (p.clone(), cran)).collect();
    let malus = if a.oui("dehors") {
        meteo::malus_poursuite_a_pied(session.monde.as_ref())
    } else {
        0
    };
    let (p, vehicules) = {
        let Eclats { mut equipage, .. } = eclater(session);
        let p = Poursuite::nouvelle(fuyard, &uniques, zone, distances, malus, &mut equipage)?;
        let mut vehicules = Vec::new();
        for id in std::iter::once(fuyard).chain(uniques.iter().copied()) {
            let engin = engin_mut(equipage.vehicule, equipage.engins, id).map(|e| e.nom().to_string());
            vehicules.push((id.to_string(), engin));
        }
        (p, vehicules)
    };
    session.poursuite = Some(p);
    let tous_en_vehicule = vehicules.iter().all(|(_, e)| e.is_some());
    let vehicules: super::Dict = vehicules
        .into_iter()
        .map(|(id, e)| (id, Value::from(e.unwrap_or_else(|| "à pied".to_string()))))
        .collect();
    let mut resultat = etat_poursuite(session);
    resultat.insert("vehicules".into(), Value::Object(vehicules));
    if malus != 0 && !tous_en_vehicule {
        let temps = session
            .monde
            .as_ref()
            .and_then(meteo::temps)
            .unwrap_or_else(|| "None".into());
        resultat.insert(
            "meteo".into(),
            Value::from(format!("{temps} : {malus} à chaque jet de ceux qui courent")),
        );
    }
    Ok(resultat)
}

pub(super) const ROUND_POURSUITE: Outil = Outil {
    nom: "round_poursuite",
    description: "Un round de poursuite : le moteur tire l'événement de la route, fait passer les obstacles, lance \
                  les jets opposés de Pilotage et déplace les distances. Au contact, on peut se battre ; semé, c'est \
                  fini.",
    parametres: |s| {
        objet(
            proprietes(vec![
                (
                    "difficulte",
                    enum_(DIFFICULTES.map(|(n, _)| n), "Le terrain, la même pour tous."),
                ),
                (
                    "nitro",
                    json!({"type": "array", "items": enum_(s.ids(), ""),
                           "description": "Ceux qui allument leur nitro."}),
                ),
                (
                    "raccourci",
                    super::booleen("Le fuyard tente le raccourci s'il se présente."),
                ),
                (
                    "vers_zone",
                    enum_(
                        ZONES.iter().map(|(z, _)| *z),
                        "Sur une réussite majeure, le fuyard entraîne la poursuite là (une zone voisine).",
                    ),
                ),
                (
                    "abandons",
                    json!({"type": "array", "items": enum_(s.ids(), ""),
                           "description": "Les poursuivants qui renoncent (blessés, à court de carburant…)."}),
                ),
            ]),
            &[],
        )
    },
    fonction: round_poursuite,
    disponible: |s| s.poursuite.is_some(),
};

fn round_poursuite(session: &mut Session, a: &Arguments) -> Resultat_ {
    let Some(mut p) = session.poursuite.take() else {
        return Err(ErreurOutil::new(
            "Aucune poursuite en cours : appelle d'abord debut_poursuite.",
        ));
    };
    let joue = jouer_round(session, &mut p, a);
    session.poursuite = Some(p);
    match joue? {
        Some(r) => rapport_round(&r, session),
        None => Ok(etat_poursuite(session)),
    }
}

/// Les abandons, puis le round (`None` si la poursuite est déjà finie).
fn jouer_round(
    session: &mut Session,
    p: &mut Poursuite,
    a: &Arguments,
) -> Result<Option<RapportRound<RapportBlessure>>, ErreurOutil> {
    for i in a.textes("abandons") {
        p.abandonner(&i)?;
    }
    if p.issue.is_some() {
        return Ok(None);
    }
    let options = OptionsRound {
        difficulte: valeur_de(&DIFFICULTES, a.texte_ou("difficulte", "normale"))?,
        nitro: a.textes("nitro").into_iter().collect(),
        raccourci: a.oui("raccourci"),
        vers_zone: a.texte_opt("vers_zone").map(str::to_string),
    };
    let Eclats {
        des,
        mut equipage,
        curseur,
    } = eclater(session);
    let mut blesser = blessure(curseur);
    Ok(Some(p.jouer_round(
        des,
        &mut equipage,
        &options,
        Some(&mut blesser),
    )?))
}

pub(super) const FIN_POURSUITE: Outil = Outil {
    nom: "fin_poursuite",
    description: "Finir la poursuite (semé, rattrapé, ou le combat commence).",
    parametres: |_| objet(super::Dict::new(), &[]),
    fonction: fin_poursuite,
    disponible: |s| s.poursuite.is_some(),
};

fn fin_poursuite(session: &mut Session, _: &Arguments) -> Resultat_ {
    if session.poursuite.is_none() {
        return Err(ErreurOutil::new("Aucune poursuite en cours."));
    }
    let etat = etat_poursuite(session);
    session.poursuite = None;
    Ok(etat)
}

// --- Se battre en véhicule -----------------------------------------------------------------------------------

pub(super) const TIRER_SUR_VEHICULE: Outil = Outil {
    nom: "tirer_sur_vehicule",
    description: "Tirer sur un véhicule (action simple) : sa carrosserie (les dégâts moins le blindage vont à sa \
                  structure) ou ses pneus et son moteur (difficile, sans dégâts, un cran de vitesse en moins). Pour \
                  toucher un occupant, attaquer avec un couvert partiel (lourd si le véhicule est blindé).",
    parametres: |s| {
        let base = proprietes(vec![
            ("attaquant", ids_schema(s, "Qui tire.")),
            ("vehicule_de", ids_schema(s, "Le conducteur du véhicule visé.")),
            ("partie", enum_(["carrosserie", "pneus"], "")),
            ("difficulte", difficulte_schema()),
        ]);
        objet(fusion(base, tireur(s)), &["attaquant", "vehicule_de"])
    },
    fonction: tirer_sur_vehicule,
    disponible: en_combat_avec_vehicules,
};

fn tirer_sur_vehicule(session: &mut Session, a: &Arguments) -> Resultat_ {
    let attaquant = a.texte("attaquant")?;
    let vehicule_de = a.texte("vehicule_de")?;
    let qui = session.participant(attaquant)?;
    let arme = session.combattant(attaquant)?.arme_en_main().clone();
    session.verifier_portee(attaquant, vehicule_de, &arme)?;
    session.combat_en_cours()?;
    engin_de(session, vehicule_de)?;
    let difficulte = valeur_de(&DIFFICULTES, a.texte_ou("difficulte", "normale"))?;
    let r = {
        let Session {
            combat,
            vehicule,
            engins,
            ..
        } = session;
        let combat = combat
            .as_mut()
            .ok_or_else(|| ErreurOutil::new("Aucun combat en cours."))?;
        let engin =
            engin_mut(vehicule, engins, vehicule_de).ok_or_else(|| ErreurOutil::new("Pas de véhicule."))?;
        combat.tirer_sur_vehicule(
            qui,
            engin,
            a.texte_ou("partie", "carrosserie"),
            a.texte_ou("tireur", "à pied"),
            difficulte,
        )?
    };
    let mut resultat = proprietes(vec![
        ("attaquant", Value::from(r.attaquant.as_str())),
        ("vehicule", Value::from(r.vehicule.as_str())),
        ("partie", Value::from(r.partie.as_str())),
        ("touche", Value::from(r.touche)),
        ("etat", Value::from(r.etat.as_str())),
    ]);
    if let Some(attaque) = &r.attaque {
        resultat.insert("attaque".into(), Value::Object(resume(attaque)));
    }
    if r.degats_bruts != 0 {
        resultat.insert("degats_bruts".into(), Value::from(r.degats_bruts));
        resultat.insert("blindage".into(), Value::from(r.blindage));
        resultat.insert("structure_perdue".into(), Value::from(r.structure_perdue));
    }
    if !r.effets.is_empty() {
        resultat.insert("effets".into(), en_json(&r.effets));
    }
    Ok(resultat)
}

pub(super) const EPERONNER: Outil = Outil {
    nom: "eperonner",
    description: "Éperonner (action simple), au contact seulement : Pilotage contre Pilotage, ou contre l'Esquive \
                  d'un piéton. Les dégâts suivent le gabarit du véhicule ; l'attaquant en prend la moitié.",
    parametres: |s| {
        objet(
            proprietes(vec![
                (
                    "attaquant",
                    ids_schema(s, "Celui qui conduit le véhicule qui éperonne."),
                ),
                (
                    "cible",
                    ids_schema(s, "Le conducteur du véhicule visé, ou le piéton."),
                ),
            ]),
            &["attaquant", "cible"],
        )
    },
    fonction: eperonner,
    disponible: en_combat_avec_vehicules,
};

fn eperonner(session: &mut Session, a: &Arguments) -> Resultat_ {
    let attaquant = a.texte("attaquant")?;
    let cible = a.texte("cible")?;
    if let Some(p) = session.poursuite.as_ref().filter(|p| p.issue.is_none())
        && (attaquant == p.fuyard || cible == p.fuyard)
    {
        let autre = if attaquant == cible {
            return Err(ErreurOutil::new("pop from an empty set"));
        } else if attaquant == p.fuyard {
            cible
        } else {
            attaquant
        };
        if p.distances
            .get(autre)
            .is_some_and(|d| *d != poursuite_::AU_CONTACT)
        {
            return Err(ErreurOutil(format!(
                "Pour éperonner, il faut être au contact (distance : {}).",
                p.distance(autre).unwrap_or_default()
            )));
        }
    }
    session.combat_en_cours()?;
    let qui = session.participant(attaquant)?;
    engin_de(session, attaquant)?;
    let vise = session.participant(cible)?;
    session.engin(cible)?;
    let r = {
        let Session {
            combat,
            vehicule,
            engins,
            ..
        } = session;
        let combat = combat
            .as_mut()
            .ok_or_else(|| ErreurOutil::new("Aucun combat en cours."))?;
        let (engin, engin_cible) = deux_engins(vehicule, engins, attaquant, cible);
        let engin = engin.ok_or_else(|| ErreurOutil::new("Pas de véhicule."))?;
        combat.eperonner(qui, engin, vise, engin_cible)?
    };
    let mut resultat = proprietes(vec![
        ("attaquant", Value::from(r.attaquant.as_str())),
        ("cible", Value::from(r.cible.as_str())),
        ("attaque", Value::Object(resume(&r.attaque))),
        ("defense", Value::Object(resume(&r.defense))),
        ("touche", Value::from(r.touche)),
    ]);
    if r.touche {
        resultat.insert("degats".into(), Value::from(r.degats));
        resultat.insert("recul".into(), Value::from(r.recul));
        if let Some(structure) = r.structure_cible {
            resultat.insert("structure_cible".into(), Value::from(structure));
        }
        if let Some(b) = &r.blessure {
            resultat.insert("pv".into(), Value::from(b.pv_apres));
            resultat.insert("blessure_grave".into(), Value::from(b.blessure_grave));
            resultat.insert("etat".into(), Value::from(b.etat.valeur()));
        }
    }
    if !r.effets.is_empty() {
        resultat.insert("effets".into(), en_json(&r.effets));
    }
    Ok(resultat)
}

pub(super) const TIRER_ARME_MONTEE: Outil = Outil {
    nom: "tirer_arme_montee",
    description: "Tirer avec une arme montée sur un véhicule (action simple), sans malus : elle est stabilisée. Une \
                  arme de zone montée (lance-grenades, roquettes) touche toute la zone, comme attaquer_zone.",
    parametres: |s| {
        objet(
            proprietes(vec![
                (
                    "attaquant",
                    ids_schema(
                        s,
                        "Qui tire (un passager, ou le conducteur avec un pilote automatique).",
                    ),
                ),
                (
                    "vehicule_de",
                    ids_schema(s, "Le conducteur du véhicule qui porte l'arme."),
                ),
                ("arme", enum_(armes_montees(s), "")),
                ("cible", ids_schema(s, "Pour une arme ordinaire : qui est visé.")),
                (
                    "cibles",
                    liste_ids(s, "Pour une arme de zone : tous ceux qui sont dans la zone."),
                ),
                (
                    "couvert",
                    enum_(COUVERTS.map(|(n, _)| n), "Le couvert de la cible."),
                ),
            ]),
            &["attaquant", "vehicule_de", "arme"],
        )
    },
    fonction: tirer_arme_montee,
    disponible: |s| en_combat_avec_vehicules(s) && !armes_montees(s).is_empty(),
};

fn tirer_arme_montee(session: &mut Session, a: &Arguments) -> Resultat_ {
    let attaquant = a.texte("attaquant")?;
    let vehicule_de = a.texte("vehicule_de")?;
    let arme = a.texte("arme")?;
    let engin = engin_de(session, vehicule_de)?;
    let portees: Vec<&str> = engin
        .modele
        .armes_montees
        .iter()
        .map(|m| m.get("arme").and_then(Value::as_str).unwrap_or_default())
        .collect();
    if !portees.contains(&arme) {
        let montees = if portees.is_empty() {
            "aucune".to_string()
        } else {
            portees.join(", ")
        };
        return Err(ErreurOutil(format!(
            "{} ne porte pas de {arme} (armes montées : {montees}).",
            engin.nom()
        )));
    }
    let qui = session.participant(attaquant)?;
    let montee = session.univers.arme(arme)?.clone();
    let c = session.combattant_mut(attaquant)?;
    let en_main = c.arme.replace(montee.clone());
    if !c.munitions.contains_key(&montee.nom) {
        charger(c, &montee);
    }
    let resultat = tirer_avec(session, a, qui, attaquant, &montee);
    session.combattant_mut(attaquant)?.arme = en_main;
    resultat
}

/// Le tir de l'arme montée, une fois en main.
fn tirer_avec(
    session: &mut Session,
    a: &Arguments,
    qui: usize,
    attaquant: &str,
    montee: &crate::equipement::Arme,
) -> Resultat_ {
    session.combat_en_cours()?;
    if montee.zone.as_deref().is_some_and(|z| !z.is_empty()) {
        let cibles: Vec<usize> = a
            .textes("cibles")
            .iter()
            .map(|x| session.participant(x))
            .collect::<Result<_, _>>()?;
        let options = OptionsZone {
            tireur: "tourelle",
            ..OptionsZone::default()
        };
        let r = session
            .combat_en_cours_mut()?
            .attaquer_zone(qui, &cibles, options)?;
        return Ok(rapport_zone(&r));
    }
    let Some(cible) = a.texte_opt("cible") else {
        return Err(ErreurOutil::new("Précise la cible."));
    };
    session.verifier_portee(attaquant, cible, montee)?;
    let vise = session.participant(cible)?;
    let options = OptionsAttaque {
        couvert: valeur_de(&COUVERTS, a.texte_ou("couvert", "aucun"))?,
        tireur: "tourelle",
        ..OptionsAttaque::default()
    };
    let r = session.combat_en_cours_mut()?.attaquer(qui, vise, options)?;
    Ok(rapport_attaque(&r))
}

pub(super) const LANCE_FUMIGENES: Outil = Outil {
    nom: "lance_fumigenes",
    description: "Déclencher les lance-fumigènes d'un véhicule (action mineure, une fois par scène) : un écran de \
                  fumée, couvert lourd (−40) pendant 3 rounds. Les leurres et le blindage IEM jouent tout seuls.",
    parametres: |s| {
        objet(
            proprietes(vec![("qui", ids_schema(s, "Le conducteur du véhicule."))]),
            &["qui"],
        )
    },
    fonction: lance_fumigenes,
    disponible: |s| {
        en_combat_avec_vehicules(s)
            && s.univers
                .vehicules
                .iter()
                .any(|v| v.a(vehicules_::LANCE_FUMIGENES))
    },
};

fn lance_fumigenes(session: &mut Session, a: &Arguments) -> Resultat_ {
    let qui = a.texte("qui")?;
    session.combat_en_cours()?;
    engin_de(session, qui)?;
    let nom = {
        let Session { vehicule, engins, .. } = session;
        let engin = engin_mut(vehicule, engins, qui).ok_or_else(|| ErreurOutil::new("Pas de véhicule."))?;
        engin.utiliser(vehicules_::LANCE_FUMIGENES)?;
        engin.nom().to_string()
    };
    let i = session.participant(qui)?;
    let c = session.combat_en_cours_mut()?;
    c.agir(i, TypeAction::Mineure)?;
    c.fumee = combat_::ROUNDS_FUMEE;
    Ok(proprietes(vec![
        ("vehicule", Value::from(nom)),
        ("fumee_rounds", Value::from(c.fumee)),
    ]))
}

// --- Les drones ----------------------------------------------------------------------------------------------

pub(super) const LANCER_DRONE: Outil = Outil {
    nom: "lancer_drone",
    description: "Lancer un drone : il devient un combattant, avec un identifiant. Autonome, il agit à son tour \
                  avec un score de 40 ; télépiloté, il agit avec l'action simple de son opérateur et son Pilotage \
                  (un seul drone par opérateur). Une IEM le grille, sauf blindage.",
    parametres: |s| {
        objet(
            proprietes(vec![
                (
                    "identifiant",
                    super::texte_libre("Court et unique, par exemple drone_1."),
                ),
                ("modele", enum_(drones(s), "")),
                ("camp", enum_(["ennemis", "allies", "neutres"], "")),
                (
                    "operateur",
                    ids_schema(
                        s,
                        "Pour un drone télépiloté : qui le pilote. Sans opérateur, il est autonome.",
                    ),
                ),
            ]),
            &["identifiant", "modele", "camp"],
        )
    },
    fonction: lancer_drone,
    disponible: |s| !drones(s).is_empty(),
};

fn lancer_drone(session: &mut Session, a: &Arguments) -> Resultat_ {
    let identifiant = a.texte("identifiant")?;
    let modele = a.texte("modele")?;
    let camp = a.texte("camp")?;
    let operateur = a.texte_opt("operateur").filter(|o| !o.is_empty());
    identifiant_valide(identifiant)?;
    if identifiant == JOUEUR || session.a_le_pnj(identifiant) {
        return Err(ErreurOutil(format!(
            "L'identifiant « {identifiant} » est déjà pris."
        )));
    }
    let vehicule = session.univers.vehicule(modele)?.clone();
    if !vehicule.drone() {
        return Err(ErreurOutil(format!("{modele} n'est pas un drone.")));
    }
    let mut nom_operateur = None;
    if let Some(op) = operateur {
        let nom = session.combattant(op)?.nom().to_string();
        let deja = session.pnj().iter().any(|d| {
            session.operateur(d) == Some(op) && session.combattant(d).is_ok_and(Combattant::conscient)
        });
        if deja {
            return Err(ErreurOutil(format!(
                "{nom} pilote déjà un drone : un seul à la fois."
            )));
        }
        nom_operateur = Some(nom);
    }
    let nom_arme = vehicule
        .arme_integree
        .clone()
        .filter(|n| !n.is_empty())
        .or_else(|| {
            vehicule
                .armes_montees
                .first()
                .and_then(|m| m.get("arme").and_then(Value::as_str).map(str::to_string))
        });
    let arme = nom_arme.and_then(|n| session.univers.armes.iter().find(|a| a.nom == n).cloned());
    let drone = combattant_drone(Engin::nouveau(vehicule), camp, arme, None, false);
    session.ranger_drone(identifiant, drone, operateur)?;
    let mode = match &nom_operateur {
        Some(nom) => format!("télépiloté par {nom}"),
        None => "autonome".to_string(),
    };
    let c = session.combattant(identifiant)?;
    let resultat = proprietes(vec![
        ("pnj", Value::from(identifiant)),
        ("drone", Value::from(modele)),
        ("mode", Value::from(mode)),
    ]);
    Ok(fusion(resultat, etat_combattant(session, identifiant, c)))
}
