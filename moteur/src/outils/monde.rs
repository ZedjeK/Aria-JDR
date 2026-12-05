//! Les outils du monde (REGLES.md 14.3 à 14.11) : l'état du monde autour du joueur, accepter une offre de mission,
//! les mêlées, la réputation, les indices de la trame (`outils.py`, de `monde` à `indice`, avec `_fin_de_melee` et
//! `_preparer_la_finale`).

use serde_json::{Value, json};

use super::argent::{attitude_schema, au_calme, marchandage, marchander_schema, rapport_marchandage};
use super::socle::{competences_triees, socle_de};
use super::{
    Arguments, ErreurOutil, MeleeEnCours, Outil, Resultat_, Session, des_de, en_json, enum_, fusion, objet,
    proprietes, test,
};
use crate::combat::{Combattant, FichePnj, ReserveCombattant};
use crate::equipement::Arme;
use crate::gains;
use crate::inventaire::{CHARGEURS_DU_PNJ, ReservePnj};
use crate::lieux;
use crate::meteo;
use crate::missions;
use crate::monde::{self as monde_, Reputation};
use crate::personnage::{Dict, Etat};
use crate::progression;
use crate::rencontres;
use crate::resolution::{Degre, Difficulte, tester};
use crate::temps::Periode;
use crate::trame;

/// Ce que valent les hommes d'une faction dans une mêlée : combat, PV.
pub const MENACES_DE_FACTION: [(&str, (i32, i32)); 5] = [
    (monde_::GANG, (50, 12)),
    (monde_::CORPORATION, (65, 14)),
    (monde_::AUTORITES, (60, 14)),
    (monde_::SYNDICAT, (50, 12)),
    (monde_::MILICE, (55, 12)),
];
pub const ADVERSAIRES_DE_MELEE: usize = 2;
pub const BONUS_PREPARATIF: [(Degre, i32); 4] = [
    (Degre::Complication, 1),
    (Degre::Reussite, 1),
    (Degre::Majeure, 2),
    (Degre::Critique, 3),
];
pub const ACTES: [(&str, i32); 3] = [
    ("un de ses hommes tué devant témoin", -1),
    ("une trahison", -1),
    ("un service rendu", 1),
];
/// En jours : un seul service rendu compte par faction et par semaine.
pub const DELAI_ENTRE_SERVICES: i64 = 7;

fn sans_monde() -> ErreurOutil {
    ErreurOutil::new("Cette campagne n'a pas de monde.")
}

fn avec_monde(s: &Session) -> bool {
    s.monde.is_some() && s.combat.is_none()
}

fn avec_trame(s: &Session) -> bool {
    s.monde
        .as_ref()
        .and_then(trame::trame_de)
        .is_some_and(|t| !trame::finie(&t) && s.combat.is_none())
}

fn ami(etat: &monde_::Monde, faction: &str) -> bool {
    matches!(
        monde_::reputation(etat, faction),
        Reputation::Ami | Reputation::Membre
    )
}

fn menace_de_faction(etat: &monde_::Monde, faction: &str) -> Result<(i32, i32), ErreurOutil> {
    let type_ = &etat
        .factions
        .get(faction)
        .ok_or_else(|| ErreurOutil(format!("'{faction}'")))?
        .type_;
    MENACES_DE_FACTION
        .iter()
        .find(|(t, _)| t == type_)
        .map(|(_, m)| *m)
        .ok_or_else(|| ErreurOutil(format!("'{type_}'")))
}

// --- monde -----------------------------------------------------------------------------------------------------

pub(super) const MONDE: Outil = Outil {
    nom: "monde",
    description: "Lire l'état du monde autour du joueur : le quartier où il se trouve (qui le tient, son contrôle, \
                  qui domine le district), ce que les factions pensent de lui, la mêlée annoncée s'il y en a une, et \
                  les nouvelles qu'il n'a pas encore apprises. Donne « ici » quand il a changé de quartier. Tu ne \
                  décides d'aucun de ces faits : tu les racontes.",
    parametres: |s| {
        let mut quartiers: Vec<String> = s
            .monde
            .as_ref()
            .map(|m| m.quartiers.keys().cloned().collect())
            .unwrap_or_default();
        quartiers.sort();
        objet(
            proprietes(vec![(
                "ici",
                enum_(quartiers, "Le quartier où le joueur se trouve maintenant."),
            )]),
            &[],
        )
    },
    fonction: monde,
    disponible: avec_monde,
};

fn monde(session: &mut Session, a: &Arguments) -> Resultat_ {
    let ici = a.texte_opt("ici").filter(|i| !i.is_empty());
    let jour = session.moment.jour;
    let nuit = session.moment.periode == Periode::Nuit;
    let en_poursuite = session.en_poursuite();
    let cran = session.personnage.borrow().cran.clone();
    let contacts = session.contacts();
    let mut resultat;
    let avant;
    {
        let Session {
            monde,
            combat,
            des,
            univers,
            ..
        } = &mut *session;
        let etat = monde.as_mut().ok_or_else(sans_monde)?;
        avant = etat.ici.clone();
        if let Some(ici) = ici {
            etat.ici = ici.to_string();
        }
        monde_::avancer(etat, des_de(combat, des), jour); // une mêlée peut être annoncée là où il arrive
        resultat = monde_::situation(etat, None)?;
        if meteo::actif(Some(etat)) {
            meteo::avancer(etat, des_de(combat, des), jour);
            let vue = meteo::decrire(etat, &|c| univers.nom_affiche(c).to_string());
            resultat.insert("meteo".into(), en_json(&vue));
        }
        if lieux::actifs(Some(etat)) {
            let quartier = etat.ici.clone();
            lieux::visiter(etat, &quartier);
            let maitre = etat
                .quartiers
                .get(&quartier)
                .map(|q| q.maitre.clone())
                .unwrap_or_default();
            let indique = if ami(etat, &maitre) {
                lieux::reveler(etat)
            } else {
                None
            };
            resultat.insert("lieux".into(), en_json(&lieux::decrire(etat)));
            resultat.insert(
                "consigne_lieux".into(),
                Value::from(
                    "Ces lieux sont ceux du quartier, avec leurs tenanciers : n'en invente aucun qui vende ou qui \
                     soigne. Le décor (rue, toit, appartement) reste libre.",
                ),
            );
            if let Some(indique) = indique {
                resultat.insert(
                    "lieu_indique".into(),
                    Value::from(format!(
                        "{maitre} lui indique un lieu caché du quartier : {}.",
                        indique.nom
                    )),
                );
            }
        }
    }
    let ouvertes = session.offres()?;
    if !ouvertes.is_empty() {
        let vues: Vec<Value> = ouvertes
            .iter()
            .map(|o| Value::Object(missions::resume(o)))
            .collect();
        resultat.insert("offres_de_mission".into(), Value::Array(vues));
    }
    let Session {
        monde, combat, des, ..
    } = &mut *session;
    let etat = monde.as_mut().ok_or_else(sans_monde)?;
    if rencontres::actives(Some(etat))
        && let Some(ici) = ici
        && ici != avant
        && !en_poursuite
        && let Some(croise) = rencontres::tirer(etat, des_de(combat, des), jour, nuit)?
    {
        let mut vue = match en_json(&rencontres::decrire(&croise)) {
            Value::Object(d) => d,
            _ => Dict::new(),
        };
        if croise.offre {
            // la rumeur ouvre une vraie offre, que le moteur tire
            let depart = etat
                .autres
                .get("prochaines_offres")
                .and_then(Value::as_i64)
                .unwrap_or(jour);
            if let Some(mut offre) =
                missions::tirer_offre(etat, des_de(combat, des), depart, &cran, &contacts)
            {
                offre.insert("source".into(), Value::from("rencontre"));
                let id = offre.get("id").cloned().unwrap_or(Value::Null);
                let liste = etat
                    .autres
                    .entry("offres")
                    .or_insert_with(|| Value::Array(Vec::new()));
                if let Value::Array(l) = liste {
                    l.push(Value::Object(offre.clone()));
                }
                let vues = resultat
                    .entry("offres_de_mission")
                    .or_insert_with(|| Value::Array(Vec::new()));
                if let Value::Array(l) = vues {
                    l.push(Value::Object(missions::resume(&offre)));
                }
                vue.insert("offre_de_mission".into(), id);
            }
        }
        resultat.insert("rencontre_de_rue".into(), Value::Object(vue));
    }
    let fraiches = monde_::nouvelles(etat, monde_::NOUVELLES_AU_MJ);
    if !fraiches.is_empty() {
        resultat.insert("nouvelles_du_monde".into(), en_json(&fraiches));
    }
    Ok(resultat)
}

// --- accepter_mission --------------------------------------------------------------------------------------

fn ids_des_offres(s: &Session) -> Vec<String> {
    let ids: Vec<String> = s
        .monde
        .as_ref()
        .and_then(|m| m.autres.get("offres"))
        .and_then(Value::as_array)
        .map(|l| {
            l.iter()
                .filter_map(|o| o.get("id"))
                .map(|id| id.as_str().map_or_else(|| id.to_string(), str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if ids.is_empty() {
        vec!["aucune".to_string()]
    } else {
        ids
    }
}

pub(super) const ACCEPTER_MISSION: Outil = Outil {
    nom: "accepter_mission",
    description: "Faire accepter au joueur une offre de mission tirée par le moteur (voir l'outil monde). Le moteur \
                  ouvre le fil, fixe la récompense et te donne, à toi seul, le retournement s'il y en a un : ne le \
                  dis jamais au joueur, fais-le arriver dans l'histoire. La récompense sera versée par clore_fil, \
                  avec reussie. Le joueur peut marchander : un seul test.",
    parametres: |s| {
        objet(
            proprietes(vec![
                ("offre", enum_(ids_des_offres(s), "")),
                ("marchander", marchander_schema()),
                ("attitude", attitude_schema()),
            ]),
            &["offre"],
        )
    },
    fonction: accepter_mission,
    disponible: |s| {
        au_calme(s)
            && s.monde
                .as_ref()
                .is_some_and(|m| m.autres.get("offres").is_some_and(super::commerce_vrai))
    },
};

/// Un champ d'une offre, écrit comme `str()` de Python.
fn champ(o: &Dict, cle: &str) -> String {
    match o.get(cle) {
        Some(Value::String(s)) => s.clone(),
        None | Some(Value::Null) => "None".to_string(),
        Some(autre) => autre.to_string(),
    }
}

fn accepter_mission(session: &mut Session, a: &Arguments) -> Resultat_ {
    let id_offre = a.texte("offre")?;
    let marchander = a.texte_ou("marchander", "non");
    let attitude = a.texte_ou("attitude", "neutre");
    let etat = session.monde.as_ref().ok_or_else(sans_monde)?;
    let o = missions::offre(etat, id_offre)?;
    let id = champ(&o, "id");
    // refuse un identifiant déjà pris, avant tout test
    let texte = session.memoire.ouvrir_fil(&id, &champ(&o, "texte"))?.texte;
    let amical = ami(
        session.monde.as_ref().ok_or_else(sans_monde)?,
        &champ(&o, "commanditaire"),
    );
    let m = marchandage(session, marchander, if amical { "amical" } else { attitude })?;
    let prime = o.get("prime").and_then(Value::as_i64).unwrap_or(0) as i32;
    let mission = gains::ouvrir_mission(
        &mut session.personnage.borrow_mut(),
        &id,
        &champ(&o, "danger"),
        m.as_ref(),
        prime,
    )?;
    let prise = missions::prendre(session.monde.as_mut().ok_or_else(sans_monde)?, &id)?;
    if let Some(Value::Object(fiche)) = session.personnage.borrow_mut().missions.get_mut(&id) {
        fiche.insert("offre".into(), Value::Object(prise));
    }
    let valeur = |cle: &str| o.get(cle).cloned().unwrap_or(Value::Null);
    let mut resultat = proprietes(vec![
        ("mission", Value::from(id.as_str())),
        ("texte", Value::from(texte)),
        ("commanditaire", valeur("commanditaire")),
        ("cible", valeur("cible")),
        ("lieu", valeur("lieu")),
        ("danger", valeur("danger")),
        ("recompense", Value::from(mission.recompense)),
        ("avance", Value::from(mission.avance)),
        ("argent", Value::from(session.personnage.borrow().argent)),
        ("monnaie", Value::from(session.univers.monnaie.as_str())),
    ]);
    resultat = fusion(resultat, rapport_marchandage(m.as_ref()));
    let vrai = |cle: &str| o.get(cle).is_some_and(super::commerce_vrai);
    if vrai("retournement") {
        resultat.insert("retournement_pour_toi_seul".into(), valeur("retournement"));
    }
    if vrai("principale") {
        let texte = if vrai("finale") {
            "la mission finale de la campagne".to_string()
        } else {
            format!("acte {}", champ(&o, "acte"))
        };
        resultat.insert("mission_principale".into(), Value::from(texte));
    }
    if vrai("finale") {
        resultat = fusion(resultat, preparer_la_finale(session, &o, &id)?);
    }
    if vrai("touche_la_trame") {
        let antagoniste = session
            .monde
            .as_ref()
            .and_then(trame::trame_de)
            .map(|t| t.antagoniste)
            .ok_or_else(|| ErreurOutil::new("'trame'"))?;
        resultat.insert(
            "touche_la_trame".into(),
            Value::from(format!(
                "Un homme {} s'en mêle, ou un indice traîne sur les lieux. Réussie, elle donnera un indice au joueur.",
                monde_::de(&antagoniste)
            )),
        );
    }
    if vrai("camp") {
        resultat.insert(
            "rappel".into(),
            Value::from(format!(
                "C'est une mêlée : fais-le se battre avec l'outil melee, camp « {} ».",
                champ(&o, "camp")
            )),
        );
    }
    Ok(resultat)
}

/// Une arme de poing de l'univers ; à défaut, la première arme qui se porte.
fn arme_de_faction(session: &Session) -> Option<Arme> {
    let armes: Vec<&Arme> = session
        .univers
        .armes
        .iter()
        .filter(|a| !a.montee && !a.usage_unique)
        .collect();
    armes
        .iter()
        .find(|a| a.categorie == "armes de poing")
        .or(armes.first())
        .map(|a| (*a).clone())
}

/// Un homme de faction, rangé dans la session (avec ses chargeurs, si les munitions sont comptées).
fn ranger_homme(session: &mut Session, identifiant: &str, nom: &str, camp: &str, menace: (i32, i32)) {
    let arme = arme_de_faction(session);
    let mut c = Combattant::nouveau(
        FichePnj::nouvelle(nom, menace.0, menace.1),
        camp,
        arme.clone(),
        None,
    );
    if session.a_un_inventaire() {
        c.reserve = Some(ReserveCombattant::Pnj(ReservePnj::nouvelle(
            arme.as_ref(),
            CHARGEURS_DU_PNJ,
        )));
    }
    session.ranger_pnj(identifiant, c);
}

/// Les atouts que le joueur a gagnés pour la mission finale (REGLES.md 14.11), et ce que valent les hommes de
/// l'antagoniste. L'allié des renforts est créé tout de suite.
fn preparer_la_finale(session: &mut Session, offre: &Dict, id: &str) -> Resultat_ {
    let etat = session.monde.as_ref().ok_or_else(sans_monde)?;
    let t = trame::trame_de(etat).ok_or_else(|| ErreurOutil::new("'trame'"))?;
    let mut gagnes = trame::atouts(etat, &champ(offre, "lieu"));
    for atout in &mut gagnes {
        let renforts = atout.get("atout").and_then(Value::as_str) == Some(trame::RENFORTS);
        if renforts && !session.a_le_pnj("allie_finale") {
            let faction = champ(atout, "faction");
            let menace = menace_de_faction(session.monde.as_ref().ok_or_else(sans_monde)?, &faction)?;
            ranger_homme(
                session,
                "allie_finale",
                &format!("Un allié {}", monde_::de(&faction)),
                "allies",
                menace,
            );
            atout.insert("pnj".into(), Value::from("allie_finale"));
        }
    }
    let affaiblie = gagnes
        .iter()
        .any(|a| a.get("atout").and_then(Value::as_str) == Some(trame::FAIBLESSE));
    let (menace, combat) = trame::menace_finale(&t, affaiblie);
    let noms: Vec<Value> = gagnes
        .iter()
        .map(|a| a.get("atout").cloned().unwrap_or(Value::Null))
        .collect();
    if let Some(Value::Object(mission)) = session.personnage.borrow_mut().missions.get_mut(id)
        && let Some(Value::Object(o)) = mission.get_mut("offre")
    {
        o.insert("atouts".into(), Value::Array(noms));
    }
    let atouts = if gagnes.is_empty() {
        Value::from("aucun : il y va sans rien")
    } else {
        Value::Array(gagnes.into_iter().map(Value::Object).collect())
    };
    Ok(proprietes(vec![
        ("atouts", atouts),
        (
            "hommes_de_l_antagoniste",
            Value::from(format!("menace {menace} : combat {combat} (creer_pnj)")),
        ),
    ]))
}

// --- melee -----------------------------------------------------------------------------------------------------

pub(super) const MELEE: Outil = Outil {
    nom: "melee",
    description: "Faire participer le joueur à une mêlée annoncée. « preparer » : un seul préparatif par mêlée, un \
                  test de la compétence qui convient (barricades, guetteurs, piège, brouillage, repérage, complice, \
                  sabotage) ; réussite +1, réussite majeure +2, critique +3 au dé de son camp. « se_battre » : le \
                  moteur crée ses adversaires, joue ensuite le combat (debut_combat) ; à fin_combat, sa victoire \
                  donne +2 à son camp, sa défaite ou sa fuite −2, et la mêlée est jouée. S'il ne fait rien, les dés \
                  décident sans lui.",
    parametres: |s| {
        let mut annoncees = s.monde.as_ref().map(monde_::melees_annoncees).unwrap_or_default();
        if annoncees.is_empty() {
            annoncees.push("aucune".into());
        }
        objet(
            proprietes(vec![
                ("quartier", enum_(annoncees, "")),
                (
                    "camp",
                    enum_(
                        [monde_::ATTAQUE, monde_::DEFENSE],
                        "Le camp qu'il aide : l'attaquant, ou le défenseur.",
                    ),
                ),
                ("action", enum_(["preparer", "se_battre"], "")),
                (
                    "competence",
                    enum_(competences_triees(s), "Pour preparer : la compétence testée."),
                ),
            ]),
            &["quartier", "camp", "action"],
        )
    },
    fonction: melee,
    disponible: |s| {
        avec_monde(s)
            && s.monde
                .as_ref()
                .is_some_and(|m| !monde_::melees_annoncees(m).is_empty())
    },
};

fn melee(session: &mut Session, a: &Arguments) -> Resultat_ {
    let quartier = a.texte("quartier")?;
    let camp = a.texte("camp")?;
    let action = a.texte("action")?;
    if session.melee.is_some() {
        return Err(ErreurOutil::new(
            "Il se bat déjà dans une mêlée : joue le combat, puis fin_combat.",
        ));
    }
    let etat = session.monde.as_ref().ok_or_else(sans_monde)?;
    let camps = monde_::camps(etat, quartier);
    let du_camp = |c: &str| -> Value {
        match &camps {
            Some(x) if c == monde_::ATTAQUE => x.attaque.clone().map_or(Value::Null, Value::from),
            Some(x) if c == monde_::DEFENSE => Value::from(x.defense.as_str()),
            _ => Value::Null,
        }
    };
    let pour = du_camp(camp);
    if action == "preparer" {
        let Some(competence) = a.texte_opt("competence") else {
            return Err(ErreurOutil::new("Pour preparer, précise la compétence testée."));
        };
        let socle = socle_de(session, competence)?;
        // refuse avant le test un camp déjà choisi autrement
        let joueur = monde_::melee_du_joueur(session.monde.as_mut().ok_or_else(sans_monde)?, quartier, camp)?;
        if joueur.preparatif.is_some() {
            return Err(ErreurOutil::new(
                "Un seul préparatif par mêlée : il a déjà préparé celle-ci.",
            ));
        }
        let valeur = session.joueur()?.valeur(&socle)?;
        let t = tester(session.des(), valeur, Difficulte::Normale, false, 0);
        progression::cocher(&mut session.personnage.borrow_mut(), &socle, &t);
        let bonus = BONUS_PREPARATIF
            .iter()
            .find(|(d, _)| *d == t.degre)
            .map_or(0, |(_, b)| *b);
        monde_::preparer(
            session.monde.as_mut().ok_or_else(sans_monde)?,
            quartier,
            camp,
            bonus,
        )?;
        let mut r = proprietes(vec![
            ("quartier", Value::from(quartier)),
            ("camp", Value::from(camp)),
            ("pour", pour),
        ]);
        r = fusion(r, test(&t));
        r.insert("bonus_au_de".into(), Value::from(bonus));
        return Ok(r);
    }
    monde_::melee_du_joueur(session.monde.as_mut().ok_or_else(sans_monde)?, quartier, camp)?;
    let autre_camp = if camp == monde_::ATTAQUE {
        monde_::DEFENSE
    } else {
        monde_::ATTAQUE
    };
    let autre = du_camp(autre_camp);
    let autre_nom = autre
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| ErreurOutil::new("None"))?;
    let menace = menace_de_faction(session.monde.as_ref().ok_or_else(sans_monde)?, &autre_nom)?;
    let mut adversaires = Vec::new();
    for _ in 0..ADVERSAIRES_DE_MELEE {
        let identifiant = (1..1000)
            .map(|n| format!("melee_{n}"))
            .find(|i| !session.a_le_pnj(i))
            .unwrap_or_default();
        ranger_homme(
            session,
            &identifiant,
            &format!("Un homme {}", monde_::de(&autre_nom)),
            "ennemis",
            menace,
        );
        adversaires.push(identifiant);
    }
    session.melee = Some(MeleeEnCours {
        quartier: quartier.to_string(),
        camp: camp.to_string(),
        adversaires: adversaires.clone(),
    });
    Ok(proprietes(vec![
        ("quartier", Value::from(quartier)),
        ("camp", Value::from(camp)),
        ("pour", pour),
        ("contre", autre),
        ("adversaires", en_json(&adversaires)),
        (
            "consigne",
            Value::from("Lance debut_combat avec ces adversaires. La mêlée sera jouée à fin_combat."),
        ),
    ]))
}

/// Le joueur vient de se battre dans une mêlée : victoire s'il est debout et qu'il a mis hors de combat au moins
/// la moitié de ses adversaires. La mêlée est jouée dans la foulée.
pub(super) fn fin_de_melee(session: &mut Session) -> Resultat_ {
    let Some(m) = session.melee.take() else {
        return Ok(Dict::new());
    };
    let hors_de_combat = m
        .adversaires
        .iter()
        .filter(|i| session.a_le_pnj(i))
        .filter(|i| session.combattant(i).is_ok_and(|c| c.fiche.etat() != Etat::Actif))
        .count();
    let victoire =
        session.personnage.borrow().etat == Etat::Actif && hors_de_combat * 2 >= m.adversaires.len();
    let jour = session.moment.jour;
    let Session {
        monde, combat, des, ..
    } = &mut *session;
    let etat = monde.as_mut().ok_or_else(sans_monde)?;
    monde_::se_battre(etat, &m.quartier, &m.camp, victoire)?;
    let r = monde_::resoudre(etat, des_de(combat, des), &m.quartier, Some(jour))?;
    let mut melee = proprietes(vec![
        ("quartier", Value::from(r.quartier.as_str())),
        ("le_joueur_a_gagne_son_combat", Value::from(victoire)),
        ("attaquant", Value::from(r.attaquant.as_str())),
        ("defenseur", Value::from(r.defenseur.as_str())),
        ("vainqueur", Value::from(r.vainqueur().unwrap_or("personne"))),
        ("quartier_pris", Value::from(r.pris)),
        ("controle", Value::from(r.controle)),
    ]);
    if !r.reputation.is_empty() {
        melee.insert("reputation".into(), en_json(&r.reputation));
    }
    Ok(proprietes(vec![("melee", Value::Object(melee))]))
}

// --- reputation --------------------------------------------------------------------------------------------

pub(super) const REPUTATION: Outil = Outil {
    nom: "reputation",
    description: "Signaler un acte du joueur, hors mission, qui change ce qu'une faction pense de lui. Les missions \
                  et les mêlées changent déjà la réputation toutes seules : ne les signale pas ici.",
    parametres: |s| {
        let mut factions: Vec<String> = s
            .monde
            .as_ref()
            .map(|m| m.factions.keys().cloned().collect())
            .unwrap_or_default();
        factions.sort();
        objet(
            proprietes(vec![
                ("faction", enum_(factions, "")),
                ("acte", enum_(ACTES.map(|(a, _)| a), "")),
            ]),
            &["faction", "acte"],
        )
    },
    fonction: reputation,
    disponible: avec_monde,
};

fn reputation(session: &mut Session, a: &Arguments) -> Resultat_ {
    let faction = a.texte("faction")?;
    let acte = a.texte("acte")?;
    let sens = ACTES
        .iter()
        .find(|(x, _)| *x == acte)
        .map(|(_, s)| *s)
        .ok_or_else(|| ErreurOutil(format!("'{acte}'")))?;
    let jour = session.moment.jour;
    let etat = session.monde.as_mut().ok_or_else(sans_monde)?;
    if sens > 0 {
        let services = etat.autres.entry("services").or_insert_with(|| json!({}));
        let dernier = services
            .get(faction)
            .and_then(Value::as_i64)
            .unwrap_or(-DELAI_ENTRE_SERVICES);
        if jour - dernier < DELAI_ENTRE_SERVICES {
            return Err(ErreurOutil(format!(
                "Un service rendu {} a déjà compté cette semaine.",
                monde_::a(faction)
            )));
        }
        if let Value::Object(d) = services {
            d.insert(faction.to_string(), Value::from(jour));
        }
    }
    let changements = monde_::bouger_reputation(etat, faction, sens, true);
    let changements = if changements.is_empty() {
        vec!["rien ne change".to_string()]
    } else {
        changements
    };
    Ok(proprietes(vec![
        ("faction", Value::from(faction)),
        ("acte", Value::from(acte)),
        (
            "reputation",
            Value::from(monde_::reputation(etat, faction).valeur()),
        ),
        ("changements", en_json(&changements)),
    ]))
}

// --- indice ------------------------------------------------------------------------------------------------

pub(super) const INDICE: Outil = Outil {
    nom: "indice",
    description: "Donner au joueur un indice sur le secret de la campagne. Deux cas. Le moteur vient d'en accorder \
                  un (une mission réussie) : décris-le. Ou le joueur fouille, interroge ou pirate dans une scène liée \
                  à l'antagoniste : donne la compétence, le moteur teste, une seule fois par scène. L'indice est un \
                  fait précis (un nom sur un reçu, un visage sur une vidéo) tiré de ce qu'il doit encore découvrir, \
                  sans le dire en entier. Quand le moteur renvoie une révélation, joue la scène où le personnage \
                  comprend.",
    parametres: |s| {
        objet(
            proprietes(vec![
                (
                    "description",
                    json!({"type": "string",
                           "description": format!("L'indice, en une phrase. {} caractères au plus.", trame::INDICE_MAX)}),
                ),
                (
                    "competence",
                    enum_(
                        competences_triees(s),
                        "Pour une enquête seulement : la compétence testée.",
                    ),
                ),
            ]),
            &["description"],
        )
    },
    fonction: indice,
    disponible: avec_trame,
};

fn indice(session: &mut Session, a: &Arguments) -> Resultat_ {
    let description = a.texte("description")?;
    let competence = a.texte_opt("competence");
    let etat = session.monde.as_ref().ok_or_else(sans_monde)?;
    let mut t = trame::trame_de(etat).ok_or_else(|| ErreurOutil::new("'trame'"))?;
    // refusé avant tout test : une enquête ne se perd pas sur une faute de forme
    trame::texte_d_indice(description)?;
    let mut resultat = Dict::new();
    if t.dus > 0 {
        t.dus -= 1;
    } else if let Some(competence) = competence {
        if t.enquete {
            return Err(ErreurOutil::new(
                "Une seule enquête par scène : celle de cette scène a déjà été jouée.",
            ));
        }
        t.enquete = true;
        trame::ranger(session.monde.as_mut().ok_or_else(sans_monde)?, &t);
        let socle = socle_de(session, competence)?;
        let valeur = session.joueur()?.valeur(&socle)?;
        let jet = tester(session.des(), valeur, Difficulte::Normale, false, 0);
        progression::cocher(&mut session.personnage.borrow_mut(), &socle, &jet);
        resultat = test(&jet);
        if !jet.reussi() {
            let mut r = proprietes(vec![("indice", Value::Null)]);
            r = fusion(r, resultat);
            r.insert(
                "consigne".into(),
                Value::from("L'enquête ne donne rien : aucun indice."),
            );
            return Ok(r);
        }
    } else {
        return Err(ErreurOutil::new(
            "Aucun indice n'est dû au joueur. S'il enquête dans une scène liée à l'antagoniste, donne la \
             compétence : le moteur teste.",
        ));
    }
    let revelations = trame::noter_un_indice(&mut t, session.moment.jour, description)?;
    let etat = session.monde.as_mut().ok_or_else(sans_monde)?;
    trame::ranger(etat, &t);
    resultat.insert(
        "indice".into(),
        Value::from(t.indices.last().map(|i| i.texte.clone()).unwrap_or_default()),
    );
    resultat.insert("indices_trouves".into(), Value::from(t.indices.len()));
    if !revelations.is_empty() {
        resultat.insert("revelation".into(), en_json(&revelations));
    }
    Ok(resultat)
}
