//! Les outils des PNJ et du combat : créer un PNJ, l'embuscade, ouvrir un combat, y faire entrer, agir, gérer
//! l'inventaire, attaquer (une cible ou une zone), stabiliser, le tour de parole et la fin du combat
//! (`outils.py`, de `creer_pnj` à `attaquer_zone`, `stabiliser`, `fin_de_tour` et `fin_combat`).

use serde_json::{Value, json};

use super::{
    Arguments, BONUS_MAJEURE, COUVERTS, DEFENSES, DIFFICULTES, ErreurOutil, JOUEUR, MOMENTS_FORTS_MAX, Outil,
    PNJ_COMBAT, PNJ_COMPETENCE, PNJ_PM, PNJ_PV, Resultat_, Session, dehors, difficulte_schema, effets,
    en_json, enum_, etat_combattant, fusion, ids_schema, liste_ids, objet, proprietes, resume, texte_libre,
    texte_ou_null, toujours, valeur_de,
};
use crate::campagne::strip_python;
use crate::carte_combat::{self, LIEU_PAR_DEFAUT, LIEUX};
use crate::combat::{
    BudgetRound, Combattant, Decor, FichePnj, OptionsAttaque, OptionsCombat, OptionsZone, Pion,
    RapportAttaque, RapportZone, ReserveCombattant, TIREURS, TypeAction, tester_embuscade,
};
use crate::combat_auto::choisir_mode;
use crate::compte_rendu::{Contexte, decrire};
use crate::inventaire::{CHARGEURS_DU_PNJ, Famille, ReservePnj};
use crate::lieux;
use crate::memoire::{MORT, VIVANT, verifier_identifiant};
use crate::meteo;
use crate::monde::HORS_LA_LOI;
use crate::noms;
use crate::personnage::{Dict, Etat};
use crate::pnj;
use crate::rencontres;
use crate::vehicules::Engin;

pub const CONSIGNE_A_PIED: &str = "Le code mène ce combat : il joue les ennemis, lance tous les dés et donne son menu \
                                   au joueur. Raconte l'ouverture en deux ou trois phrases, sans rien jouer ni faire \
                                   attaquer personne, puis arrête-toi : tu reparleras à chaque round, d'après les faits \
                                   qu'on te donnera.";

const CAMPS: [&str; 3] = ["ennemis", "allies", "neutres"];

// --- Le nom d'un PNJ -----------------------------------------------------------------------------------------

/// Le nom d'un PNJ dans le schéma d'un outil : libre dans une campagne d'avant, tiré par le moteur sinon
/// (REGLES.md 15.1).
pub(super) fn champs_du_nom(s: &Session) -> Dict {
    let Some(monde) = s.monde.as_ref().filter(|m| noms::actifs(Some(m))) else {
        return proprietes(vec![("nom", json!({"type": "string"}))]);
    };
    let origines = noms::lire(monde).map(|n| n.origines).unwrap_or_default();
    let mut factions: Vec<&String> = monde.factions.keys().collect();
    factions.sort();
    proprietes(vec![
        (
            "sexe",
            enum_(
                noms::SEXES,
                "Pour un nouveau PNJ : le moteur tire son nom, ne l'invente pas.",
            ),
        ),
        (
            "origine",
            enum_(
                origines,
                "L'origine de son nom, seulement si l'histoire l'impose.",
            ),
        ),
        (
            "faction",
            enum_(factions, "La faction dont il est membre, s'il en a une."),
        ),
    ])
}

/// Le nom est-il obligatoire dans le schéma ?
pub(super) fn nom_requis(s: &Session) -> Vec<&'static str> {
    if noms::actifs(s.monde.as_ref()) {
        Vec::new()
    } else {
        vec!["nom"]
    }
}

/// La même règle que la mémoire : un identifiant mal formé (espaces, retours à la ligne, balisage) ne pourrait ni
/// être noté ni être rappelé ensuite.
pub(super) fn identifiant_valide(identifiant: &str) -> Result<(), ErreurOutil> {
    verifier_identifiant(identifiant)?;
    Ok(())
}

/// Le nom d'un PNJ : celui qu'il porte déjà, sinon celui que le moteur tire.
pub(super) fn nom_du_pnj(
    session: &mut Session,
    identifiant: &str,
    nom: Option<&str>,
    sexe: Option<&str>,
    origine: Option<&str>,
    faction: Option<&str>,
) -> Result<String, ErreurOutil> {
    if let Some(nom) = nom.filter(|n| !n.is_empty()) {
        return Ok(nom.to_string());
    }
    if !noms::actifs(session.monde.as_ref()) {
        return Err(ErreurOutil::new("Paramètre obligatoire manquant : « nom »."));
    }
    if let Some(connu) = session.memoire.pnj.get(identifiant) {
        return Ok(connu.nom.clone());
    }
    if session.a_le_pnj(identifiant) {
        return Ok(session.combattant(identifiant)?.nom().to_string());
    }
    let Some(sexe) = sexe else {
        return Err(ErreurOutil::new(
            "Précise « sexe » : le moteur tire le nom d'un nouveau PNJ.",
        ));
    };
    let gang = match faction {
        None => false,
        Some(f) => {
            let monde = session
                .monde
                .as_ref()
                .ok_or_else(|| ErreurOutil(format!("'{f}'")))?;
            let type_ = &monde
                .factions
                .get(f)
                .ok_or_else(|| ErreurOutil(format!("'{f}'")))?
                .type_;
            HORS_LA_LOI.contains(&type_.as_str())
        }
    };
    let Session {
        monde, combat, des, ..
    } = session;
    let monde = monde
        .as_mut()
        .ok_or_else(|| ErreurOutil::new("Cette campagne n'a pas de monde."))?;
    Ok(noms::tirer(
        monde,
        super::des_de(combat, des),
        sexe,
        origine,
        gang,
    )?)
}

/// Le danger de chaque mission ouverte : il plafonne la menace des PNJ (REGLES.md 15.2).
fn dangers_en_cours(session: &Session) -> Vec<String> {
    session
        .personnage
        .borrow()
        .missions
        .values()
        .filter_map(|m| {
            let danger = m.get("danger").filter(|d| super::commerce_vrai(d)).or_else(|| {
                m.get("offre")
                    .and_then(|o| o.get("danger"))
                    .filter(|d| super::commerce_vrai(d))
            });
            danger.and_then(Value::as_str).map(str::to_string)
        })
        .collect()
}

fn vehicules_schema(s: &Session) -> Dict {
    if s.univers.vehicules.is_empty() {
        return Dict::new();
    }
    proprietes(vec![(
        "vehicule",
        enum_(
            s.univers.vehicules.iter().map(|v| v.nom.as_str()),
            "Ce qu'il conduit ou monte, pour une poursuite.",
        ),
    )])
}

fn tous_les_sorts(s: &Session) -> Vec<String> {
    let mut noms: Vec<String> = s
        .univers
        .domaines
        .iter()
        .flat_map(|d| d.tous())
        .map(|x| x.nom.clone())
        .collect();
    noms.sort();
    noms
}

fn schema_pnj_par_role(s: &Session) -> Value {
    let monde = s.monde.as_ref();
    let roles = monde
        .and_then(|m| pnj::noms_des_roles(m).ok())
        .unwrap_or_default();
    let mut props = proprietes(vec![(
        "identifiant",
        texte_libre("Court et unique, par exemple ganger_couteau."),
    )]);
    props = fusion(props, champs_du_nom(s));
    props.insert("camp".into(), enum_(CAMPS, ""));
    props.insert(
        "role".into(),
        enum_(
            roles,
            "Ce qu'il est. Le moteur tire ses chiffres, son équipement et ses deux traits : ne les invente pas.",
        ),
    );
    props.insert(
        "menace".into(),
        enum_(
            pnj::ORDRE,
            "faible : sans danger ; moyenne : voyou ordinaire ; forte : professionnel ; élite : un seul par scène. \
             Le danger de la mission la plafonne.",
        ),
    );
    if let Some(m) = monde.filter(|m| lieux::actifs(Some(m))) {
        let du_quartier = lieux::du_quartier(m, None, false);
        if !du_quartier.is_empty() {
            props.insert(
                "tenancier".into(),
                enum_(
                    du_quartier.iter().map(|l| l.nom.as_str()),
                    "Pour le tenancier d'un lieu du quartier : son lieu. Son nom, son rôle et sa menace sont déjà \
                     fixés : ne donne alors ni sexe, ni role, ni menace.",
                ),
            );
        }
    }
    if rencontres::en_cours(monde).is_some() {
        props.insert(
            "rencontre".into(),
            super::booleen(
                "Vrai pour le PNJ de la rencontre de rue en cours : son nom, son rôle et sa menace sont déjà fixés.",
            ),
        );
    }
    props = fusion(props, vehicules_schema(s));
    if s.a_la_magie() {
        props.insert(
            "sorts".into(),
            json!({"type": "array", "items": enum_(tous_les_sorts(s), ""),
                   "description": "Pour un lanceur de sorts : les sorts qu'il connaît. Sa Magie suit sa menace."}),
        );
    }
    let mut requis = vec!["identifiant"];
    requis.extend(nom_requis(s));
    requis.push("camp");
    if !(lieux::actifs(monde) || rencontres::actives(monde)) {
        requis.extend(["role", "menace"]);
    }
    objet(props, &requis)
}

fn schema_pnj_classique(s: &Session) -> Value {
    let mut props = proprietes(vec![(
        "identifiant",
        texte_libre("Court et unique, par exemple ganger_couteau."),
    )]);
    props = fusion(props, champs_du_nom(s));
    props = fusion(
        props,
        proprietes(vec![
            ("camp", enum_(CAMPS, "")),
            (
                "combat",
                json!({"type": "integer", "minimum": PNJ_COMBAT.0, "maximum": PNJ_COMBAT.1,
                       "description": "Pourcentage pour attaquer, esquiver et riposter (45 = voyou ordinaire)."}),
            ),
            (
                "pv",
                json!({"type": "integer", "minimum": PNJ_PV.0, "maximum": PNJ_PV.1}),
            ),
            ("arme", enum_(s.univers.armes.iter().map(|a| a.nom.as_str()), "")),
            (
                "armure",
                enum_(s.univers.armures.iter().map(|a| a.nom.as_str()), ""),
            ),
            (
                "dexterite",
                json!({"type": "integer", "minimum": 15, "maximum": 90}),
            ),
            (
                "competences",
                json!({"type": "object", "additionalProperties": true,
                       "description": "Autres talents, par exemple {\"Médecine\": 70}."}),
            ),
        ]),
    );
    props = fusion(props, vehicules_schema(s));
    if s.a_la_magie() {
        props = fusion(
            props,
            proprietes(vec![
                (
                    "magie",
                    json!({"type": "integer", "minimum": PNJ_COMPETENCE.0, "maximum": PNJ_COMPETENCE.1,
                           "description": "Pour un lanceur de sorts : son pourcentage de Magie."}),
                ),
                (
                    "pm",
                    json!({"type": "integer", "minimum": PNJ_PM.0, "maximum": PNJ_PM.1,
                           "description": "Ses points de magie."}),
                ),
                (
                    "sorts",
                    json!({"type": "array", "items": enum_(tous_les_sorts(s), ""),
                           "description": "Les sorts qu'il connaît, pris dans les domaines de l'univers."}),
                ),
            ]),
        );
    }
    let mut requis = vec!["identifiant"];
    requis.extend(nom_requis(s));
    requis.extend(["camp", "combat", "pv"]);
    objet(props, &requis)
}

pub(super) const CREER_PNJ: Outil = Outil {
    nom: "creer_pnj",
    description: "Créer un PNJ (ennemi, allié ou passant) avec un profil simplifié. Son identifiant sert ensuite \
                  dans les autres outils. L'arme et l'armure viennent de l'armurerie de l'univers.",
    parametres: |s| {
        if pnj::actifs(s.monde.as_ref()) {
            schema_pnj_par_role(s)
        } else {
            schema_pnj_classique(s)
        }
    },
    fonction: creer_pnj,
    disponible: toujours,
};

fn creer_pnj(session: &mut Session, a: &Arguments) -> Resultat_ {
    let identifiant = a.texte("identifiant")?;
    let camp = a.texte("camp")?;
    let mut combat = a.entier_opt("combat");
    let mut pv = a.entier_opt("pv");
    let mut nom = a.texte_opt("nom").map(str::to_string);
    let mut arme = a.texte_opt("arme").map(str::to_string);
    let mut armure = a.texte_opt("armure").map(str::to_string);
    let mut dexterite = a.entier_opt("dexterite").unwrap_or(50);
    let mut competences = a.objet("competences").cloned();
    let mut magie = a.entier_opt("magie");
    let mut pm = a.entier_opt("pm").unwrap_or(0);
    let sorts = a.textes("sorts");
    let vehicule = a.texte_opt("vehicule").filter(|v| !v.is_empty());
    let (sexe, origine, faction) = (
        a.texte_opt("sexe"),
        a.texte_opt("origine"),
        a.texte_opt("faction"),
    );
    let mut role = a.texte_opt("role").map(str::to_string);
    let mut menace = a.texte_opt("menace").map(str::to_string);
    let tenancier = a.texte_opt("tenancier").filter(|t| !t.is_empty());
    let rencontre = a.oui("rencontre");

    identifiant_valide(identifiant)?;
    if session.memoire.est_mort(identifiant) {
        let nom = session
            .memoire
            .pnj
            .get(identifiant)
            .map(|p| p.nom.clone())
            .unwrap_or_default();
        return Err(ErreurOutil(format!(
            "{nom} ({identifiant}) est mort : la mémoire de la campagne s'en souvient."
        )));
    }
    if identifiant == JOUEUR || session.a_le_pnj(identifiant) {
        // Le MJ voulait sans doute un nouveau PNJ : on lui dit qui existe déjà et quel identifiant est libre
        let libre = (2..100)
            .map(|n| format!("{identifiant}_{n}"))
            .find(|i| !session.a_le_pnj(i))
            .unwrap_or_default();
        let connus: Vec<String> = session
            .pnj()
            .iter()
            .map(|i| format!("{i} ({})", session.nom_du_combattant(i)))
            .collect();
        return Err(ErreurOutil(format!(
            "L'identifiant « {identifiant} » est déjà pris. PNJ existants : {}. Pour un nouveau PNJ, prends un \
             autre identifiant, par exemple « {libre} ».",
            connus.join(", ")
        )));
    }
    let mut profil = None;
    if pnj::actifs(session.monde.as_ref()) {
        let monde = session
            .monde
            .as_ref()
            .ok_or_else(|| ErreurOutil::new("Cette campagne n'a pas de monde."))?;
        let mut patron: Option<(String, String, String, String, String)> = None;
        if let Some(t) = tenancier {
            let lieu = lieux::lieu(monde, t)?;
            let x = lieu.tenancier;
            patron = Some((x.role, x.menace, x.nom, x.caractere, x.signe));
        } else if rencontre {
            let Some(croise) = rencontres::en_cours(Some(monde)) else {
                return Err(ErreurOutil::new("Aucune rencontre de rue n'est en cours ici."));
            };
            let x = croise.pnj;
            patron = Some((x.role, x.menace, x.nom, x.caractere, x.signe));
        }
        if let Some((r, m, n, _, _)) = &patron {
            role = Some(r.clone());
            menace = Some(m.clone());
            nom = Some(n.clone());
        }
        let (Some(role_), Some(menace_)) = (role.clone(), menace.clone()) else {
            return Err(ErreurOutil::new(
                "Précise « role » et « menace » : le moteur tire le reste.",
            ));
        };
        let elite = monde
            .autres
            .get("pnj")
            .and_then(|p| p.get("elite"))
            .and_then(Value::as_str);
        if menace_ == pnj::ELITE
            && let Some(elite) = elite
            && session.a_le_pnj(elite)
            && session.combattant(elite)?.fiche.etat() == Etat::Actif
        {
            return Err(ErreurOutil(format!(
                "Un seul PNJ d'élite par scène : {} est déjà là.",
                session.nom_du_combattant(elite)
            )));
        }
        // Le tenancier d'un lieu garde la menace tirée avec la carte, quelle que soit la mission en cours
        let dangers = if patron.is_some() {
            vec!["exceptionnelle".to_string()]
        } else {
            dangers_en_cours(session)
        };
        let dangers: Vec<&str> = dangers.iter().map(String::as_str).collect();
        let Session {
            monde,
            combat: c,
            des,
            univers,
            ..
        } = session;
        let monde = monde
            .as_ref()
            .ok_or_else(|| ErreurOutil::new("Cette campagne n'a pas de monde."))?;
        let armurerie = pnj::Armurerie {
            armes: &univers.armes,
            armures: &univers.armures,
        };
        let mut p = pnj::tirer(
            monde,
            super::des_de(c, des),
            armurerie,
            &role_,
            &menace_,
            &dangers,
        )?;
        if let Some((_, _, _, caractere, signe)) = &patron
            && !caractere.is_empty()
        {
            p.caractere = caractere.clone();
            p.signe = signe.clone();
        }
        combat = Some(i64::from(p.combat));
        pv = Some(i64::from(p.pv));
        dexterite = i64::from(p.dexterite);
        arme = p.arme.clone();
        armure = p.armure.clone();
        competences = None;
        if !sorts.is_empty() {
            magie = Some(i64::from(p.niveau));
            pm = i64::from(p.niveau.div_euclid(2));
        }
        profil = Some(p);
    } else if combat.is_none() || pv.is_none() {
        return Err(ErreurOutil::new(
            "Paramètres obligatoires manquants : « combat » et « pv ».",
        ));
    }
    let mut talents: indexmap::IndexMap<String, i32> =
        profil.as_ref().map(|p| p.competences.clone()).unwrap_or_default();
    for (nom_competence, valeur) in competences.iter().flatten() {
        let socle = session
            .noms_competences
            .get(nom_competence)
            .cloned()
            .unwrap_or_else(|| nom_competence.clone());
        let entier = match valeur {
            Value::Bool(b) => Some(i64::from(*b)),
            v => v.as_i64(),
        };
        let Some(entier) = entier.filter(|v| (PNJ_COMPETENCE.0..=PNJ_COMPETENCE.1).contains(v)) else {
            return Err(ErreurOutil(format!(
                "La compétence « {nom_competence} » d'un PNJ va de 0 à {}.",
                PNJ_COMPETENCE.1
            )));
        };
        talents.insert(socle, entier as i32);
    }
    if !sorts.is_empty() && magie.is_none() {
        return Err(ErreurOutil::new(
            "Un PNJ qui connaît des sorts a un pourcentage de Magie : précise « magie ».",
        ));
    }
    if let Some(magie) = magie {
        talents.insert("Magie".into(), magie as i32);
    }
    let nom = nom_du_pnj(session, identifiant, nom.as_deref(), sexe, origine, faction)?;
    let fiche = FichePnj {
        dexterite: dexterite as i32,
        competences: talents,
        pm: pm as i32,
        sorts: sorts.clone(),
        ..FichePnj::nouvelle(&nom, combat.unwrap_or(0) as i32, pv.unwrap_or(0) as i32)
    };
    let u = &session.univers;
    let arme_fiche = match arme.as_deref().filter(|a| !a.is_empty()) {
        Some(n) => Some(u.arme(n)?.clone()),
        None => None,
    };
    let armure_fiche = match armure.as_deref().filter(|a| !a.is_empty()) {
        Some(n) => Some(u.armure(n)?.clone()),
        None => None,
    };
    let engin = match vehicule {
        Some(v) => Some(Engin::nouveau(u.vehicule(v)?.clone())),
        None => None,
    };
    let mut combattant = Combattant::nouveau(fiche, camp, arme_fiche.clone(), armure_fiche);
    if session.a_un_inventaire() {
        // les munitions sont comptées pour tout le monde (REGLES.md 13.5)
        combattant.reserve = Some(ReserveCombattant::Pnj(ReservePnj::nouvelle(
            arme_fiche.as_ref(),
            CHARGEURS_DU_PNJ,
        )));
    }
    if let Some(p) = &profil {
        combattant.caractere = p.caractere.clone();
    }
    session.ranger_pnj(identifiant, combattant);
    if let Some(engin) = engin {
        session.engins.insert(identifiant.to_string(), engin);
    }
    if profil.is_some()
        && menace.as_deref() == Some(pnj::ELITE)
        && let Some(monde) = session.monde.as_mut()
        && let Some(Value::Object(p)) = monde.autres.get_mut("pnj")
    {
        p.insert("elite".into(), Value::from(identifiant));
    }
    if profil.is_some()
        && rencontre
        && let Some(monde) = session.monde.as_mut()
    {
        rencontres::clore(monde); // le PNJ de la rencontre ne se crée qu'une fois
    }
    let c = session.combattant(identifiant)?;
    let mut resultat = proprietes(vec![("pnj", Value::from(identifiant))]);
    resultat = fusion(resultat, etat_combattant(session, identifiant, c));
    if let Some(v) = vehicule {
        resultat.insert("vehicule".into(), Value::from(v));
    }
    if let Some(p) = profil {
        let competences: Dict = p
            .competences
            .iter()
            .map(|(c, v)| (session.univers.nom_affiche(c).to_string(), Value::from(*v)))
            .collect();
        resultat = fusion(
            resultat,
            proprietes(vec![
                ("role", texte_ou_null(role.as_deref())),
                ("menace", texte_ou_null(menace.as_deref())),
                ("combat", Value::from(p.combat)),
                ("competences", Value::Object(competences)),
                ("caractere", Value::from(p.caractere)),
                ("signe", Value::from(p.signe)),
                (
                    "consigne",
                    Value::from(
                        "Joue-le avec ce caractère et ce signe. S'il compte, garde-les dans son rôle (noter_pnj).",
                    ),
                ),
            ]),
        );
    }
    Ok(resultat)
}

// --- L'embuscade et l'ouverture du combat --------------------------------------------------------------------

pub(super) const EMBUSCADE: Outil = Outil {
    nom: "embuscade",
    description: "Tester une embuscade : la Perception du joueur contre la Discrétion des agresseurs.",
    parametres: |_| {
        objet(
            proprietes(vec![(
                "discretion_agresseurs",
                json!({"type": "integer", "minimum": 0, "maximum": 100}),
            )]),
            &["discretion_agresseurs"],
        )
    },
    fonction: embuscade,
    disponible: toujours,
};

fn embuscade(session: &mut Session, a: &Arguments) -> Resultat_ {
    let discretion = a.entier_opt("discretion_agresseurs").unwrap_or(0) as i32;
    let perception = session.joueur()?.valeur("Perception")?;
    let r = tester_embuscade(session.des(), perception, discretion);
    Ok(proprietes(vec![
        ("discretion", Value::Object(resume(&r.discretion))),
        ("perception", Value::Object(resume(&r.perception))),
        ("joueur_surpris", Value::from(r.surpris)),
    ]))
}

pub(super) const DEBUT_COMBAT: Outil = Outil {
    nom: "debut_combat",
    description: "Commencer un combat entre le joueur et des PNJ. Le moteur fixe l'ordre d'initiative et tient le \
                  tour de parole : chacun agit à son tour, puis fin_de_tour passe au suivant.",
    parametres: |s| {
        let decors = [Decor::Degage, Decor::Encombre, Decor::Fortifie].map(Decor::valeur);
        let base = proprietes(vec![
            (
                "pnj",
                json!({"type": "array", "items": enum_(s.pnj_tries(), ""), "description": "Les PNJ qui combattent."}),
            ),
            (
                "surpris",
                enum_(
                    ["personne", "joueur", "ennemis"],
                    "Le camp surpris perd son premier round.",
                ),
            ),
            (
                "lieu",
                enum_(
                    LIEUX,
                    "Le lieu du combat, le plus proche de la scène : le code en dessine la carte (ruelle par défaut).",
                ),
            ),
            (
                "decor",
                enum_(
                    decors,
                    "Ce qui encombre le lieu : dégagé, encombré (par défaut) ou fortifié.",
                ),
            ),
        ]);
        objet(fusion(base, dehors(s, "le combat a lieu")), &["pnj"])
    },
    fonction: debut_combat,
    disponible: toujours,
};

fn debut_combat(session: &mut Session, a: &Arguments) -> Resultat_ {
    let pnj = a.textes("pnj");
    let surpris = a.texte_ou("surpris", "personne");
    let lieu = a.texte_ou("lieu", LIEU_PAR_DEFAUT);
    let decor = a.texte_ou("decor", Decor::Encombre.valeur());
    if session.combat.is_some() {
        return Err(ErreurOutil::new("Un combat est déjà en cours."));
    }
    if pnj.is_empty() {
        return Err(ErreurOutil::new("Il faut au moins un PNJ pour un combat."));
    }
    if !LIEUX.contains(&lieu) {
        return Err(ErreurOutil(format!(
            "Lieu inconnu : {lieu}. Lieux possibles : {}.",
            LIEUX.join(", ")
        )));
    }
    let Some(decor_) = Decor::depuis_valeur(decor) else {
        let decors = [Decor::Degage, Decor::Encombre, Decor::Fortifie].map(Decor::valeur);
        return Err(ErreurOutil(format!(
            "Décor inconnu : {decor}. Décors possibles : {}.",
            decors.join(", ")
        )));
    };
    let options = OptionsCombat {
        curseur: session.univers.curseur,
        tour_par_tour: true,
        decor: decor_,
        ..OptionsCombat::default()
    };
    session.ouvrir_combat(&pnj, options, surpris)?;
    let avec_vehicule = pnj.iter().any(|i| session.engins.contains_key(i));
    let combat = session.combat_en_cours()?;
    session.mode_combat = Some(choisir_mode(combat.combattants.iter(), avec_vehicule));
    if session.a_pied() {
        // le code mène ce combat : il se joue sur une carte (REGLES.md 7.11)
        let Session {
            combat,
            des_des_cartes,
            ..
        } = session;
        let combat = combat
            .as_mut()
            .ok_or_else(|| ErreurOutil::new("Aucun combat en cours."))?;
        let pions = |ennemis: bool| -> Vec<Pion> {
            combat
                .combattants
                .iter()
                .enumerate()
                .filter(|(_, c)| (c.camp == "ennemis") == ennemis)
                .map(|(i, c)| Pion::nouveau(i, c.nom()))
                .collect()
        };
        let (joueurs, ennemis) = (pions(false), pions(true));
        let carte = carte_combat::ouvrir(
            lieu,
            decor_,
            des_des_cartes,
            &joueurs,
            &ennemis,
            surpris != "personne",
        )?;
        combat.carte = Some(carte);
    }
    session.rounds.clear();
    session.debut_round = session.journal.len() + 1; // + 1 : cet appel-ci
    let mut meteo_ = Dict::new();
    if a.oui("dehors") {
        let (tir, tir_long) = meteo::malus_de_tir(session.monde.as_ref());
        let combat = session.combat_en_cours_mut()?;
        combat.malus_tir = tir;
        combat.malus_tir_long = tir_long;
        if tir != 0 || tir_long != 0 {
            let temps = session
                .monde
                .as_ref()
                .and_then(meteo::temps)
                .unwrap_or_else(|| "None".into());
            meteo_.insert(
                "meteo".into(),
                Value::from(format!("{temps} : le moteur l'applique aux tirs")),
            );
        }
    }
    let ordre = ordre_initiative(session)?;
    let resultat = if session.a_pied() {
        proprietes(vec![
            ("round", Value::from(1)),
            ("ordre_initiative", ordre),
            ("lieu", Value::from(format!("{lieu} ({decor})"))),
            ("consigne", Value::from(CONSIGNE_A_PIED)),
        ])
    } else {
        proprietes(vec![
            ("round", Value::from(1)),
            ("ordre_initiative", ordre),
            ("au_tour_de", texte_ou_null(qui_joue(session).as_deref())),
            ("consigne", Value::from(consigne(session))),
            ("fiche", Value::from(fiche(session, false))),
        ])
    };
    Ok(fusion(resultat, meteo_))
}

fn ordre_initiative(session: &Session) -> Result<Value, ErreurOutil> {
    let c = session.combat_en_cours()?;
    let noms: Vec<&str> = c
        .ordre
        .iter()
        .filter_map(|&i| c.combattant(i))
        .map(Combattant::nom)
        .collect();
    Ok(en_json(&noms))
}

pub(super) const REJOINDRE_COMBAT: Outil = Outil {
    nom: "rejoindre_combat",
    description: "Faire entrer des PNJ dans le combat en cours (renforts, passant qui s'en mêle). Le moteur les \
                  place dans l'ordre d'initiative.",
    parametres: |s| {
        objet(
            proprietes(vec![(
                "pnj",
                json!({"type": "array", "items": enum_(s.pnj_tries(), ""), "description": "Les PNJ qui entrent."}),
            )]),
            &["pnj"],
        )
    },
    fonction: rejoindre_combat,
    disponible: toujours,
};

fn rejoindre_combat(session: &mut Session, a: &Arguments) -> Resultat_ {
    session.combat_en_cours()?;
    let pnj = a.textes("pnj");
    if pnj.is_empty() {
        return Err(ErreurOutil::new("Indique au moins un PNJ."));
    }
    for identifiant in &pnj {
        let indice = session.faire_entrer(identifiant)?;
        let combat = session
            .combat
            .as_mut()
            .ok_or_else(|| ErreurOutil::new("Aucun combat en cours."))?;
        if let Some(carte) = &mut combat.carte {
            // il entre par le bord de son côté (REGLES.md 7.11)
            let renfort = combat
                .combattants
                .get(indice)
                .ok_or_else(|| ErreurOutil::new("Renfort introuvable."))?;
            let cote = if renfort.camp == "ennemis" {
                "ennemis"
            } else {
                "joueurs"
            };
            carte_combat::entrer(carte, &Pion::nouveau(indice, renfort.nom()), cote)?;
        }
    }
    Ok(proprietes(vec![
        ("ordre_initiative", ordre_initiative(session)?),
        ("au_tour_de", texte_ou_null(qui_joue(session).as_deref())),
        ("consigne", Value::from(consigne(session))),
    ]))
}

// --- Agir, l'inventaire ------------------------------------------------------------------------------------------

pub(super) const ACTION_COMBAT: Outil = Outil {
    nom: "action_combat",
    description: "Une action de combat sans attaque : se déplacer, viser (+20 au tir de ce round, interdit après un \
                  déplacement), recharger (changer de chargeur), garnir à la main (une action simple pour quelques \
                  cartouches, quand il n'y a plus de chargeur garni), ou dégainer une de ses armes (« aucune » pour \
                  ranger).",
    parametres: |s| {
        let mut armes: Vec<String> = s
            .armes_du_joueur()
            .unwrap_or_default()
            .into_iter()
            .map(|a| a.nom)
            .collect();
        armes.push("aucune".into());
        objet(
            proprietes(vec![
                ("qui", ids_schema(s, "Qui agit.")),
                (
                    "action",
                    enum_(["deplacer", "viser", "recharger", "garnir", "degainer"], ""),
                ),
                ("arme", enum_(armes, "Pour degainer.")),
                (
                    "avec_la_mineure",
                    super::booleen(
                        "Pour garnir : y consacrer aussi son action mineure, pour 2 cartouches de plus.",
                    ),
                ),
            ]),
            &["qui", "action"],
        )
    },
    fonction: action_combat,
    disponible: toujours,
};

fn budget_restant(c: &Combattant) -> Value {
    let budget: Dict = TypeAction::TOUS
        .iter()
        .map(|t| (t.valeur().to_string(), Value::from(c.budget.restants(*t))))
        .collect();
    Value::Object(budget)
}

fn action_combat(session: &mut Session, a: &Arguments) -> Resultat_ {
    let qui = a.texte("qui")?;
    let action = a.texte("action")?;
    session.combat_en_cours()?;
    let i = session.participant(qui)?;
    let mut garnies = None;
    match action {
        "deplacer" => {
            session.combat_en_cours_mut()?.deplacer(i, None)?;
        }
        "viser" => session.combat_en_cours_mut()?.viser(i)?,
        "recharger" => session.combat_en_cours_mut()?.recharger(i)?,
        "garnir" => {
            garnies = Some(
                session
                    .combat_en_cours_mut()?
                    .garnir(i, a.oui("avec_la_mineure"))?,
            )
        }
        _ => {
            let Some(arme) = a.texte_opt("arme") else {
                return Err(ErreurOutil::new("Pour degainer, précise l'arme."));
            };
            let fiche = if arme == "aucune" {
                None
            } else {
                Some(session.arme_par_nom(arme)?)
            };
            let rangee = fiche.is_some()
                && qui == JOUEUR
                && session.a_un_inventaire()
                && session
                    .avec_inventaire(|inv| Ok(inv.a(arme, Some(Famille::Arme)) && !inv.est_pret(arme)?))?;
            session.combat_en_cours_mut()?.degainer(i, fiche, rangee)?;
        }
    }
    let c = session.combattant(qui)?;
    let mut resultat = proprietes(vec![
        ("qui", Value::from(qui)),
        ("action", Value::from(action)),
        ("budget_restant", budget_restant(c)),
    ]);
    if let Some(g) = garnies {
        resultat.insert("cartouches_garnies".into(), Value::from(g));
    }
    if c.arme.as_ref().is_some_and(|x| x.munitions.is_some()) {
        resultat.insert("munitions".into(), en_json(&c.munitions_restantes()));
    }
    Ok(fusion(resultat, reserve(session, qui)?))
}

/// Pour le joueur : ses chargeurs et son vrac, que le MJ sache ce qu'il lui reste.
fn reserve(session: &Session, qui: &str) -> Resultat_ {
    if qui != JOUEUR || !session.a_un_inventaire() {
        return Ok(Dict::new());
    }
    let resume = session.avec_inventaire(|inv| Ok(inv.resume()))?;
    Ok(proprietes(vec![
        ("chargeurs", en_json(&resume.chargeurs)),
        ("cartouches_en_vrac", en_json(&resume.vrac)),
    ]))
}

pub(super) const INVENTAIRE: Outil = Outil {
    nom: "inventaire",
    description: "Gérer ce que porte le personnage joueur : mettre un objet sous la main (preparer), le remettre \
                  dans le sac (ranger), l'abandonner (poser), ou regarnir tous ses chargeurs avec ses cartouches en \
                  vrac (regarnir, hors combat seulement). En combat, sortir un objet du sac coûte une action simple, \
                  le ranger une action mineure.",
    parametres: |s| {
        let noms: Vec<String> = s
            .avec_inventaire(|inv| Ok(inv.noms(None).into_iter().map(str::to_string).collect()))
            .unwrap_or_default();
        objet(
            proprietes(vec![
                ("action", enum_(["preparer", "ranger", "poser", "regarnir"], "")),
                ("objet", enum_(noms, "L'objet, sauf pour regarnir.")),
            ]),
            &["action"],
        )
    },
    fonction: inventaire,
    disponible: |s| s.a_un_inventaire(),
};

fn resume_inventaire(session: &Session) -> Resultat_ {
    let resume = session.avec_inventaire(|inv| Ok(inv.resume().vers_json()))?;
    Ok(resume.as_object().cloned().unwrap_or_default())
}

fn inventaire(session: &mut Session, a: &Arguments) -> Resultat_ {
    let action = a.texte("action")?;
    if action == "regarnir" {
        if session.combat.is_some() {
            return Err(ErreurOutil::new(
                "En combat, on garnit à la main : action_combat, action « garnir ».",
            ));
        }
        let garnies = session.avec_inventaire(|inv| Ok(inv.regarnir_tout()?))?;
        let r = proprietes(vec![
            ("action", Value::from(action)),
            ("cartouches_garnies", en_json(&garnies)),
        ]);
        return Ok(fusion(r, resume_inventaire(session)?));
    }
    let Some(objet) = a.texte_opt("objet") else {
        return Err(ErreurOutil::new("Précise l'objet."));
    };
    let joueur = session.joueur()?;
    let en_main = joueur.arme.as_ref().is_some_and(|x| x.nom == objet);
    let armure_portee = joueur.armure.as_ref().map(|x| x.nom.clone());
    match action {
        "preparer" => {
            if session.avec_inventaire(|inv| Ok(inv.est_pret(objet)?))? {
                return Err(ErreurOutil(format!("« {objet} » est déjà sous la main.")));
            }
            session.avec_inventaire(|inv| Ok(inv.preparer(objet)?))?;
            if let Some(i) = session.indice(JOUEUR) {
                session.combat_en_cours_mut()?.agir(i, TypeAction::Simple)?;
            }
        }
        "ranger" => {
            session.avec_inventaire(|inv| Ok(inv.ranger(objet)?))?;
            if let Some(i) = session.indice(JOUEUR) {
                session.combat_en_cours_mut()?.agir(i, TypeAction::Mineure)?;
            }
        }
        _ => {
            if armure_portee.as_deref() == Some(objet) {
                return Err(ErreurOutil::new("L'armure portée ne se pose pas en un geste."));
            }
            session.avec_inventaire(|inv| Ok(inv.retirer(objet, None).map(|_| ())?))?;
        }
    }
    if en_main && action != "preparer" {
        session.joueur_mut()?.arme = None;
    }
    let r = proprietes(vec![
        ("action", Value::from(action)),
        ("objet", Value::from(objet)),
    ]);
    Ok(fusion(r, resume_inventaire(session)?))
}

// --- Attaquer ----------------------------------------------------------------------------------------------------

/// Le rapport d'une attaque, pour le MJ.
pub(super) fn rapport_attaque(rapport: &RapportAttaque) -> Dict {
    let mut resultat = proprietes(vec![
        ("attaquant", Value::from(rapport.attaquant.as_str())),
        ("cible", Value::from(rapport.cible.as_str())),
        ("attaque", Value::Object(resume(&rapport.attaque))),
        ("issue", Value::from(rapport.issue.valeur())),
    ]);
    if let Some(defense) = &rapport.defense {
        resultat.insert("defense".into(), Value::Object(resume(defense)));
    }
    if let (Some(qui), Some(b)) = (&rapport.touche, &rapport.blessure) {
        let mut touche = proprietes(vec![
            ("qui", Value::from(qui.as_str())),
            ("degats_bruts", Value::from(rapport.degats_bruts)),
            ("armure", Value::from(rapport.protection)),
            ("degats", Value::from(b.degats)),
            ("pv", Value::from(b.pv_apres)),
            ("blessure_grave", Value::from(b.blessure_grave)),
            ("etat", Value::from(b.etat.valeur())),
        ]);
        if let Some(t) = &b.test_constitution {
            touche.insert("test_constitution".into(), Value::Object(resume(t)));
        }
        resultat.insert("touche".into(), Value::Object(touche));
    }
    if !rapport.effets.is_empty() {
        resultat.insert("effets".into(), en_json(&rapport.effets));
    }
    resultat
}

/// Le champ « tireur », dans un univers qui a des véhicules.
pub(super) fn tireur(s: &Session) -> Dict {
    if s.univers.vehicules.is_empty() {
        return Dict::new();
    }
    proprietes(vec![(
        "tireur",
        enum_(
            TIREURS.iter().map(|(t, _)| *t).filter(|t| *t != "tourelle"),
            "D'un véhicule en mouvement : conducteur −20 (une main), passager −10.",
        ),
    )])
}

pub(super) const ATTAQUER: Outil = Outil {
    nom: "attaquer",
    description: "Une attaque en combat (action simple). Le moteur gère la défense, les dégâts, l'armure et les \
                  blessures. Au corps à corps, la cible peut esquiver ou riposter ; contre un tir, seul le couvert \
                  compte. Une grenade, une roquette ou une charge passe par attaquer_zone.",
    parametres: |s| {
        let base = proprietes(vec![
            ("attaquant", ids_schema(s, "Qui attaque.")),
            ("cible", ids_schema(s, "Qui est visé.")),
            (
                "defense",
                enum_(
                    DEFENSES.map(|(n, _)| n),
                    "Au corps à corps seulement. Demande au joueur quand c'est lui la cible.",
                ),
            ),
            (
                "couvert",
                enum_(
                    COUVERTS.map(|(n, _)| n),
                    "Pour un tir : le couvert de la cible (partiel −20, lourd −40).",
                ),
            ),
            ("difficulte", difficulte_schema()),
            (
                "bonus_majeure",
                enum_(
                    BONUS_MAJEURE.map(|(n, _)| n),
                    "Le bonus choisi en cas de réussite majeure.",
                ),
            ),
        ]);
        objet(fusion(base, tireur(s)), &["attaquant", "cible"])
    },
    fonction: attaquer,
    disponible: toujours,
};

fn attaquer(session: &mut Session, a: &Arguments) -> Resultat_ {
    let attaquant = a.texte("attaquant")?;
    let cible = a.texte("cible")?;
    if attaquant == cible {
        return Err(ErreurOutil::new("On ne s'attaque pas soi-même."));
    }
    let qui = session.participant(attaquant)?;
    let arme = session.combattant(attaquant)?.arme_en_main().clone();
    session.verifier_portee(attaquant, cible, &arme)?;
    session.combat_en_cours()?;
    let vise = session.participant(cible)?;
    let options = OptionsAttaque {
        defense: valeur_de(&DEFENSES, a.texte_ou("defense", "aucune"))?,
        couvert: valeur_de(&COUVERTS, a.texte_ou("couvert", "aucun"))?,
        bonus_majeure: crate::combat::Majeure::Bonus(valeur_de(
            &BONUS_MAJEURE,
            a.texte_ou("bonus_majeure", "dé de dégâts"),
        )?),
        difficulte: Some(valeur_de(&DIFFICULTES, a.texte_ou("difficulte", "normale"))?),
        tireur: a.texte_ou("tireur", "à pied"),
    };
    let rapport = session.combat_en_cours_mut()?.attaquer(qui, vise, options)?;
    Ok(rapport_attaque(&rapport))
}

/// Les armes de zone qu'on porte à la main (les armes montées passent par tirer_arme_montee).
fn armes_de_zone(s: &Session) -> Vec<String> {
    s.univers
        .armes
        .iter()
        .filter(|a| a.zone.as_deref().is_some_and(|z| !z.is_empty()) && !a.montee)
        .map(|a| a.nom.clone())
        .collect()
}

/// Le rapport d'une attaque de zone, pour le MJ.
pub(super) fn rapport_zone(r: &RapportZone) -> Dict {
    let mut resultat = proprietes(vec![
        ("attaquant", Value::from(r.attaquant.as_str())),
        ("arme", Value::from(r.arme.as_str())),
        ("competence", Value::from(r.competence.as_str())),
        ("attaque", Value::Object(resume(&r.attaque))),
        ("issue", Value::from(r.issue.valeur())),
    ]);
    if r.jet_degats != 0 {
        resultat.insert("jet_degats".into(), Value::from(r.jet_degats));
    }
    let mut cibles = Vec::new();
    for c in &r.cibles {
        let mut cible = proprietes(vec![("qui", Value::from(c.qui.as_str()))]);
        if let Some(e) = &c.esquive {
            cible.insert("esquive".into(), Value::Object(resume(e)));
        }
        if c.couvert_lourd {
            cible.insert("couvert_lourd".into(), Value::Bool(true));
        }
        if let Some(b) = &c.blessure {
            cible = fusion(
                cible,
                proprietes(vec![
                    ("degats_bruts", Value::from(c.degats_bruts)),
                    ("armure", Value::from(c.protection)),
                    ("degats", Value::from(b.degats)),
                    ("pv", Value::from(b.pv_apres)),
                    ("blessure_grave", Value::from(b.blessure_grave)),
                    ("etat", Value::from(b.etat.valeur())),
                ]),
            );
            if let Some(t) = &b.test_constitution {
                cible.insert("test_constitution".into(), Value::Object(resume(t)));
            }
        } else if r.jet_degats != 0 {
            cible.insert("degats".into(), Value::from(0));
        }
        if let Some(t) = &c.test_constitution {
            cible.insert("contre_l_eclat".into(), Value::Object(resume(t)));
        }
        if !c.effets.is_empty() {
            cible.insert("effets".into(), en_json(&c.effets));
        }
        cibles.push(Value::Object(cible));
    }
    resultat.insert("cibles".into(), Value::Array(cibles));
    if !r.vehicules.is_empty() {
        let vehicules: Vec<Value> = r
            .vehicules
            .iter()
            .map(|(nom, perdue, etat, effets)| {
                let mut v = proprietes(vec![
                    ("vehicule", Value::from(nom.as_str())),
                    ("structure_perdue", Value::from(*perdue)),
                    ("etat", Value::from(etat.as_str())),
                ]);
                if !effets.is_empty() {
                    v.insert("effets".into(), en_json(effets));
                }
                Value::Object(v)
            })
            .collect();
        resultat.insert("vehicules".into(), Value::Array(vehicules));
    }
    if !r.effets.is_empty() {
        resultat.insert("effets".into(), en_json(&r.effets));
    }
    resultat
}

pub(super) const ATTAQUER_ZONE: Outil = Outil {
    nom: "attaquer_zone",
    description: "Une arme de zone (action simple) : grenade, lance-grenades, lance-flammes, roquette, charge \
                  posée. Elle touche toute la zone, alliés compris : petite 2 cibles, moyenne 4, grande 8. Le moteur \
                  lance l'attaque (ratée, elle dévie ; maladresse, elle tombe aux pieds du lanceur), l'esquive de \
                  chaque cible, les dégâts et les effets (brûlure, fumée, aveuglant, IEM).",
    parametres: |s| {
        let mut base = proprietes(vec![
            (
                "attaquant",
                ids_schema(s, "Qui lance, tire ou fait sauter la charge."),
            ),
            (
                "arme",
                enum_(
                    armes_de_zone(s),
                    "L'arme de zone, si elle n'est pas déjà en main : la prendre coûte l'action mineure, comme \
                     dégainer.",
                ),
            ),
            (
                "cibles",
                liste_ids(s, "Tous ceux qui sont dans la zone, alliés compris."),
            ),
            (
                "couvert_lourd",
                liste_ids(
                    s,
                    "Ceux qui sont derrière un couvert lourd : les dégâts sont divisés par deux.",
                ),
            ),
            (
                "sans_esquive",
                liste_ids(
                    s,
                    "Ceux qui n'esquivent pas. Demande au joueur quand il est dans la zone.",
                ),
            ),
            (
                "voisins",
                liste_ids(
                    s,
                    "Ceux qui sont tout près du lanceur : touchés à la place des cibles s'il fait une maladresse.",
                ),
            ),
            ("difficulte", difficulte_schema()),
        ]);
        if !s.univers.vehicules.is_empty() {
            base.insert(
                "vehicules".into(),
                liste_ids(
                    s,
                    "Ceux dont le véhicule est dans la zone : sa structure encaisse aussi.",
                ),
            );
        }
        objet(fusion(base, tireur(s)), &["attaquant", "cibles"])
    },
    fonction: attaquer_zone,
    disponible: |s| s.combat.is_some() && !armes_de_zone(s).is_empty(),
};

fn attaquer_zone(session: &mut Session, a: &Arguments) -> Resultat_ {
    let attaquant = a.texte("attaquant")?;
    let qui = session.participant(attaquant)?;
    session.combat_en_cours()?;
    if let Some(arme) = a.texte_opt("arme").filter(|x| !x.is_empty()) {
        let en_main = session
            .combattant(attaquant)?
            .arme
            .as_ref()
            .map(|x| x.nom.clone());
        if en_main.as_deref() != Some(arme) {
            let fiche = if attaquant == JOUEUR {
                session.arme_par_nom(arme)?
            } else {
                session.univers.arme(arme)?.clone()
            };
            session.combat_en_cours_mut()?.degainer(qui, Some(fiche), false)?;
        }
    }
    let vehicules = a.textes("vehicules");
    for i in &vehicules {
        if session.engin(i)?.is_none() {
            return Err(ErreurOutil(format!(
                "{} n'a pas de véhicule.",
                session.nom_du_combattant(i)
            )));
        }
    }
    let utilisee = session.combattant(attaquant)?.arme.clone();
    let indices = |cle: &str, s: &Session| -> Result<Vec<usize>, ErreurOutil> {
        a.textes(cle).iter().map(|x| s.participant(x)).collect()
    };
    let cibles = indices("cibles", session)?;
    let couverts_lourds = indices("couvert_lourd", session)?;
    let sans_esquive = indices("sans_esquive", session)?;
    let voisins = indices("voisins", session)?;
    let difficulte = valeur_de(&DIFFICULTES, a.texte_ou("difficulte", "normale"))?;
    let tireur = a.texte_ou("tireur", "à pied").to_string();
    let rapport = {
        let Session {
            combat,
            vehicule,
            engins,
            ..
        } = session;
        let combat = combat
            .as_mut()
            .ok_or_else(|| ErreurOutil::new("Aucun combat en cours."))?;
        let mut libres: Vec<(String, &mut Engin)> = Vec::new();
        if let Some(e) = vehicule.as_mut() {
            libres.push((JOUEUR.to_string(), e));
        }
        for (id, e) in engins.iter_mut() {
            libres.push((id.clone(), e));
        }
        let mut choisis = Vec::new();
        for i in &vehicules {
            if let Some(k) = libres.iter().position(|(id, _)| id == i) {
                choisis.push(libres.remove(k).1);
            }
        }
        let options = OptionsZone {
            couverts_lourds,
            sans_esquive,
            voisins,
            difficulte,
            vehicules: choisis,
            tireur: &tireur,
        };
        combat.attaquer_zone(qui, &cibles, options)?
    };
    let mut rapport = rapport;
    if attaquant == JOUEUR
        && session.a_un_inventaire()
        && let Some(u) = utilisee.filter(|u| u.usage_unique)
    {
        // une grenade lancée n'est plus dans le sac
        session.avec_inventaire(|inv| {
            if inv.a(&u.nom, Some(Famille::Arme)) {
                inv.retirer(&u.nom, Some(Famille::Arme))?;
            }
            Ok(())
        })?;
    }
    let c = session.combattant_mut(attaquant)?;
    if let Some(drone) = c.drone.as_mut().filter(|d| d.modele.kamikaze) {
        drone.structure = 0;
        c.fiche.set_pv(0);
        c.fiche.set_etat(Etat::Mort);
        rapport
            .effets
            .push(format!("{} se détruit en explosant.", c.nom()));
    }
    Ok(rapport_zone(&rapport))
}

// --- Stabiliser -------------------------------------------------------------------------------------------------

pub(super) const STABILISER: Outil = Outil {
    nom: "stabiliser",
    description: "Stabiliser un combattant mourant avec un jet de Médecine (action simple).",
    parametres: |s| {
        objet(
            proprietes(vec![
                ("soigneur", ids_schema(s, "Qui soigne.")),
                ("mourant", ids_schema(s, "Qui est mourant.")),
            ]),
            &["soigneur", "mourant"],
        )
    },
    fonction: stabiliser,
    disponible: toujours,
};

fn stabiliser(session: &mut Session, a: &Arguments) -> Resultat_ {
    let soigneur = a.texte("soigneur")?;
    let mourant = a.texte("mourant")?;
    session.combat_en_cours()?;
    let s = session.participant(soigneur)?;
    let m = session.participant(mourant)?;
    let r = session.combat_en_cours_mut()?.stabiliser(s, m)?;
    let mut resultat = resume(&r);
    resultat.insert(
        "etat".into(),
        Value::from(session.combattant(mourant)?.fiche.etat().valeur()),
    );
    Ok(resultat)
}

// --- Le tour de parole et la fiche du combat ---------------------------------------------------------------------

/// L'identifiant de celui qui joue.
pub(super) fn qui_joue(session: &Session) -> Option<String> {
    let i = session.combat.as_ref()?.au_tour_de()?;
    session.identifiant(i)
}

/// Ce que le MJ doit faire maintenant.
pub(super) fn consigne(session: &Session) -> String {
    let Some(c) = &session.combat else {
        return String::new();
    };
    let Some(i) = c.au_tour_de() else {
        return "Plus personne ne peut agir : termine le combat avec fin_combat.".to_string();
    };
    let id = session.identifiant(i).unwrap_or_default();
    if id == JOUEUR {
        return "C'est au tour du joueur : raconte ce qui vient de se passer, puis demande-lui ce qu'il fait. Ne \
                joue pas son tour à sa place."
            .to_string();
    }
    let nom = c.combattant(i).map(|x| x.nom().to_string()).unwrap_or_default();
    let mut consigne = format!("C'est au tour de {nom} ({id}) : joue son action, puis appelle fin_de_tour.");
    if !session.joueur().is_ok_and(Combattant::conscient) {
        consigne.push_str(
            " Le joueur est hors de combat : décide ce que font les ennemis (achever, fouiller, fuir) et termine le \
             combat avec fin_combat dès que possible.",
        );
    }
    consigne
}

/// Une ligne de la fiche du combat : PV, état, arme, PM, sorts.
pub(super) fn ligne_combattant(c: &Combattant) -> String {
    let f = &c.fiche;
    let etat = format!(
        "{}{}",
        f.etat().valeur(),
        if f.blessure_grave() {
            ", blessure grave"
        } else {
            ""
        }
    );
    let mut arme = c
        .arme
        .as_ref()
        .map_or_else(|| "sans arme".to_string(), |a| a.nom.clone());
    if c.arme.as_ref().is_some_and(|a| a.munitions.is_some()) {
        let restantes = c
            .munitions_restantes()
            .map_or_else(|| "None".to_string(), |n| n.to_string());
        arme.push_str(&format!(" ({restantes} balles)"));
    }
    let mut ligne = format!("{} : {}/{} PV, {etat}, {arme}", c.nom(), f.pv(), f.pv_max());
    let pm = match f {
        crate::combat::Fiche::Personnage(p) => {
            let p = p.borrow();
            (p.pm_max() != 0).then_some(p.pm)
        }
        crate::combat::Fiche::Pnj(p) => (!p.sorts.is_empty()).then_some(p.pm),
    };
    if let Some(pm) = pm {
        ligne.push_str(&format!(", {pm} PM"));
    }
    if !c.effets.is_empty() {
        ligne.push_str(&format!(" ; sorts : {}", effets(c).join(", ")));
    }
    ligne
}

/// Une ligne du compte rendu en puce Markdown ; ses détails (indentés) en sous-puces.
fn puce(ligne: &str) -> String {
    if ligne.starts_with(' ') {
        format!("  - {}", strip_python(ligne))
    } else {
        format!("- {ligne}")
    }
}

/// La fiche du combat en Markdown : l'état réel de chacun, puis ce qui s'est passé. Pour le MJ, le dernier round
/// seulement ; dans combat.md, tout le combat.
pub(super) fn fiche(session: &Session, historique: bool) -> String {
    let Some(c) = &session.combat else {
        return String::new();
    };
    let mut lignes = vec![
        format!("# Combat — round {}", c.round),
        String::new(),
        "Ordre d'initiative, la flèche montre qui joue :".to_string(),
        String::new(),
    ];
    let actif = c.au_tour_de();
    for &i in &c.ordre {
        if let Some(x) = c.combattant(i) {
            let fleche = if actif == Some(i) { "→ " } else { "" };
            lignes.push(format!("- {fleche}{}", ligne_combattant(x)));
        }
    }
    let rounds = if historique {
        &session.rounds[..]
    } else {
        let debut = session.rounds.len().saturating_sub(1);
        session.rounds.get(debut..).unwrap_or_default()
    };
    for (numero, evenements) in rounds {
        lignes.push(String::new());
        lignes.push(format!("## Round {numero}"));
        lignes.push(String::new());
        lignes.extend(evenements.iter().map(|e| puce(e)));
    }
    lignes.join("\n") + "\n"
}

pub(super) const FIN_DE_TOUR: Outil = Outil {
    nom: "fin_de_tour",
    description: "Terminer le tour de celui qui joue : le moteur passe au suivant dans l'ordre d'initiative. Après \
                  le dernier, il clôt le round (tests des mourants) et te renvoie la fiche du combat : raconte \
                  d'après elle.",
    parametres: |_| {
        objet(
            proprietes(vec![(
                "passe",
                super::booleen("Vrai seulement si le joueur a dit qu'il ne fait rien ce tour."),
            )]),
            &[],
        )
    },
    fonction: fin_de_tour,
    disponible: toujours,
};

fn fin_de_tour(session: &mut Session, a: &Arguments) -> Resultat_ {
    let c = session.combat_en_cours()?;
    let joueur = session.joueur()?;
    let au_joueur = c.au_tour_de().is_some() && c.au_tour_de() == session.indice(JOUEUR);
    let rien_fait = TypeAction::TOUS.iter().all(|t| joueur.budget.utilise(*t) == 0);
    if au_joueur && !a.oui("passe") && rien_fait {
        return Err(ErreurOutil::new(
            "Le joueur n'a encore rien fait ce tour : rends-lui la main (raconte, puis demande-lui ce qu'il fait). \
             S'il a dit qu'il ne fait rien, mets passe à vrai.",
        ));
    }
    let round_avant = c.round;
    let evenements = session.evenements_du_round();
    let c = session.combat_en_cours_mut()?;
    let tests = c.fin_de_tour();
    let nouveau_round = c.round != round_avant;
    let tests: Vec<Value> = tests
        .iter()
        .map(|(nom, t)| {
            Value::Object(fusion(
                proprietes(vec![("qui", Value::from(nom.as_str()))]),
                resume(t),
            ))
        })
        .collect();
    let mut resultat = proprietes(vec![
        ("round", Value::from(c.round)),
        ("nouveau_round", Value::from(nouveau_round)),
        ("tests_des_mourants", Value::Array(tests)),
    ]);
    if !c.sauvegardes.is_empty() {
        let sauvegardes: Vec<Value> = c
            .sauvegardes
            .iter()
            .map(|s| {
                let mut d = proprietes(vec![
                    ("qui", Value::from(s.qui.as_str())),
                    ("sort", Value::from(s.sort.as_str())),
                ]);
                d = fusion(d, resume(&s.test));
                d.insert("degats".into(), Value::from(s.degats));
                d.insert("fini".into(), Value::from(s.fini));
                Value::Object(d)
            })
            .collect();
        resultat.insert("sauvegardes".into(), Value::Array(sauvegardes));
        c.sauvegardes.clear();
    }
    if nouveau_round {
        session.pour_tous_les_engins(|engin| engin.coupe = (engin.coupe - 1).max(0));
        let mut lignes = decrire(
            "fin_de_tour",
            &json!({}),
            &Value::Object(resultat.clone()),
            session,
        );
        lignes.pop();
        let mut evenements = evenements;
        evenements.extend(lignes);
        session.rounds.push((round_avant, evenements));
        session.debut_round = session.journal.len() + 1; // + 1 : cet appel-ci
        resultat.insert("fiche".into(), Value::from(fiche(session, false)));
        if let Some(campagne) = session.memoire.campagne.clone() {
            campagne
                .ecrire_combat(&fiche(session, true))
                .map_err(|e| ErreurOutil(format!("La fiche du combat n'a pas pu être écrite ({e}).")))?;
        }
    }
    resultat.insert("au_tour_de".into(), texte_ou_null(qui_joue(session).as_deref()));
    resultat.insert("consigne".into(), Value::from(consigne(session)));
    Ok(resultat)
}

/// Le résultat du combat, écrit par le moteur : ce sont des faits, pas du récit.
fn bilan(session: &Session) -> Result<Vec<String>, ErreurOutil> {
    let joueur = session.joueur()?;
    let mut lignes = vec![ligne_combattant(joueur)];
    let c = session.combat_en_cours()?;
    let j = session.indice(JOUEUR);
    for &i in &c.ordre {
        if Some(i) == j {
            continue;
        }
        if let Some(x) = c.combattant(i) {
            let etat = x.fiche.etat();
            let pv = if etat == Etat::Mort {
                String::new()
            } else {
                format!(", {}/{} PV", x.fiche.pv(), x.fiche.pv_max())
            };
            lignes.push(format!("{} : {}{pv}", x.nom(), etat.valeur()));
        }
    }
    Ok(lignes)
}

/// Les moments forts d'un combat ou d'une scène : trois phrases au plus.
pub(super) fn moments_forts(texte: &str, quoi: &str) -> Result<String, ErreurOutil> {
    let texte = strip_python(texte);
    if texte.is_empty() {
        return Err(ErreurOutil(format!(
            "Raconte les moments forts {quoi}, en trois phrases au plus."
        )));
    }
    let longueur = texte.chars().count();
    if longueur > MOMENTS_FORTS_MAX {
        return Err(ErreurOutil(format!(
            "Trop long ({longueur} caractères) : trois phrases au plus."
        )));
    }
    Ok(texte.to_string())
}

/// « jour 1, matin » → « Jour 1, matin » (`str.capitalize` de Python).
pub(super) fn capitaliser(texte: &str) -> String {
    let mut lettres = texte.chars();
    match lettres.next() {
        Some(premiere) => premiere
            .to_uppercase()
            .chain(lettres.as_str().to_lowercase().chars())
            .collect(),
        None => String::new(),
    }
}

pub(super) const FIN_COMBAT: Outil = Outil {
    nom: "fin_combat",
    description: "Terminer le combat (victoire, fuite, reddition…). Raconte ses moments forts en trois phrases au \
                  plus : le moteur les garde dans les souvenirs de la campagne, avec le résultat. Les PNJ restent \
                  connus.",
    parametres: |_| {
        objet(
            proprietes(vec![(
                "moments_forts",
                texte_libre("Les moments forts du combat, trois phrases au plus."),
            )]),
            &["moments_forts"],
        )
    },
    fonction: fin_combat,
    disponible: toujours,
};

fn fin_combat(session: &mut Session, a: &Arguments) -> Resultat_ {
    session.combat_en_cours()?;
    let texte = moments_forts(a.texte("moments_forts")?, "du combat")?;
    let evenements = session.evenements_du_round();
    let round = session.combat_en_cours()?.round;
    if !evenements.is_empty() {
        session.rounds.push((round, evenements));
    }
    // Les PNJ connus de la mémoire gardent leur état réel : un mort ne revient pas
    let c = session.combat_en_cours()?;
    let j = session.indice(JOUEUR);
    let mut adversaires = Vec::new();
    let mut etats = Vec::new();
    for &i in &c.ordre {
        if Some(i) == j {
            continue;
        }
        if let Some(x) = c.combattant(i) {
            adversaires.push(x.nom().to_string());
            let etat = if x.fiche.etat() == Etat::Mort {
                MORT
            } else {
                VIVANT
            };
            etats.push((session.identifiant(i).unwrap_or_default(), etat));
        }
    }
    for (id, etat) in etats {
        session.memoire.marquer_etat(&id, etat)?;
    }
    let lignes: Vec<String> = bilan(session)?.iter().map(|l| format!("- {l}")).collect();
    let souvenir = format!(
        "## {} — Combat contre {} ({round} round{})\n\n{texte}\n\n{}\n",
        capitaliser(&session.moment.to_string()),
        adversaires.join(", "),
        if round > 1 { "s" } else { "" },
        lignes.join("\n")
    );
    // D'abord le souvenir ; la fiche n'est effacée que s'il est bien écrit
    session.memoire.ajouter_souvenir(&souvenir).map_err(|erreur| {
        ErreurOutil(format!(
            "Le souvenir n'a pas pu être écrit ({erreur}) : le combat reste ouvert."
        ))
    })?;
    if let Some(campagne) = &session.memoire.campagne {
        campagne
            .effacer_combat()
            .map_err(|e| ErreurOutil(format!("La fiche du combat n'a pas pu être effacée ({e}).")))?;
    }
    session.fermer_combat();
    session.mode_combat = None;
    session.rounds.clear();
    session.oublier_les_effets();
    for id in std::iter::once(JOUEUR.to_string()).chain(session.pnj()) {
        let c = session.combattant_mut(&id)?;
        c.surpris = false;
        c.vise = false;
        c.a_vise = false;
        c.sursis = false;
        c.budget = BudgetRound::nouveau();
        c.defenses_ce_round = 0;
    }
    let mut etats = Dict::new();
    for id in session.ids() {
        etats.insert(
            id.clone(),
            Value::from(session.combattant(&id)?.fiche.etat().valeur()),
        );
    }
    let mut resultat = proprietes(vec![
        ("etats", Value::Object(etats)),
        ("souvenir", Value::from(souvenir)),
    ]);
    if session.melee.is_some() && session.monde.is_some() {
        resultat = fusion(resultat, super::monde::fin_de_melee(session)?);
    }
    Ok(resultat)
}
