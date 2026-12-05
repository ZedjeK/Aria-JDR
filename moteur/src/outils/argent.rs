//! Les outils de l'argent (REGLES.md 13) : voir une boutique, acheter, vendre, payer, commander, le niveau de vie,
//! les missions payées, fouiller et prendre, le métier, l'emprunt (`outils.py`, de `voir_boutique` à
//! `emprunter`).

use serde_json::{Value, json};

use super::socle::{decrire_echeances, echeances_du_joueur, livrer_les_commandes};
use super::{
    Arguments, ErreurOutil, Outil, Resultat_, Session, en_json, enum_, fusion, objet, proprietes, repr_liste,
    resume, test, texte_libre,
};
use crate::campagne::strip_python;
use crate::combat::{Fiche, ReserveCombattant, TypeAction};
use crate::commerce::{self, Marchandage};
use crate::economie::{self, NiveauDeVie};
use crate::gains;
use crate::inventaire::Famille;
use crate::lieux;
use crate::monde as monde_;
use crate::personnage::{Dict, Etat};
use crate::progression;
use crate::temps::Moment;

/// Le personnage a un inventaire : l'économie est en jeu.
pub(super) fn avec_economie(s: &Session) -> bool {
    s.a_un_inventaire()
}

/// Hors combat et hors poursuite : le MJ ne voit les outils du commerce que là où ils servent (en combat, il lui
/// reste l'inventaire, la fouille et la prise).
pub(super) fn au_calme(s: &Session) -> bool {
    avec_economie(s) && s.combat.is_none() && !s.en_poursuite()
}

// --- Les noms proches (difflib) ------------------------------------------------------------------------------

/// `SequenceMatcher(None, a, b).ratio()` de CPython (sans éléments à ignorer : `b` est court, l'auto-junk de
/// CPython n'agit qu'à partir de 200 éléments).
fn ratio(a: &[char], b: &[char]) -> f64 {
    let total = a.len() + b.len();
    if total == 0 {
        return 1.0;
    }
    let mut b2j: std::collections::HashMap<char, Vec<usize>> = std::collections::HashMap::new();
    for (j, c) in b.iter().enumerate() {
        b2j.entry(*c).or_default().push(j);
    }
    let plus_longue = |alo: usize, ahi: usize, blo: usize, bhi: usize| -> (usize, usize, usize) {
        let (mut besti, mut bestj, mut bestsize) = (alo, blo, 0usize);
        let mut j2len: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
        for i in alo..ahi {
            let mut nouveau = std::collections::HashMap::new();
            if let Some(js) = a.get(i).and_then(|c| b2j.get(c)) {
                for &j in js {
                    if j < blo {
                        continue;
                    }
                    if j >= bhi {
                        break;
                    }
                    let k = j.checked_sub(1).and_then(|p| j2len.get(&p)).copied().unwrap_or(0) + 1;
                    nouveau.insert(j, k);
                    if k > bestsize {
                        besti = i + 1 - k;
                        bestj = j + 1 - k;
                        bestsize = k;
                    }
                }
            }
            j2len = nouveau;
        }
        while besti > alo && bestj > blo && a.get(besti - 1) == b.get(bestj - 1) {
            besti -= 1;
            bestj -= 1;
            bestsize += 1;
        }
        while besti + bestsize < ahi
            && bestj + bestsize < bhi
            && a.get(besti + bestsize) == b.get(bestj + bestsize)
        {
            bestsize += 1;
        }
        (besti, bestj, bestsize)
    };
    let mut file = vec![(0, a.len(), 0, b.len())];
    let mut communs = 0usize;
    while let Some((alo, ahi, blo, bhi)) = file.pop() {
        let (i, j, k) = plus_longue(alo, ahi, blo, bhi);
        if k > 0 {
            communs += k;
            if alo < i && blo < j {
                file.push((alo, i, blo, j));
            }
            if i + k < ahi && j + k < bhi {
                file.push((i + k, ahi, j + k, bhi));
            }
        }
    }
    2.0 * communs as f64 / total as f64
}

/// `quick_ratio` : ce que les deux textes ont en commun, sans l'ordre.
fn ratio_rapide(a: &[char], b: &[char]) -> f64 {
    let mut compte: std::collections::HashMap<char, i64> = std::collections::HashMap::new();
    for c in b {
        *compte.entry(*c).or_insert(0) += 1;
    }
    let mut communs = 0usize;
    for c in a {
        let n = compte.entry(*c).or_insert(0);
        if *n > 0 {
            communs += 1;
        }
        *n -= 1;
    }
    2.0 * communs as f64 / (a.len() + b.len()) as f64
}

/// `difflib.get_close_matches(mot, possibles, n, cutoff)` de CPython 3.11.
pub(super) fn noms_proches(mot: &str, possibles: &[String], n: usize, seuil: f64) -> Vec<String> {
    let b: Vec<char> = mot.chars().collect();
    let mut trouves: Vec<(f64, &String)> = Vec::new();
    for x in possibles {
        let a: Vec<char> = x.chars().collect();
        let total = (a.len() + b.len()) as f64;
        let tres_rapide = if total == 0.0 {
            1.0
        } else {
            2.0 * a.len().min(b.len()) as f64 / total
        };
        if tres_rapide >= seuil && (total == 0.0 || ratio_rapide(&a, &b) >= seuil) {
            let r = ratio(&a, &b);
            if r >= seuil {
                trouves.push((r, x));
            }
        }
    }
    // heapq.nlargest(n, (score, x)) : les meilleurs scores, et à score égal le nom le plus grand
    trouves.sort_by(|p, q| q.0.total_cmp(&p.0).then_with(|| q.1.cmp(p.1)));
    trouves.into_iter().take(n).map(|(_, x)| x.clone()).collect()
}

/// Le nom tel que l'univers l'écrit. Les longues listes (tout ce qui s'achète, tous les implants) ne sont plus dans
/// le schéma de l'outil : le MJ donne un nom, et le moteur le vérifie ici. Un écart de casse est pardonné ; un nom
/// inconnu est refusé avec les noms proches, ou toute la liste s'il n'y en a aucun.
pub(super) fn nom_exact(nom: &str, connus: &[String], genre: &str) -> Result<String, ErreurOutil> {
    if connus.iter().any(|c| c == nom) {
        return Ok(nom.to_string());
    }
    let replie = strip_python(nom).to_lowercase();
    let memes: Vec<&String> = connus.iter().filter(|c| c.to_lowercase() == replie).collect();
    if let [seul] = memes.as_slice() {
        return Ok((*seul).clone());
    }
    let mut proches = noms_proches(nom, connus, 8, 0.5);
    if proches.is_empty() {
        proches = connus
            .iter()
            .filter(|c| c.to_lowercase().contains(&replie))
            .take(8)
            .cloned()
            .collect();
    }
    let suite = if proches.is_empty() {
        let mut tous = connus.to_vec();
        tous.sort();
        format!("Noms possibles : {}.", repr_liste(&tous))
    } else {
        format!("Noms proches : {}.", repr_liste(&proches))
    };
    Err(ErreurOutil(format!(
        "« {nom} » n'existe pas dans cet univers ({genre}). {suite}"
    )))
}

// --- Le lieu, le marchandage ---------------------------------------------------------------------------------

/// Ce que le quartier où se trouve le joueur change au commerce (REGLES.md 14.5 à 14.7). Sans monde : rien.
fn regles_du_lieu(session: &Session) -> Result<monde_::Commerce, ErreurOutil> {
    let Some(monde) = &session.monde else {
        return Ok(monde_::Commerce {
            refus: None,
            sans_receleur: false,
            neuf: 0,
            services: 0,
            amical: false,
        });
    };
    let regles = monde_::commerce(monde);
    if let Some(refus) = &regles.refus {
        return Err(ErreurOutil(refus.clone()));
    }
    Ok(regles)
}

/// Dans une campagne qui a ses lieux, on n'achète et on ne se soigne que là où un lieu le permet (REGLES.md 15.4).
pub(super) fn exiger_un_lieu(session: &Session, besoin: &str) -> Result<(), ErreurOutil> {
    if let Some(monde) = session.monde.as_ref().filter(|m| lieux::actifs(Some(m))) {
        lieux::exiger(monde, besoin)?;
    }
    Ok(())
}

fn decalage(session: &Session, categorie: &str) -> i32 {
    session
        .monde
        .as_ref()
        .map_or(0, |m| monde_::decalage(m, categorie))
}

/// Le test de marchandage demandé, ou `None`. « menace » : par l'Intimidation.
pub(super) fn marchandage(
    session: &mut Session,
    marchander: &str,
    attitude: &str,
) -> Result<Option<Marchandage>, ErreurOutil> {
    if marchander == "non" {
        return Ok(None);
    }
    let competence = if marchander == "menace" {
        commerce::INTIMIDATION
    } else {
        commerce::PERSUASION
    };
    let valeur = session.joueur()?.valeur(competence)?;
    let m = commerce::marchander(session.des(), valeur, attitude, competence)?;
    progression::cocher(&mut session.personnage.borrow_mut(), competence, &m.test);
    Ok(Some(m))
}

pub(super) fn rapport_marchandage(m: Option<&Marchandage>) -> Dict {
    let Some(m) = m else {
        return Dict::new();
    };
    let mut r = proprietes(vec![("marchandage", Value::Object(resume(&m.test)))]);
    if m.attitude_baisse() {
        r.insert(
            "attitude".into(),
            Value::from("le vendeur lui en veut : baisse son attitude d'un cran (noter_pnj)"),
        );
    }
    r
}

pub(super) fn marchander_schema() -> Value {
    json!({"type": "string", "enum": ["non", "persuasion", "menace"],
           "description": "Marchander : un seul test par transaction. Par la menace, le PNJ lui en voudra."})
}

pub(super) fn attitude_schema() -> Value {
    json!({"type": "string", "enum": commerce::ATTITUDES.map(|(a, _)| a),
           "description": "L'attitude du vendeur envers lui."})
}

fn objet_a_acheter_schema() -> Value {
    texte_libre(
        "Son nom exact dans cet univers : une arme, une armure, un véhicule, du matériel, « Boîte de cartouches \
         (arme) » ou « Chargeur (arme) ». S'il n'existe pas, le moteur te donne les noms proches.",
    )
}

fn objet_a_acheter(session: &Session, objet: &str) -> Result<String, ErreurOutil> {
    let univers = &session.univers;
    let catalogue = session.avec_inventaire(|inv| Ok(commerce::catalogue(univers, Some(inv))))?;
    nom_exact(objet, &catalogue, "objet à vendre")
}

fn argent(session: &Session) -> i64 {
    session.personnage.borrow().argent
}

fn monnaie(session: &Session) -> Value {
    Value::from(session.univers.monnaie.as_str())
}

fn categorie_de_prix(famille: &str) -> Option<&'static str> {
    commerce::CATEGORIES_DE_PRIX
        .iter()
        .find(|(f, _)| *f == famille)
        .map(|(_, c)| *c)
}

// --- Les boutiques ------------------------------------------------------------------------------------------

pub(super) const VOIR_BOUTIQUE: Outil = Outil {
    nom: "voir_boutique",
    description: "Montrer ce qu'un vendeur propose cette semaine, en plus du matériel courant (toujours disponible en \
                  ville, au prix) : ses occasions, ou, pour un contact du marché noir, ses objets restreints. Le \
                  moteur tire le stock ; il se renouvelle tous les 7 jours.",
    parametres: |_| {
        objet(
            proprietes(vec![
                (
                    "vendeur",
                    texte_libre("Son identifiant (le même d'une visite à l'autre)."),
                ),
                (
                    "marche_noir",
                    super::booleen("Vrai pour un contact du marché noir."),
                ),
            ]),
            &["vendeur"],
        )
    },
    fonction: voir_boutique,
    disponible: au_calme,
};

fn voir_boutique(session: &mut Session, a: &Arguments) -> Resultat_ {
    let vendeur = a.texte("vendeur")?;
    let marche_noir = a.oui("marche_noir");
    if regles_du_lieu(session)?.sans_receleur && marche_noir {
        return Err(ErreurOutil::new(
            "Les autorités tiennent ce quartier : pas de marché noir ici.",
        ));
    }
    let lignes = commerce::stock(&session.univers, vendeur, session.moment.jour, marche_noir)?;
    let rappel = if marche_noir {
        "Le matériel restreint hors de ce stock se commande (commander)."
    } else {
        "Tout le matériel courant de l'univers se vend aussi ici, au prix (acheter, état « neuf »)."
    };
    Ok(proprietes(vec![
        ("vendeur", Value::from(vendeur)),
        ("stock", en_json(&lignes)),
        ("argent", Value::from(argent(session))),
        ("rappel", Value::from(rappel)),
    ]))
}

pub(super) const ACHETER: Outil = Outil {
    nom: "acheter",
    description: "Acheter un objet pour le joueur : le moteur vérifie qu'il se vend, que l'argent et la place \
                  suffisent, débite et range l'objet. État « neuf » pour le matériel courant ; « occasion », « marque » \
                  ou « marché noir » pour un objet du stock d'un vendeur (voir_boutique). Le matériel militaire ne se \
                  vend pas.",
    parametres: |_| {
        objet(
            proprietes(vec![
                ("objet", objet_a_acheter_schema()),
                (
                    "etat",
                    enum_(
                        [
                            commerce::NEUF,
                            commerce::OCCASION,
                            commerce::MARQUE,
                            commerce::MARCHE_NOIR,
                        ],
                        "",
                    ),
                ),
                (
                    "vendeur",
                    texte_libre("Pour un objet de stock : l'identifiant du vendeur."),
                ),
                ("marchander", marchander_schema()),
                ("attitude", attitude_schema()),
            ]),
            &["objet"],
        )
    },
    fonction: acheter,
    disponible: au_calme,
};

fn acheter(session: &mut Session, a: &Arguments) -> Resultat_ {
    let etat = a.texte_ou("etat", commerce::NEUF);
    let vendeur = a.texte_ou("vendeur", "");
    if session.combat.is_some() {
        return Err(ErreurOutil::new("On n'achète rien en plein combat."));
    }
    let objet = objet_a_acheter(session, a.texte("objet")?)?;
    let lieu = regles_du_lieu(session)?;
    if etat == commerce::MARCHE_NOIR && lieu.sans_receleur {
        return Err(ErreurOutil::new(
            "Les autorités tiennent ce quartier : pas de marché noir ici.",
        ));
    }
    if etat != commerce::NEUF {
        let en_stock = commerce::stock(
            &session.univers,
            vendeur,
            session.moment.jour,
            etat == commerce::MARCHE_NOIR,
        )?;
        if !en_stock.iter().any(|l| l.objet == objet && l.etat == etat) {
            let noms: Vec<&str> = en_stock.iter().map(|l| l.objet.as_str()).collect();
            return Err(ErreurOutil(format!(
                "« {objet} » ({etat}) n'est pas dans le stock de « {vendeur} » cette semaine : {}.",
                repr_liste(&noms)
            )));
        }
    }
    let famille = commerce::article(&session.univers, &objet)?.famille;
    let categorie = categorie_de_prix(famille);
    if etat != commerce::MARCHE_NOIR {
        // le marché noir passe par un contact, pas par une boutique
        let besoin = if categorie.is_some() {
            lieux::ARMES
        } else {
            lieux::MATERIEL
        };
        exiger_un_lieu(session, besoin)?;
    }
    let decale =
        if etat == commerce::NEUF { lieu.neuf } else { 0 } + decalage(session, categorie.unwrap_or("tout"));
    let attitude = if lieu.amical {
        "amical"
    } else {
        a.texte_ou("attitude", "neutre")
    };
    let m = marchandage(session, a.texte_ou("marchander", "non"), attitude)?;
    let univers = &session.univers;
    let achat = session
        .avec_inventaire(|inv| Ok(commerce::acheter(inv, univers, &objet, etat, m.as_ref(), decale)?))?;
    session.charger_les_armes()?;
    if achat.refuse {
        let r = proprietes(vec![
            ("objet", Value::from(objet)),
            ("achete", Value::Bool(false)),
            (
                "raison",
                Value::from("le vendeur se braque : il ne vendra rien aujourd'hui"),
            ),
        ]);
        return Ok(fusion(r, rapport_marchandage(m.as_ref())));
    }
    let mut r = proprietes(vec![
        ("objet", Value::from(objet)),
        ("achete", Value::Bool(true)),
        ("prix", Value::from(achat.prix)),
        ("argent", Value::from(achat.argent)),
        ("monnaie", monnaie(session)),
    ]);
    if !achat.geste.is_empty() {
        r.insert("geste".into(), Value::from(achat.geste));
    }
    r = fusion(r, rapport_marchandage(m.as_ref()));
    let emplacements = session.avec_inventaire(|inv| Ok(inv.resume().emplacements))?;
    r.insert("emplacements".into(), Value::from(emplacements));
    Ok(r)
}

pub(super) const VENDRE: Outil = Outil {
    nom: "vendre",
    description: "Vendre un objet du joueur à un receleur, deux paliers sous sa valeur. Le matériel militaire, ou \
                  marqué par une police ou une corporation, ne se vend que par un contact.",
    parametres: |s| {
        let noms: Vec<String> = s
            .avec_inventaire(|inv| Ok(inv.noms(None).into_iter().map(str::to_string).collect()))
            .unwrap_or_default();
        objet(
            proprietes(vec![
                ("objet", enum_(noms, "")),
                ("par_un_contact", json!({"type": "boolean"})),
                ("marchander", marchander_schema()),
                ("attitude", attitude_schema()),
            ]),
            &["objet"],
        )
    },
    fonction: vendre,
    disponible: au_calme,
};

fn vendre(session: &mut Session, a: &Arguments) -> Resultat_ {
    let objet = a.texte("objet")?;
    let par_un_contact = a.oui("par_un_contact");
    if session.combat.is_some() {
        return Err(ErreurOutil::new("On ne vend rien en plein combat."));
    }
    let lieu = regles_du_lieu(session)?;
    if lieu.sans_receleur && !par_un_contact {
        return Err(ErreurOutil::new(
            "Les autorités tiennent ce quartier : pas de receleur ici. Il lui faut un contact, ou un autre quartier.",
        ));
    }
    if session.joueur()?.arme.as_ref().is_some_and(|x| x.nom == objet) {
        session.joueur_mut()?.arme = None;
    }
    let attitude = if lieu.amical {
        "amical"
    } else {
        a.texte_ou("attitude", "neutre")
    };
    let m = marchandage(session, a.texte_ou("marchander", "non"), attitude)?;
    let univers = &session.univers;
    let vente = session
        .avec_inventaire(|inv| Ok(commerce::vendre(inv, univers, objet, par_un_contact, m.as_ref())?))?;
    if vente.refuse {
        let r = proprietes(vec![
            ("objet", Value::from(objet)),
            ("vendu", Value::Bool(false)),
            (
                "raison",
                Value::from("le receleur se braque : il n'achètera rien aujourd'hui"),
            ),
        ]);
        return Ok(fusion(r, rapport_marchandage(m.as_ref())));
    }
    let r = proprietes(vec![
        ("objet", Value::from(objet)),
        ("vendu", Value::Bool(true)),
        ("prix", Value::from(vente.prix)),
        ("argent", Value::from(vente.argent)),
        ("monnaie", monnaie(session)),
    ]);
    Ok(fusion(r, rapport_marchandage(m.as_ref())))
}

pub(super) const PAYER: Outil = Outil {
    nom: "payer",
    description: "Faire payer un service au joueur : un service de la liste, ou, pour une information ou un \
                  pot-de-vin, un palier de prix. Une soirée de détente rend aussi de la Santé mentale (une fois par \
                  semaine). On paie l'acte, pas le résultat : le soin ou la thérapie se jouent ensuite avec leurs \
                  outils.",
    parametres: |_| {
        let mut services: Vec<&str> = commerce::SERVICES.iter().map(|(s, _)| *s).collect();
        services.extend(["une information", "un pot-de-vin"]);
        objet(
            proprietes(vec![
                ("service", enum_(services, "")),
                (
                    "palier",
                    json!({"type": "integer", "enum": commerce::PALIERS_LIBRES,
                           "description": "Pour une information ou un pot-de-vin seulement."}),
                ),
            ]),
            &["service"],
        )
    },
    fonction: payer,
    disponible: au_calme,
};

fn payer(session: &mut Session, a: &Arguments) -> Resultat_ {
    let service = a.texte("service")?;
    let jour = session.moment.jour;
    if service == commerce::DETENTE {
        let perso = std::rc::Rc::clone(&session.personnage);
        let gain = commerce::se_detendre(session.des(), &mut perso.borrow_mut(), jour)?;
        let p = perso.borrow();
        return Ok(proprietes(vec![
            ("service", Value::from(service)),
            (
                "prix",
                Value::from(commerce::prix_du_service(service).unwrap_or(0)),
            ),
            ("argent", Value::from(p.argent)),
            ("monnaie", monnaie(session)),
            ("sm_gagnee", Value::from(gain)),
            ("sante_mentale", Value::from(p.sm)),
        ]));
    }
    let somme = if let Some(prix) = commerce::prix_du_service(service) {
        // Le lieu et les événements déplacent le prix d'un service ; pas celui d'un pot-de-vin, que le MJ choisit
        let lieu = regles_du_lieu(session)?;
        let soin = commerce::SOINS.contains(&service);
        if soin {
            exiger_un_lieu(session, lieux::SOINS)?;
        }
        let categorie = if soin { "soins" } else { "services" };
        economie::decaler(prix, lieu.services + decalage(session, categorie))
    } else if let Some(palier) = a.entier_opt("palier") {
        palier
    } else {
        let paliers: Vec<String> = commerce::PALIERS_LIBRES.iter().map(i64::to_string).collect();
        return Err(ErreurOutil(format!(
            "Pour {service}, choisis un palier : [{}].",
            paliers.join(", ")
        )));
    };
    commerce::payer(
        &mut session.personnage.borrow_mut(),
        somme,
        &session.univers.monnaie,
    )?;
    Ok(proprietes(vec![
        ("service", Value::from(service)),
        ("prix", Value::from(somme)),
        ("argent", Value::from(argent(session))),
        ("monnaie", monnaie(session)),
    ]))
}

pub(super) const COMMANDER: Outil = Outil {
    nom: "commander",
    description: "Commander un objet restreint par un contact : un test de Persuasion (difficulté selon le lieu), un \
                  délai de 1 à 3 jours, un palier au-dessus du prix. La somme est payée à la commande, et l'objet \
                  arrive tout seul le jour dit.",
    parametres: |_| {
        objet(
            proprietes(vec![
                ("objet", objet_a_acheter_schema()),
                ("lieu", enum_(commerce::LIEUX.map(|(l, _)| l), "")),
            ]),
            &["objet", "lieu"],
        )
    },
    fonction: commander,
    disponible: au_calme,
};

fn commander(session: &mut Session, a: &Arguments) -> Resultat_ {
    let objet = objet_a_acheter(session, a.texte("objet")?)?;
    let lieu = a.texte("lieu")?;
    let valeur = session.joueur()?.valeur(commerce::PERSUASION)?;
    let jour = session.moment.jour;
    let perso = std::rc::Rc::clone(&session.personnage);
    let Session {
        univers, combat, des, ..
    } = session;
    let c = commerce::commander(
        super::des_de(combat, des),
        &mut perso.borrow_mut(),
        univers,
        &objet,
        valeur,
        lieu,
        jour,
    )?;
    progression::cocher(&mut perso.borrow_mut(), commerce::PERSUASION, &c.test);
    if !c.passee {
        let mut r = proprietes(vec![
            ("objet", Value::from(objet)),
            ("commande", Value::Bool(false)),
        ]);
        r = fusion(r, test(&c.test));
        r.insert("raison".into(), Value::from("le contact ne peut pas l'obtenir"));
        return Ok(r);
    }
    let mut r = proprietes(vec![
        ("objet", Value::from(objet)),
        ("commande", Value::Bool(true)),
    ]);
    r = fusion(r, test(&c.test));
    r = fusion(
        r,
        proprietes(vec![
            ("prix", Value::from(c.prix)),
            ("arrive", Value::from(format!("jour {}", c.jour))),
            ("argent", Value::from(argent(session))),
            ("monnaie", monnaie(session)),
        ]),
    );
    Ok(r)
}

pub(super) const NIVEAU_DE_VIE: Outil = Outil {
    nom: "niveau_de_vie",
    description: "Changer le niveau de vie du joueur (à la rue, modeste, confortable). Le nouveau tarif vaut à \
                  l'échéance suivante ; « payer_maintenant » règle tout de suite une semaine, pour quitter la rue.",
    parametres: |_| {
        objet(
            proprietes(vec![
                ("niveau", enum_(NiveauDeVie::TOUS.map(NiveauDeVie::valeur), "")),
                ("payer_maintenant", json!({"type": "boolean"})),
                (
                    "lien_a_charge",
                    super::booleen(
                        "Son lien dépend de lui : 200 par semaine, et le temps passé avec lui rend 1d6 au lieu de \
                         1d3.",
                    ),
                ),
            ]),
            &["niveau"],
        )
    },
    fonction: niveau_de_vie,
    disponible: au_calme,
};

fn niveau_de_vie(session: &mut Session, a: &Arguments) -> Resultat_ {
    let niveau = a.texte("niveau")?;
    let choisi = NiveauDeVie::depuis_valeur(niveau).ok_or_else(|| {
        ErreurOutil(format!(
            "{} is not a valid NiveauDeVie",
            super::repr_texte(niveau)
        ))
    })?;
    let mut p = session.personnage.borrow_mut();
    if let Some(lien) = a.oui_opt("lien_a_charge") {
        p.lien_a_charge = lien;
        p.charge_payee = true;
    }
    economie::changer_niveau_de_vie(&mut p, choisi);
    if a.oui("payer_maintenant") && !economie::payer_la_semaine(&mut p, false) {
        return Err(ErreurOutil(format!(
            "Pas assez d'argent pour une semaine en « {niveau} »."
        )));
    }
    let visage = session
        .univers
        .niveaux_de_vie
        .get(niveau)
        .map_or(niveau, String::as_str);
    Ok(proprietes(vec![
        (
            "niveau_de_vie",
            Value::from(economie::niveau_effectif(&p).valeur()),
        ),
        ("choisi", Value::from(niveau)),
        ("argent", Value::from(p.argent)),
        ("prochaine_echeance", Value::from(format!("jour {}", p.echeance))),
        ("lien_a_charge", Value::from(p.lien_a_charge)),
        ("visage", Value::from(visage)),
    ]))
}

// --- Gagner : les missions, le métier, les dettes, le butin (REGLES.md 13.6 et 13.8) -------------------------

pub(super) const OUVRIR_MISSION: Outil = Outil {
    nom: "ouvrir_mission",
    description: "Ouvrir une mission payée : un fil de l'histoire avec sa récompense, que le moteur fixe d'après le \
                  danger et versera à la clôture du fil si la mission est réussie. Le joueur peut marchander : un seul \
                  test.",
    parametres: |_| {
        objet(
            proprietes(vec![
                (
                    "identifiant",
                    texte_libre("Court et unique, par exemple extraction_tanaka."),
                ),
                (
                    "fil",
                    texte_libre("La mission en une phrase : qui la donne, ce qu'il faut faire."),
                ),
                ("danger", enum_(gains::RECOMPENSES.map(|(d, _)| d), "")),
                ("marchander", marchander_schema()),
                ("attitude", attitude_schema()),
            ]),
            &["identifiant", "fil", "danger"],
        )
    },
    fonction: ouvrir_mission,
    disponible: au_calme,
};

fn ouvrir_mission(session: &mut Session, a: &Arguments) -> Resultat_ {
    let identifiant = a.texte("identifiant")?;
    let danger = a.texte("danger")?;
    // refuse un identifiant déjà pris, avant tout test
    let texte = session.memoire.ouvrir_fil(identifiant, a.texte("fil")?)?.texte;
    let m = marchandage(
        session,
        a.texte_ou("marchander", "non"),
        a.texte_ou("attitude", "neutre"),
    )?;
    let mission = gains::ouvrir_mission(
        &mut session.personnage.borrow_mut(),
        identifiant,
        danger,
        m.as_ref(),
        0,
    )?;
    let mut r = proprietes(vec![
        ("mission", Value::from(identifiant)),
        ("texte", Value::from(texte)),
        ("recompense", Value::from(mission.recompense)),
        ("avance", Value::from(mission.avance)),
        ("argent", Value::from(argent(session))),
        ("monnaie", monnaie(session)),
    ]);
    r = fusion(r, rapport_marchandage(m.as_ref()));
    r.insert(
        "rappel".into(),
        Value::from("La récompense sera versée par clore_fil, avec reussie à vrai."),
    );
    Ok(r)
}

pub(super) const FOUILLER: Outil = Outil {
    nom: "fouiller",
    description: "Fouiller un adversaire vaincu ou une cache. Le moteur tire ce qu'on y trouve : l'argent va tout de \
                  suite dans la poche du joueur, les objets attendent qu'il les prenne (prendre). Un corps ne se \
                  fouille qu'une fois. En combat, on ne fouille pas : on ramasse seulement l'arme d'un adversaire à \
                  terre (action mineure).",
    parametres: |s| {
        let mut cibles = s.pnj_tries();
        cibles.push("cache".into());
        objet(
            proprietes(vec![
                ("cible", enum_(cibles, "Un PNJ vaincu, ou « cache ».")),
                (
                    "taille",
                    enum_(gains::CACHES.map(|(t, _)| t), "Pour une cache : sa taille."),
                ),
                (
                    "materiel_marque",
                    super::booleen(
                        "Vrai pour du matériel de police ou de corporation : traçable, il ne se revend que par un \
                         contact.",
                    ),
                ),
            ]),
            &["cible"],
        )
    },
    fonction: fouiller,
    disponible: avec_economie,
};

/// Un objet trouvé, en clair pour le MJ.
pub(super) fn trouvaille(o: &Dict) -> String {
    let mut details = Vec::new();
    if let Some(q) = o.get("qualite").filter(|q| super::commerce_vrai(q)) {
        details.push(q.as_str().unwrap_or_default().to_string());
    }
    if let Some(charge) = o.get("charge") {
        details.push(format!("{} cartouches dans l'arme", super::repr(charge)));
    }
    if let Some(c) = o.get("chargeurs").filter(|c| super::commerce_vrai(c)) {
        details.push(format!("{} chargeur(s) de rechange", super::repr(c)));
    }
    if o.get("marque").is_some_and(super::commerce_vrai) {
        details.push("marqué".to_string());
    }
    let nom = o.get("nom").and_then(Value::as_str).unwrap_or_default();
    if details.is_empty() {
        nom.to_string()
    } else {
        format!("{nom} ({})", details.join(", "))
    }
}

fn fouiller(session: &mut Session, a: &Arguments) -> Resultat_ {
    let cible = a.texte("cible")?;
    let butin;
    let origine;
    if cible == "cache" {
        if session.combat.is_some() {
            return Err(ErreurOutil::new("On ne fouille pas une cache en plein combat."));
        }
        let Some(taille) = a.texte_opt("taille") else {
            let tailles: Vec<&str> = gains::CACHES.iter().map(|(t, _)| *t).collect();
            return Err(ErreurOutil(format!(
                "Pour une cache, précise sa taille : {}.",
                repr_liste(&tailles)
            )));
        };
        // une cache n'est vide que si un événement a touché son lieu (REGLES.md 13.8)
        if let Some(videe) = session
            .monde
            .as_ref()
            .and_then(|m| monde_::raison(m, monde_::CACHES_VIDEES))
        {
            return Ok(proprietes(vec![
                ("cible", Value::from("cache")),
                ("vide", Value::Bool(true)),
                ("raison", Value::from(videe)),
                ("argent_trouve", Value::from(0)),
                ("objets", json!([])),
            ]));
        }
        let Session {
            univers, combat, des, ..
        } = session;
        butin = gains::fouiller_une_cache(super::des_de(combat, des), univers, taille)?;
        origine = format!("cache_{}", session.trouvailles.len() + 1);
    } else {
        let pnj = session.combattant(cible)?;
        let nom = pnj.nom().to_string();
        if pnj.fiche.etat() == Etat::Actif && !pnj.surpris {
            return Err(ErreurOutil(format!(
                "{nom} est debout et conscient : on ne le fouille pas."
            )));
        }
        if session.fouilles.contains(cible) {
            return Err(ErreurOutil(format!("{nom} a déjà été fouillé.")));
        }
        let restants = match &pnj.reserve {
            Some(ReserveCombattant::Pnj(r)) => Some(r.chargeurs_restants.len() as i64),
            _ => None,
        };
        let combat_pnj = match &pnj.fiche {
            Fiche::Pnj(f) => f.combat,
            Fiche::Personnage(_) => 0,
        };
        let (arme, armure) = (pnj.arme.clone(), pnj.armure.clone());
        let dans_l_arme = pnj.munitions_restantes().unwrap_or(0);
        let marque = a.oui("materiel_marque");
        let mut trouve = {
            let Session {
                univers, combat, des, ..
            } = session;
            gains::fouiller_un_corps(
                super::des_de(combat, des),
                univers,
                combat_pnj,
                arme.as_ref(),
                armure.as_ref(),
                dans_l_arme,
                restants,
                marque,
            )
        };
        origine = cible.to_string();
        if let Some(i) = session.indice(super::JOUEUR) {
            // sous le feu : son arme seulement, et rien d'autre
            session.combat_en_cours_mut()?.agir(i, TypeAction::Mineure)?;
            let arme_trouvee: Vec<Dict> = trouve
                .objets
                .into_iter()
                .filter(|o| o.get("famille").and_then(Value::as_str) == Some(Famille::Arme.valeur()))
                .take(1)
                .collect();
            trouve = gains::Butin {
                argent: 0,
                objets: arme_trouvee,
                menace: trouve.menace,
            };
            // son arme est ramassée : on ne la retrouvera pas en le fouillant après le combat
            session.combattant_mut(cible)?.arme = None;
        } else {
            session.fouilles.insert(cible.to_string());
        }
        butin = trouve;
    }
    session.personnage.borrow_mut().argent += butin.argent;
    session.trouvailles.insert(origine.clone(), butin.objets.clone());
    let objets: Vec<String> = butin.objets.iter().map(trouvaille).collect();
    let mut r = proprietes(vec![
        ("cible", Value::from(cible)),
        ("argent_trouve", Value::from(butin.argent)),
        ("argent", Value::from(argent(session))),
        ("monnaie", monnaie(session)),
        ("objets", en_json(&objets)),
        ("origine", Value::from(origine)),
    ]);
    if !butin.menace.is_empty() {
        r.insert("menace".into(), Value::from(butin.menace));
    }
    r.insert(
        "rappel".into(),
        Value::from("Le joueur choisit ce qu'il emporte : prendre, avec cette origine."),
    );
    Ok(r)
}

pub(super) const PRENDRE: Outil = Outil {
    nom: "prendre",
    description: "Prendre un objet trouvé en fouillant : il entre dans l'inventaire du joueur, s'il a la place.",
    parametres: |s| {
        let mut origines: Vec<String> = s.trouvailles.keys().cloned().collect();
        origines.sort();
        if origines.is_empty() {
            origines.push("aucune".into());
        }
        let noms: std::collections::BTreeSet<String> = s
            .trouvailles
            .values()
            .flatten()
            .filter_map(|o| o.get("nom").and_then(Value::as_str).map(str::to_string))
            .collect();
        let mut noms: Vec<String> = noms.into_iter().collect();
        if noms.is_empty() {
            noms.push("aucun".into());
        }
        objet(
            proprietes(vec![
                ("origine", enum_(origines, "La fouille d'où il vient.")),
                ("objet", enum_(noms, "")),
            ]),
            &["origine", "objet"],
        )
    },
    fonction: prendre,
    disponible: |s| avec_economie(s) && s.trouvailles.values().any(|t| !t.is_empty()),
};

fn prendre(session: &mut Session, a: &Arguments) -> Resultat_ {
    let origine = a.texte("origine")?;
    let objet = a.texte("objet")?;
    let trouves = session.trouvailles.get(origine).cloned().unwrap_or_default();
    let Some(k) = trouves
        .iter()
        .position(|o| o.get("nom").and_then(Value::as_str) == Some(objet))
    else {
        let noms: Vec<&str> = trouves
            .iter()
            .filter_map(|o| o.get("nom").and_then(Value::as_str))
            .collect();
        return Err(ErreurOutil(format!(
            "« {objet} » n'est pas dans « {origine} » : {}.",
            repr_liste(&noms)
        )));
    };
    let choisi = trouves.get(k).cloned().unwrap_or_default();
    let univers = &session.univers;
    session.avec_inventaire(|inv| Ok(gains::prendre(inv, univers, &choisi).map(|_| ())?))?;
    if let Some(liste) = session.trouvailles.get_mut(origine) {
        liste.remove(k);
    }
    session.charger_les_armes()?;
    let resume = session.avec_inventaire(|inv| Ok(inv.resume().vers_json()))?;
    let r = proprietes(vec![("pris", Value::from(trouvaille(&choisi)))]);
    Ok(fusion(r, resume.as_object().cloned().unwrap_or_default()))
}

pub(super) const SEMAINE_DE_TRAVAIL: Outil = Outil {
    nom: "semaine_de_travail",
    description: "Faire passer au joueur une semaine entière à exercer son métier, sans aventure : un test de sa \
                  compétence de métier donne le revenu de la semaine (parfois rien). La semaine passe pour de bon : le \
                  coût de la vie est débité, il se repose.",
    parametres: |_| objet(Dict::new(), &[]),
    fonction: semaine_de_travail,
    disponible: au_calme,
};

fn semaine_de_travail(session: &mut Session, _: &Arguments) -> Resultat_ {
    if session.combat.is_some() || session.poursuite.is_some() {
        return Err(ErreurOutil::new("Pas en plein combat ni en pleine poursuite."));
    }
    let parcours = session.personnage.borrow().parcours.clone();
    let competence = session
        .univers
        .parcours
        .get(&parcours)
        .and_then(|l| l.first())
        .cloned()
        .ok_or_else(|| ErreurOutil(format!("'{parcours}'")))?;
    let rang = session
        .univers
        .rangs
        .get(&parcours)
        .cloned()
        .unwrap_or_else(|| economie::RANG_PAR_DEFAUT.to_string());
    let perso = std::rc::Rc::clone(&session.personnage);
    let r = gains::travailler(session.des(), &mut perso.borrow_mut(), &competence, &rang)?;
    progression::cocher(&mut perso.borrow_mut(), &competence, &r.test);
    session.moment = Moment::new(session.moment.jour + economie::SEMAINE, session.moment.periode);
    session.oublier_les_effets();
    let echeances = echeances_du_joueur(session);
    {
        let mut p = perso.borrow_mut();
        if p.etat == Etat::Actif && !economie::a_la_rue(&p) && !p.blessure_grave {
            p.pv = p.pv_max();
        }
    }
    let mut resultat = proprietes(vec![(
        "competence",
        Value::from(session.univers.nom_affiche(&competence)),
    )]);
    resultat = fusion(resultat, resume(&r.test));
    resultat = fusion(
        resultat,
        proprietes(vec![
            ("revenu", Value::from(r.revenu)),
            ("argent", Value::from(argent(session))),
            ("monnaie", monnaie(session)),
            ("moment", Value::from(session.moment.to_string())),
            ("echeances", Value::Array(decrire_echeances(&echeances))),
        ]),
    );
    if r.ennui {
        resultat.insert(
            "ennui".into(),
            Value::from(
                "une maladresse : raconte l'ennui que ce travail lui vaut (un client mécontent, une dette)",
            ),
        );
    }
    if let Some(arrivees) = livrer_les_commandes(session)? {
        resultat.insert("commandes_arrivees".into(), en_json(&arrivees));
    }
    Ok(resultat)
}

pub(super) const EMPRUNTER: Outil = Outil {
    nom: "emprunter",
    description: "Faire emprunter de l'argent au joueur auprès d'un usurier ou d'un fixer : un palier, jusqu'à 5 000. \
                  Il rembourse un dixième de la somme par semaine pendant 12 semaines ; le moteur débite l'échéance \
                  avant le loyer et te prévient quand une échéance est manquée.",
    parametres: |_| {
        objet(
            proprietes(vec![
                (
                    "creancier",
                    texte_libre("Son identifiant de PNJ, par exemple usurier_tanaka."),
                ),
                (
                    "somme",
                    json!({"type": "integer", "enum": gains::sommes_empruntables()}),
                ),
            ]),
            &["creancier", "somme"],
        )
    },
    fonction: emprunter,
    disponible: au_calme,
};

fn emprunter(session: &mut Session, a: &Arguments) -> Resultat_ {
    let creancier = a.texte("creancier")?;
    let somme = a.entier_opt("somme").unwrap_or(0);
    let dette = gains::emprunter(&mut session.personnage.borrow_mut(), creancier, somme)?;
    Ok(proprietes(vec![
        ("creancier", Value::from(creancier)),
        ("somme", Value::from(somme)),
        (
            "echeance_par_semaine",
            dette.get("echeance").cloned().unwrap_or(Value::Null),
        ),
        (
            "total_a_rembourser",
            dette.get("reste").cloned().unwrap_or(Value::Null),
        ),
        ("argent", Value::from(argent(session))),
        ("monnaie", monnaie(session)),
    ]))
}
