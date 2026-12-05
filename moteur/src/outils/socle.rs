//! Les outils du socle : les familles, l'état, le temps, les tests hors combat, la santé mentale, les soins, les
//! jalons et les points de destin (`outils.py`, de `outils` à `point_de_destin`).

use serde_json::{Value, json};

use super::{
    Arguments, DIFFICULTES, DernierTest, ErreurOutil, JALONS, JOUEUR, Outil, Resultat_, Session, dehors,
    difficulte_schema, en_json, enum_, etat_combattant, etat_engin, etat_poursuite, fusion, ids_schema,
    objet, proprietes, resume, signe, test, toujours, valeur_de,
};
use crate::combat::{Fiche, TypeAction, laisser_pour_mort};
use crate::commerce;
use crate::economie::{self, Echeance, NiveauDeVie};
use crate::familles;
use crate::lieux;
use crate::meteo;
use crate::monde as monde_;
use crate::personnage::{Caracteristique, Dict, Etat};
use crate::progression;
use crate::resolution::{forcer, tester};
use crate::sante_mentale::{self, Choc};
use crate::soins;

// --- Les familles d'outils -----------------------------------------------------------------------------------

pub(super) const OUTILS: Outil = Outil {
    nom: "outils",
    description: "Ouvrir une famille d'outils dont tu as besoin et que tu n'as pas sous la main. Ses outils \
                  arrivent aussitôt : appelle ensuite celui qu'il te faut. Deux familles ouvertes au plus : la plus \
                  ancienne se referme ; toutes se referment à la fin de la scène.",
    parametres: |s| {
        objet(
            proprietes(vec![("famille", enum_(s.familles_fermees(), ""))]),
            &["famille"],
        )
    },
    fonction: outils,
    disponible: |s| !s.familles_fermees().is_empty(),
};

fn outils(session: &mut Session, a: &Arguments) -> Resultat_ {
    let famille = a.texte("famille")?;
    let refermee = session.ouvrir_famille(famille);
    let noms: Vec<&str> = familles::FAMILLES
        .iter()
        .filter(|f| f.nom == famille)
        .flat_map(|f| f.outils.iter().copied())
        .filter(|nom| super::outil(nom).is_some_and(|o| session.visible(o)))
        .collect();
    let mut r = proprietes(vec![
        ("famille_ouverte", Value::from(famille)),
        ("outils", en_json(&noms)),
    ]);
    if let Some(refermee) = refermee {
        r.insert("famille_refermee".into(), Value::from(refermee));
    }
    Ok(r)
}

// --- État ----------------------------------------------------------------------------------------------------

pub(super) const ETAT: Outil = Outil {
    nom: "etat",
    description: "Consulter l'état du personnage joueur, du temps et du combat en cours. N'a aucun effet sur le jeu.",
    parametres: |_| objet(Dict::new(), &[]),
    fonction: etat,
    disponible: toujours,
};

fn etat(session: &mut Session, _: &Arguments) -> Resultat_ {
    let joueur = session.joueur()?;
    let mut fiche = etat_combattant(session, JOUEUR, joueur);
    let inventaire = if session.a_un_inventaire() {
        Some(session.avec_inventaire(|inv| Ok(inv.resume().vers_json()))?)
    } else {
        None
    };
    {
        let p = session.personnage.borrow();
        let mut perso = proprietes(vec![
            ("sante_mentale", Value::from(p.sm)),
            ("sm_max", Value::from(p.sm_max())),
            ("points_destin", Value::from(p.points_destin)),
            ("xp", Value::from(p.xp)),
            ("argent", Value::from(p.argent)),
            ("monnaie", Value::from(session.univers.monnaie.as_str())),
            (
                "niveau_de_vie",
                Value::from(economie::niveau_effectif(&p).valeur()),
            ),
            ("prochaine_echeance", Value::from(format!("jour {}", p.echeance))),
        ]);
        if !p.dettes.is_empty() {
            let dettes: Vec<Value> = p
                .dettes
                .iter()
                .map(|d| {
                    json!({"creancier": d.get("creancier"), "reste_du": d.get("reste"),
                           "par_semaine": d.get("echeance")})
                })
                .collect();
            perso.insert("dettes".into(), Value::Array(dettes));
        }
        if !p.missions.is_empty() {
            let missions: Dict = p
                .missions
                .iter()
                .map(|(i, m)| (i.clone(), m.get("recompense").cloned().unwrap_or(Value::Null)))
                .collect();
            perso.insert("missions".into(), Value::Object(missions));
        }
        let troubles: Vec<&str> = p.troubles.iter().map(|t| t.type_trouble.valeur()).collect();
        perso.insert("troubles".into(), en_json(&troubles));
        perso.insert("folie".into(), Value::from(p.folie));
        fiche = fusion(fiche, perso);
        if session.a_la_magie() {
            fiche.insert("pm".into(), Value::from(p.pm));
            fiche.insert("pm_max".into(), Value::from(p.pm_max()));
            fiche.insert("domaines".into(), en_json(&p.domaines));
        }
        if !p.implants.is_empty() {
            let implants: Vec<String> = p
                .implants
                .iter()
                .map(|i| {
                    let nom = i.get("nom").and_then(Value::as_str).unwrap_or_default();
                    match i.get("cote").filter(|c| super::commerce_vrai(c)) {
                        Some(cote) => format!("{nom} ({})", cote.as_str().unwrap_or_default()),
                        None => nom.to_string(),
                    }
                })
                .collect();
            fiche.insert("implants".into(), en_json(&implants));
        }
        if let Some(vehicule) = &session.vehicule {
            fiche.insert("vehicule".into(), Value::Object(etat_engin(vehicule)));
        }
        if !p.objets.is_empty() {
            fiche.insert("objets".into(), en_json(&p.objets));
        }
    }
    if let Some(inventaire) = inventaire {
        fiche.insert("inventaire".into(), inventaire);
    }
    let mut pnj = Dict::new();
    for id in session.pnj() {
        let c = session.combattant(&id)?;
        pnj.insert(id.clone(), Value::Object(etat_combattant(session, &id, c)));
    }
    let mut resultat = proprietes(vec![
        ("moment", Value::from(session.moment.to_string())),
        ("joueur", Value::Object(fiche)),
        ("pnj", Value::Object(pnj)),
    ]);
    if let Some(c) = &session.combat {
        let ordre: Vec<&str> = c
            .ordre
            .iter()
            .filter_map(|&i| c.combattant(i))
            .map(|x| x.nom())
            .collect();
        let au_tour_de = c.au_tour_de().and_then(|i| c.combattant(i)).map(|x| x.nom());
        let joueur = session.joueur()?;
        let budget: Dict = TypeAction::TOUS
            .iter()
            .map(|t| (t.valeur().to_string(), Value::from(joueur.budget.restants(*t))))
            .collect();
        let mut combat = proprietes(vec![
            ("round", Value::from(c.round)),
            ("ordre", en_json(&ordre)),
            ("au_tour_de", super::texte_ou_null(au_tour_de)),
            ("budget_joueur", Value::Object(budget)),
        ]);
        if c.fumee != 0 {
            combat.insert("fumee_rounds".into(), Value::from(c.fumee));
        }
        resultat.insert("combat".into(), Value::Object(combat));
    }
    if session.poursuite.is_some() {
        resultat.insert("poursuite".into(), Value::Object(etat_poursuite(session)));
    }
    Ok(resultat)
}

// --- Le temps ------------------------------------------------------------------------------------------------

pub(super) const AVANCER_TEMPS: Outil = Outil {
    nom: "avancer_temps",
    description: "Faire avancer le temps à la période suivante (matin → après-midi → nuit → matin du jour suivant).",
    parametres: |s| objet(dehors(s, "le personnage a passé la période qui s'achève"), &[]),
    fonction: avancer_temps,
    disponible: toujours,
};

fn avancer_temps(session: &mut Session, a: &Arguments) -> Resultat_ {
    // Le temps de la période qui s'achève : un personnage sans armure resté dehors peut y prendre des dégâts (15.3)
    let degats = if a.oui("dehors") {
        meteo::degats_par_periode(session.monde.as_ref())
    } else {
        0
    };
    let mut exposition = None;
    let joueur = session.joueur()?;
    if degats != 0 && joueur.armure.is_none() && joueur.fiche.etat() != Etat::Mort {
        let r = session.blesser(JOUEUR, degats)?;
        let temps = session
            .monde
            .as_ref()
            .and_then(meteo::temps)
            .unwrap_or_else(|| "None".into());
        let mut e = proprietes(vec![
            ("cause", Value::from(format!("{temps}, dehors sans armure"))),
            ("degats", Value::from(r.degats)),
            ("pv", Value::from(r.pv_apres)),
            ("etat", Value::from(r.etat.valeur())),
        ]);
        if r.blessure_grave {
            e.insert("blessure_grave".into(), Value::Bool(true));
        }
        exposition = Some(e);
    }
    session.moment = session.moment.suivant();
    session.oublier_les_effets();
    let mut resultat = proprietes(vec![("moment", Value::from(session.moment.to_string()))]);
    if let Some(e) = exposition {
        resultat.insert("meteo".into(), Value::Object(e));
    }
    // Le coût de la vie tombe tout seul, tous les 7 jours (REGLES.md 13.2) : au MJ de le raconter
    let echeances = echeances_du_joueur(session);
    if let Some(arrivees) = livrer_les_commandes(session)? {
        resultat.insert("commandes_arrivees".into(), en_json(&arrivees));
    }
    if !echeances.is_empty() {
        resultat.insert("echeances".into(), Value::Array(decrire_echeances(&echeances)));
    }
    Ok(resultat)
}

/// Les commandes arrivées ce jour (`None` s'il n'y en a pas) ; leurs armes sont chargées.
pub(super) fn livrer_les_commandes(session: &mut Session) -> Result<Option<Vec<String>>, ErreurOutil> {
    if !session.a_un_inventaire() || session.personnage.borrow().commandes.is_empty() {
        return Ok(None);
    }
    let jour = session.moment.jour;
    let univers = &session.univers;
    let arrivees = session.avec_inventaire(|inv| Ok(commerce::livrer_les_commandes(inv, univers, jour)?))?;
    if arrivees.is_empty() {
        return Ok(None);
    }
    session.charger_les_armes()?;
    Ok(Some(arrivees))
}

/// Les échéances de la semaine passées jusqu'au jour courant (logé par son clan, le joueur ne paie pas son toit).
pub(super) fn echeances_du_joueur(session: &mut Session) -> Vec<Echeance> {
    let loge = session.monde.as_ref().is_some_and(monde_::loge);
    let jour = session.moment.jour;
    economie::passer_les_echeances(&mut session.personnage.borrow_mut(), jour, loge)
}

/// Les échéances de la semaine, pour le MJ : le loyer, les dettes, le lien à charge.
pub(super) fn decrire_echeances(echeances: &[Echeance]) -> Vec<Value> {
    echeances
        .iter()
        .map(|e| {
            let mut ligne = if e.payee {
                proprietes(vec![
                    ("jour", Value::from(e.jour)),
                    ("niveau_de_vie", Value::from(e.niveau.as_str())),
                    ("cout", Value::from(e.cout)),
                    ("argent", Value::from(e.argent)),
                ])
            } else {
                proprietes(vec![
                    ("jour", Value::from(e.jour)),
                    ("niveau_de_vie", Value::from(e.niveau.as_str())),
                    ("cout", Value::from(e.cout)),
                    ("impayee", Value::Bool(true)),
                    (
                        "consequence",
                        Value::from("il vit à la rue jusqu'à ce qu'une semaine soit payée"),
                    ),
                ])
            };
            if !e.dettes_payees.is_empty() {
                let dettes: Vec<Value> = e
                    .dettes_payees
                    .iter()
                    .map(|(c, s, r)| json!({"creancier": c, "somme": s, "reste_du": r}))
                    .collect();
                ligne.insert("dettes_payees".into(), Value::Array(dettes));
            }
            if !e.dettes_manquees.is_empty() {
                let dettes: Vec<Value> = e
                    .dettes_manquees
                    .iter()
                    .map(|(c, s, n)| {
                        json!({"creancier": c, "somme": s, "echeances_manquees": n,
                               "consequence": "le créancier fait monter la menace d'un cran : raconte-le"})
                    })
                    .collect();
                ligne.insert("dettes_manquees".into(), Value::Array(dettes));
            }
            if let Some(lien) = e.lien {
                let texte = if lien {
                    "payé"
                } else {
                    "impayé : le temps passé avec son lien ne le réconforte plus, ouvre un fil"
                };
                ligne.insert("lien_a_charge".into(), Value::from(texte));
            }
            Value::Object(ligne)
        })
        .collect()
}

// --- Tests hors combat ---------------------------------------------------------------------------------------

/// Le champ « piste » de test_competence, dans une campagne qui a sa météo (REGLES.md 15.3).
fn piste(s: &Session) -> Dict {
    if !meteo::actif(s.monde.as_ref()) {
        return Dict::new();
    }
    proprietes(vec![(
        "piste",
        super::booleen(
            "Vrai si le test sert à suivre une piste (traces, empreintes), dehors : la pluie et la neige la changent.",
        ),
    )])
}

/// Le champ « fouille_quartier » de test_competence, dans une campagne qui a ses lieux (REGLES.md 15.4).
fn fouille(s: &Session) -> Dict {
    if !lieux::actifs(s.monde.as_ref()) {
        return Dict::new();
    }
    proprietes(vec![(
        "fouille_quartier",
        super::booleen(
            "Vrai si le personnage fouille le quartier pour y trouver un lieu, une personne ou une rumeur : une \
             Investigation réussie peut alors révéler un lieu caché. Faux pour toute autre recherche.",
        ),
    )])
}

/// Les compétences, avec leur nom dans cet univers, triées.
pub(super) fn competences_triees(s: &Session) -> Vec<String> {
    let mut noms: Vec<String> = s.noms_competences.keys().cloned().collect();
    noms.sort();
    noms
}

/// Le nom de socle d'une compétence de l'univers.
pub(super) fn socle_de(s: &Session, competence: &str) -> Result<String, ErreurOutil> {
    s.noms_competences
        .get(competence)
        .cloned()
        .ok_or_else(|| ErreurOutil(format!("'{competence}'")))
}

pub(super) const TEST_COMPETENCE: Outil = Outil {
    nom: "test_competence",
    description: "Faire un test de compétence du personnage joueur. À utiliser dès qu'une action a une issue \
                  incertaine et des conséquences. Le moteur lance le d100 ; raconte ensuite le résultat selon son \
                  degré.",
    parametres: |s| {
        let base = proprietes(vec![
            (
                "competence",
                enum_(
                    competences_triees(s),
                    "La compétence, avec son nom dans cet univers.",
                ),
            ),
            ("difficulte", difficulte_schema()),
            (
                "pourquoi",
                super::texte_libre("Ce que le personnage tente, en une phrase."),
            ),
        ]);
        let tout = fusion(
            fusion(fusion(base, dehors(s, "l'action se passe")), piste(s)),
            fouille(s),
        );
        objet(tout, &["competence", "difficulte"])
    },
    fonction: test_competence,
    disponible: toujours,
};

fn test_competence(session: &mut Session, a: &Arguments) -> Resultat_ {
    let competence = a.texte("competence")?;
    let nom_difficulte = a.texte("difficulte")?;
    let socle = socle_de(session, competence)?;
    let monde = session.monde.as_ref();
    let meteo = if a.oui("dehors") {
        meteo::modificateur(monde, &socle)
            + if a.oui("piste") {
                meteo::modificateur_de_piste(monde)
            } else {
                0
            }
    } else {
        0
    };
    let valeur = session.joueur()?.valeur(&socle)? + meteo;
    let difficulte = valeur_de(&DIFFICULTES, nom_difficulte)?;
    let resultat = tester(session.des(), valeur, difficulte, false, 0);
    progression::cocher(&mut session.personnage.borrow_mut(), &socle, &resultat);
    if session.combat.is_none() {
        session.joueur_mut()?.consommer_effets_du_jet();
    }
    session.dernier_test = Some(DernierTest {
        valeur,
        difficulte: nom_difficulte.to_string(),
        resultat,
        nom: competence.to_string(),
    });
    let mut trouve = None;
    if a.oui("fouille_quartier")
        && socle == "Investigation"
        && resultat.reussi()
        && session.combat.is_none()
        && lieux::actifs(session.monde.as_ref())
        && let Some(monde) = session.monde.as_mut()
    {
        trouve = lieux::reveler(monde);
    }
    let mut r = proprietes(vec![("competence", Value::from(competence))]);
    r = fusion(r, test(&resultat));
    if meteo != 0 {
        let temps = session
            .monde
            .as_ref()
            .and_then(meteo::temps)
            .unwrap_or_else(|| "None".into());
        r.insert("meteo".into(), Value::from(format!("{temps} : {}", signe(meteo))));
    }
    if let Some(lieu) = trouve {
        r.insert(
            "lieu_trouve".into(),
            Value::from(format!(
                "En cherchant, il découvre un lieu caché du quartier : {}, tenu par {}.",
                lieu.nom, lieu.tenancier.nom
            )),
        );
    }
    Ok(r)
}

pub(super) const TEST_CARACTERISTIQUE: Outil = Outil {
    nom: "test_caracteristique",
    description: "Faire un test de caractéristique du personnage joueur, quand aucune compétence ne correspond.",
    parametres: |_| {
        objet(
            proprietes(vec![
                (
                    "caracteristique",
                    enum_(Caracteristique::TOUTES.map(Caracteristique::libelle), ""),
                ),
                ("difficulte", difficulte_schema()),
            ]),
            &["caracteristique", "difficulte"],
        )
    },
    fonction: test_caracteristique,
    disponible: toujours,
};

fn test_caracteristique(session: &mut Session, a: &Arguments) -> Resultat_ {
    let nom = a.texte("caracteristique")?;
    let nom_difficulte = a.texte("difficulte")?;
    let carac = Caracteristique::TOUTES
        .into_iter()
        .find(|c| c.libelle() == nom)
        .ok_or_else(|| ErreurOutil(format!("'{nom}'")))?;
    let valeur = session.personnage.borrow().carac(carac) + session.joueur()?.modificateur_magique();
    let difficulte = valeur_de(&DIFFICULTES, nom_difficulte)?;
    let resultat = tester(session.des(), valeur, difficulte, false, 0);
    if session.combat.is_none() {
        session.joueur_mut()?.consommer_effets_du_jet();
    }
    session.dernier_test = Some(DernierTest {
        valeur,
        difficulte: nom_difficulte.to_string(),
        resultat,
        nom: nom.to_string(),
    });
    Ok(fusion(
        proprietes(vec![("caracteristique", Value::from(nom))]),
        test(&resultat),
    ))
}

pub(super) const FORCER_JET: Outil = Outil {
    nom: "forcer_jet",
    description: "Forcer le dernier test raté : le joueur retente en changeant d'approche, une seule fois. S'il \
                  rate encore, la conséquence doit être grave. À n'utiliser que si le joueur le demande.",
    parametres: |_| objet(Dict::new(), &[]),
    fonction: forcer_jet,
    disponible: toujours,
};

fn forcer_jet(session: &mut Session, _: &Arguments) -> Resultat_ {
    let Some(t) = session.dernier_test.clone() else {
        return Err(ErreurOutil::new("Aucun test à forcer."));
    };
    let difficulte = valeur_de(&DIFFICULTES, &t.difficulte)?;
    let resultat = forcer(session.des(), t.valeur, &t.resultat, difficulte, false, 0)?;
    let nom = t.nom.clone();
    session.dernier_test = Some(DernierTest { resultat, ..t });
    let mut r = proprietes(vec![("test", Value::from(nom))]);
    r = fusion(r, resume(&resultat));
    r.insert(
        "consequence_grave".into(),
        Value::from(resultat.consequence_grave()),
    );
    Ok(r)
}

// --- Santé mentale, soins, repos -----------------------------------------------------------------------------

pub(super) const CHOC: Outil = Outil {
    nom: "choc",
    description: "Infliger un choc au personnage joueur. Choisis le choc dans la liste ; le moteur calcule sa \
                  gravité (lien, accoutumance, réglages de l'univers) et lance le test de Santé mentale.",
    parametres: |_| {
        let description: Vec<String> = Choc::TOUS
            .iter()
            .map(|c| format!("{} : {}", c.nom(), c.description()))
            .collect();
        objet(
            proprietes(vec![
                (
                    "choc",
                    enum_(Choc::TOUS.iter().map(|c| c.nom()), &description.join(" ; ")),
                ),
                (
                    "concerne_lien",
                    super::booleen("Vrai si le choc touche le lien du personnage."),
                ),
                (
                    "en_combat",
                    super::booleen("Vrai si le choc survient en plein combat."),
                ),
            ]),
            &["choc"],
        )
    },
    fonction: choc,
    disponible: toujours,
};

fn choc(session: &mut Session, a: &Arguments) -> Resultat_ {
    let nom = a.texte("choc")?;
    let choc = Choc::depuis_nom(nom).ok_or_else(|| ErreurOutil(format!("'{nom}'")))?;
    let reglages = session.univers.reglages_mentaux();
    let moment = session.moment;
    let perso = std::rc::Rc::clone(&session.personnage);
    let r = sante_mentale::subir_choc(
        session.des(),
        &mut perso.borrow_mut(),
        choc,
        moment,
        &reglages,
        a.oui("concerne_lien"),
        a.oui("en_combat"),
    );
    let (Some(gravite), Some(jet)) = (r.gravite, r.test) else {
        return Ok(proprietes(vec![
            ("choc", Value::from(r.choc.description())),
            ("test", Value::Bool(false)),
            (
                "explication",
                Value::from("Ce choc ne déclenche pas de test ici."),
            ),
        ]));
    };
    let mut resultat = proprietes(vec![
        ("choc", Value::from(r.choc.description())),
        ("gravite", Value::from(gravite.nom().to_lowercase())),
    ]);
    resultat = fusion(resultat, resume(&jet));
    resultat.insert("perte".into(), Value::from(r.perte));
    resultat.insert("sante_mentale".into(), Value::from(r.sm_apres));
    if let Some(crise) = r.crise {
        resultat.insert(
            "crise".into(),
            json!({"type": crise.valeur(), "rounds": r.duree_crise}),
        );
    }
    if let Some(trouble) = &r.trouble {
        resultat.insert("trouble".into(), Value::from(trouble.type_trouble.valeur()));
    }
    if r.folie {
        resultat.insert("folie".into(), Value::Bool(true));
    }
    Ok(resultat)
}

pub(super) const SOIGNER: Outil = Outil {
    nom: "soigner",
    description: "Soigner le personnage joueur avec un jet de Médecine (un soin réussi par demi-journée ; après un \
                  échec, seul un autre soigneur peut retenter). Le soigneur peut être le joueur lui-même ou un PNJ \
                  créé avec creer_pnj.",
    parametres: |s| {
        objet(
            proprietes(vec![("soigneur", ids_schema(s, "Qui soigne."))]),
            &["soigneur"],
        )
    },
    fonction: soigner,
    disponible: toujours,
};

/// La fiche d'un PNJ qui soigne (une copie : un PNJ ne progresse pas).
fn fiche_de_pnj(session: &Session, identifiant: &str) -> Result<crate::combat::FichePnj, ErreurOutil> {
    match &session.combattant(identifiant)?.fiche {
        Fiche::Pnj(f) => Ok((**f).clone()),
        Fiche::Personnage(p) => Ok(crate::combat::FichePnj::nouvelle(&p.borrow().nom, 0, 0)),
    }
}

fn soigner(session: &mut Session, a: &Arguments) -> Resultat_ {
    let soigneur = a.texte("soigneur")?;
    let moment = session.moment;
    let perso = std::rc::Rc::clone(&session.personnage);
    let r = if soigneur == JOUEUR {
        soins::se_soigner(session.des(), &mut perso.borrow_mut(), moment)?
    } else {
        let mut fiche = fiche_de_pnj(session, soigneur)?;
        soins::soigner(session.des(), &mut fiche, &mut perso.borrow_mut(), moment)?
    };
    let mut resultat = resume(&r.test);
    resultat.insert("pv_gagnes".into(), Value::from(r.gain));
    resultat.insert("pv".into(), Value::from(r.pv_apres));
    resultat.insert(
        "blessure_grave_soignee".into(),
        Value::from(r.blessure_grave_soignee),
    );
    Ok(resultat)
}

pub(super) const REPOS: Outil = Outil {
    nom: "repos",
    description: "Faire se reposer le personnage joueur : court (30 min) ou moyen (1 à 2 h) une fois par \
                  demi-journée, long la nuit.",
    parametres: |s| {
        let base = proprietes(vec![
            ("type", enum_(super::REPOS.map(|(n, _)| n), "")),
            ("interrompu", json!({"type": "boolean"})),
        ]);
        objet(fusion(base, dehors(s, "le repos se prend")), &["type"])
    },
    fonction: repos,
    disponible: toujours,
};

fn repos(session: &mut Session, a: &Arguments) -> Resultat_ {
    let type_ = a.texte("type")?;
    // Un repos pris dehors par certains temps ne rend rien, mais le temps est passé (REGLES.md 15.3)
    let accable = a.oui("dehors") && meteo::repos_nul(session.monde.as_ref());
    let repos = valeur_de(&REPOS_TABLE, type_)?;
    let r = {
        let mut p = session.personnage.borrow_mut();
        let sans_abri = economie::a_la_rue(&p);
        soins::reposer(
            &mut p,
            repos,
            session.moment,
            session.univers.curseur,
            a.oui("interrompu") || accable,
            sans_abri,
        )?
    };
    let mut resultat = proprietes(vec![
        ("repos", Value::from(type_)),
        ("pv_gagnes", Value::from(r.gain)),
        ("pv", Value::from(r.pv_apres)),
        ("blessure_grave_guerie", Value::from(r.blessure_grave_guerie)),
    ]);
    if accable {
        let temps = session
            .monde
            .as_ref()
            .and_then(meteo::temps)
            .unwrap_or_else(|| "None".into());
        resultat.insert(
            "meteo".into(),
            Value::from(format!("{temps} : un repos pris dehors ne rend rien")),
        );
    }
    if session.a_la_magie() {
        resultat.insert("pm_gagnes".into(), Value::from(r.pm_gagnes));
        resultat.insert("pm".into(), Value::from(r.pm_apres));
    }
    Ok(resultat)
}

const REPOS_TABLE: [(&str, soins::Repos); 3] = super::REPOS;

pub(super) const RECUPERER_SANTE_MENTALE: Outil = Outil {
    nom: "recuperer_sante_mentale",
    description: "Faire récupérer de la Santé mentale au joueur : une discussion (avec son lien ou longuement avec \
                  quelqu'un, une fois par jour) ou une thérapie pendant le repos long (une fois par nuit).",
    parametres: |s| {
        objet(
            proprietes(vec![
                ("source", enum_(["discussion", "thérapie"], "")),
                (
                    "avec_son_lien",
                    super::booleen("Pour une discussion : il passe ce temps avec son lien."),
                ),
                (
                    "soignant",
                    ids_schema(
                        s,
                        "Pour une thérapie : qui l'accompagne (le joueur seul, ou un PNJ).",
                    ),
                ),
                (
                    "competence",
                    enum_(["Perspicacité", "Médecine"], "Pour une thérapie."),
                ),
            ]),
            &["source"],
        )
    },
    fonction: recuperer_sante_mentale,
    disponible: toujours,
};

fn recuperer_sante_mentale(session: &mut Session, a: &Arguments) -> Resultat_ {
    let source = a.texte("source")?;
    let soignant = a.texte_ou("soignant", JOUEUR);
    let competence = a.texte_ou("competence", "Perspicacité");
    let moment = session.moment;
    let perso = std::rc::Rc::clone(&session.personnage);
    let r = if source == "discussion" {
        sante_mentale::discussion(
            session.des(),
            &mut perso.borrow_mut(),
            moment,
            a.oui("avec_son_lien"),
        )?
    } else {
        let niveau = economie::niveau_effectif(&perso.borrow());
        if niveau == NiveauDeVie::ALaRue {
            return Err(ErreurOutil(format!(
                "{} vit à la rue : pas de récupération de Santé mentale la nuit, faute d'un endroit sûr.",
                perso.borrow().nom
            )));
        }
        let bonus = if niveau == NiveauDeVie::Confortable {
            economie::BONUS_THERAPIE_CONFORTABLE
        } else {
            0
        };
        if soignant == JOUEUR {
            // Le joueur s'accompagne lui-même : la même fiche soigne et reçoit (une copie lit sa compétence)
            let mut lui = perso.borrow().clone();
            let r = sante_mentale::therapie(
                session.des(),
                &mut lui,
                &mut perso.borrow_mut(),
                moment,
                competence,
                bonus,
            )?;
            if let Some(t) = &r.test {
                progression::cocher(&mut perso.borrow_mut(), competence, t);
            }
            r
        } else {
            let mut fiche = fiche_de_pnj(session, soignant)?;
            sante_mentale::therapie(
                session.des(),
                &mut fiche,
                &mut perso.borrow_mut(),
                moment,
                competence,
                bonus,
            )?
        }
    };
    let mut resultat = proprietes(vec![
        ("sm_gagnee", Value::from(r.gain)),
        ("sante_mentale", Value::from(r.sm_apres)),
    ]);
    if let Some(t) = &r.test {
        resultat = fusion(resultat, resume(t));
    }
    if !r.troubles_gueris.is_empty() {
        let gueris: Vec<&str> = r
            .troubles_gueris
            .iter()
            .map(|t| t.type_trouble.valeur())
            .collect();
        resultat.insert("troubles_gueris".into(), en_json(&gueris));
    }
    Ok(resultat)
}

pub(super) const JALON: Outil = Outil {
    nom: "jalon",
    description: "Enregistrer un jalon de campagne atteint par le joueur (objectif ou quête réussis, arc terminé, \
                  motivation accomplie, fin de session). Il rapporte de la Santé mentale et de l'XP.",
    parametres: |_| {
        objet(
            proprietes(vec![("jalon", enum_(JALONS.map(|(n, _)| n), ""))]),
            &["jalon"],
        )
    },
    fonction: jalon,
    disponible: toujours,
};

fn jalon(session: &mut Session, a: &Arguments) -> Resultat_ {
    let nom = a.texte("jalon")?;
    let jalon = valeur_de(&JALONS, nom)?;
    let perso = std::rc::Rc::clone(&session.personnage);
    let r = sante_mentale::jalon_atteint(session.des(), &mut perso.borrow_mut(), jalon)?;
    let xp = progression::gagner_xp(&mut perso.borrow_mut(), jalon);
    Ok(proprietes(vec![
        ("jalon", Value::from(nom)),
        ("sm_gagnee", Value::from(r.gain)),
        ("sante_mentale", Value::from(r.sm_apres)),
        ("xp_gagnee", Value::from(xp)),
    ]))
}

pub(super) const POINT_DE_DESTIN: Outil = Outil {
    nom: "point_de_destin",
    description: "Utiliser un point de destin du joueur, seulement s'il l'accepte : « laisse_pour_mort » quand il \
                  vient de mourir, « sortir_de_la_folie » quand il a sombré.",
    parametres: |_| {
        objet(
            proprietes(vec![(
                "usage",
                enum_(["laisse_pour_mort", "sortir_de_la_folie"], ""),
            )]),
            &["usage"],
        )
    },
    fonction: point_de_destin,
    disponible: toujours,
};

fn point_de_destin(session: &mut Session, a: &Arguments) -> Resultat_ {
    let usage = a.texte("usage")?;
    if usage == "laisse_pour_mort" {
        laisser_pour_mort(session.joueur_mut()?)?;
    } else {
        sante_mentale::sauver_de_la_folie(&mut session.personnage.borrow_mut())?;
    }
    let p = session.personnage.borrow();
    Ok(proprietes(vec![
        ("usage", Value::from(usage)),
        ("points_destin_restants", Value::from(p.points_destin)),
        ("etat", Value::from(p.etat.valeur())),
        ("sante_mentale", Value::from(p.sm)),
    ]))
}
