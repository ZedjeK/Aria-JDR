//! Gagner de l'argent (REGLES.md 13.6 et 13.8) : les missions, le métier, les dettes, le butin et les caches.
//!
//! Comme pour le reste de l'économie, le MJ choisit dans des listes fermées (le danger d'une mission, la taille
//! d'une cache) et le moteur tire, compte et verse.
//!
//! Les missions ouvertes vivent dans la fiche (`Personnage::missions`, `{"recompense", "avance", "danger"}` par
//! identifiant), les dettes aussi (`Personnage::dettes`), sous la forme JSON de la 0.3.

use serde_json::Value;
use thiserror::Error;

use crate::commerce::{Marchandage, article, vrai};
use crate::des::Des;
use crate::economie::{self, Assortiment, MILITAIRE, Marchandise, PALIERS, decaler};
use crate::equipement::{Arme, Armure};
use crate::inventaire::{self as inv, Famille, Inventaire, InventaireImpossible};
use crate::personnage::{CompetenceInconnue, Dict, Personnage};
use crate::resolution::{Degre, Difficulte, Resultat, tester};

// --- Les missions ---------------------------------------------------------------------------------------

/// La récompense d'une mission, selon son danger, du service à l'exceptionnelle.
pub const RECOMPENSES: [(&str, i64); 6] = [
    ("un service", 200),
    ("simple", 500),
    ("risquée", 2000),
    ("dangereuse", 5000),
    ("très dangereuse", 10000),
    ("exceptionnelle", 20000),
];

/// La récompense d'un danger de la liste.
pub fn recompense(danger: &str) -> Option<i64> {
    RECOMPENSES.iter().find(|(d, _)| *d == danger).map(|(_, r)| *r)
}

/// Ce que les règles des gains ne permettent pas : le message est renvoyé tel quel au MJ.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct GainImpossible(pub String);

fn impossible(message: impl Into<String>) -> GainImpossible {
    GainImpossible(message.into())
}

impl From<CompetenceInconnue> for GainImpossible {
    fn from(e: CompetenceInconnue) -> Self {
        GainImpossible(e.to_string())
    }
}

/// Une mission ouverte : sa récompense, et l'avance déjà versée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mission {
    pub recompense: i64,
    pub avance: i64,
    /// Une maladresse au marchandage : le commanditaire retire son offre.
    pub retiree: bool,
}

fn danger_inconnu(danger: &str) -> GainImpossible {
    impossible(format!("Danger de mission inconnu : « {danger} »."))
}

/// Fixe la récompense d'une mission à son ouverture. Marchandée : un critique la monte d'un palier, une réussite
/// obtient une avance (deux paliers sous la récompense, versée tout de suite et déduite à la fin), une maladresse
/// la baisse d'un palier. `paliers` : ce que le commanditaire paie au-dessus du barème.
pub fn ouvrir_mission(
    perso: &mut Personnage,
    identifiant: &str,
    danger: &str,
    marchandage: Option<&Marchandage>,
    paliers: i32,
) -> Result<Mission, GainImpossible> {
    let mut somme = decaler(recompense(danger).ok_or_else(|| danger_inconnu(danger))?, paliers);
    let mut avance = 0;
    if let Some(m) = marchandage {
        if m.critique() {
            somme = decaler(somme, 1);
        } else if m.refus() {
            somme = decaler(somme, -1);
        } else if m.geste() {
            avance = decaler(somme, -2);
        }
    }
    let mut mission = Dict::new();
    mission.insert("recompense".to_string(), Value::from(somme));
    mission.insert("avance".to_string(), Value::from(avance));
    mission.insert("danger".to_string(), Value::from(danger));
    perso
        .missions
        .insert(identifiant.to_string(), Value::Object(mission));
    perso.argent += avance;
    Ok(Mission {
        recompense: somme,
        avance,
        retiree: false,
    })
}

/// Verse ce qui reste de la récompense si la mission est réussie. Une avance déjà touchée reste acquise.
pub fn clore_mission(
    perso: &mut Personnage,
    identifiant: &str,
    reussie: bool,
) -> Result<i64, GainImpossible> {
    let mission = perso
        .missions
        .shift_remove(identifiant)
        .ok_or_else(|| impossible(format!("Pas de mission ouverte « {identifiant} ».")))?;
    let mission = mission.as_object().cloned().unwrap_or_default();
    let reste = if reussie {
        economie::nombre(&mission, "recompense") - economie::nombre(&mission, "avance")
    } else {
        0
    };
    perso.argent += reste;
    Ok(reste)
}

// --- Exercer son métier ---------------------------------------------------------------------------------

/// Une semaine de travail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemaineDeTravail {
    pub test: Resultat,
    pub competence: String,
    pub revenu: i64,
    /// Une maladresse : une dette, un client mécontent, que le MJ raconte.
    pub ennui: bool,
}

/// Une semaine entière sans aventure : un test de la compétence principale du métier.
pub fn travailler(
    des: &mut Des,
    perso: &mut Personnage,
    competence: &str,
    rang: &str,
) -> Result<SemaineDeTravail, GainImpossible> {
    let test = tester(des, perso.valeur(competence)?, Difficulte::Normale, false, 0);
    let base = economie::rang(rang).revenu;
    // × 2, × 1,5, × 1 ou rien, arrondi vers le bas comme int() pour un revenu positif
    let revenu = match test.degre {
        Degre::Critique => base * 2,
        Degre::Majeure => base * 3 / 2,
        Degre::Reussite | Degre::Complication => base,
        Degre::Echec | Degre::Maladresse => 0,
    };
    perso.argent += revenu;
    Ok(SemaineDeTravail {
        ennui: test.degre == Degre::Maladresse,
        test,
        competence: competence.to_string(),
        revenu,
    })
}

// --- Les dettes -----------------------------------------------------------------------------------------

pub const EMPRUNT_MAX: i64 = 5000;
pub const SEMAINES_DE_REMBOURSEMENT: i64 = 12;

/// Les paliers qu'on peut emprunter : de 100 à 5 000.
pub fn sommes_empruntables() -> Vec<i64> {
    PALIERS
        .iter()
        .copied()
        .filter(|p| (100..=EMPRUNT_MAX).contains(p))
        .collect()
}

/// Jusqu'à 5 000 : on rembourse un dixième de la somme par semaine pendant 12 semaines (20 % d'intérêt).
pub fn emprunter(perso: &mut Personnage, creancier: &str, somme: i64) -> Result<Dict, GainImpossible> {
    let sommes = sommes_empruntables();
    if !sommes.contains(&somme) {
        let liste: Vec<String> = sommes.iter().map(i64::to_string).collect();
        return Err(impossible(format!(
            "On emprunte un palier, de 100 à {EMPRUNT_MAX} : [{}].",
            liste.join(", ")
        )));
    }
    let du: i64 = perso.dettes.iter().map(|d| economie::nombre(d, "reste")).sum();
    // EMPRUNT_MAX × 1,2, en entiers
    if (du + somme) * 10 > EMPRUNT_MAX * 12 {
        return Err(impossible(format!(
            "{} doit déjà trop : personne ne lui prêtera davantage.",
            perso.nom
        )));
    }
    let echeance = somme.div_euclid(10);
    let mut dette = Dict::new();
    dette.insert("creancier".to_string(), Value::from(creancier));
    dette.insert("echeance".to_string(), Value::from(echeance));
    dette.insert(
        "reste".to_string(),
        Value::from(echeance * SEMAINES_DE_REMBOURSEMENT),
    );
    dette.insert("manquees".to_string(), Value::from(0));
    perso.dettes.push(dette.clone());
    perso.argent += somme;
    Ok(dette)
}

// --- Le butin (13.8) ------------------------------------------------------------------------------------

/// Les niveaux de menace : nom, pourcentage de combat jusqu'où il va, argent par point de d6, chances sur 6 d'un
/// objet en plus.
pub const MENACES: [(&str, i32, i64, u32); 4] = [
    ("faible", 40, 10, 1),
    ("moyenne", 60, 20, 2),
    ("forte", 75, 50, 3),
    ("élite", 100, 100, 4),
];
/// Sur 10 : l'arme d'un adversaire vaincu est usée.
pub const CHANCE_USEE: u32 = 6;
/// La valeur d'une cache, selon sa taille.
pub const CACHES: [(&str, (i64, i64)); 4] = [
    ("petite", (50, 500)),
    ("moyenne", (500, 2000)),
    ("grosse", (2000, 10000)),
    ("un trésor", (10000, 50000)),
];
pub const OBJET_DE_VALEUR: &str = "un objet de valeur, à revendre";

/// Le niveau de menace d'un PNJ, d'après son pourcentage de combat : (nom, argent par point de d6, chances sur 6
/// d'un objet en plus).
pub fn menace(combat: i32) -> (&'static str, i64, u32) {
    let (nom, _, argent, chances) = MENACES
        .iter()
        .copied()
        .find(|(_, plafond, _, _)| combat <= *plafond)
        .unwrap_or(MENACES[MENACES.len() - 1]);
    (nom, argent, chances)
}

/// Ce qu'on peut trouver en plus sur un adversaire : des grenades de l'univers, une boîte de cartouches, un
/// garnisseur, un objet de valeur.
pub fn table_du_genre(univers: &dyn Assortiment) -> Vec<String> {
    let mut table: Vec<String> = univers
        .armes()
        .iter()
        .filter(|a| a.categorie == "grenades")
        .take(3)
        .map(|a| a.nom.clone())
        .collect();
    table.push(inv::GARNISSEUR.to_string());
    table.push(OBJET_DE_VALEUR.to_string());
    table.push(OBJET_DE_VALEUR.to_string());
    table
}

/// Ce qu'une fouille a trouvé. L'argent est déjà dans la poche ; les objets attendent d'être pris.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Butin {
    pub argent: i64,
    /// Nom, famille, et selon le cas qualite, charge, chargeurs, marque.
    pub objets: Vec<Dict>,
    pub menace: String,
}

fn objet_trouve(paires: &[(&str, Value)]) -> Dict {
    paires
        .iter()
        .map(|(cle, valeur)| (cle.to_string(), valeur.clone()))
        .collect()
}

/// Ce qu'un adversaire vaincu avait vraiment : son arme (usée 6 fois sur 10) avec ce qu'il restait dans son
/// chargeur et ses chargeurs de rechange (ceux qu'il lui restait, ou de 0 à 2), son armure (toujours usée), de
/// l'argent selon sa menace, et parfois un objet en plus.
#[allow(clippy::too_many_arguments)] // les paramètres de fouiller_un_corps(...) en Python, dans le même ordre
pub fn fouiller_un_corps(
    des: &mut Des,
    univers: &dyn Assortiment,
    combat: i32,
    arme: Option<&Arme>,
    armure: Option<&Armure>,
    dans_l_arme: i64,
    chargeurs: Option<i64>,
    marque: bool,
) -> Butin {
    let (nom_menace, par_point, chances) = menace(combat);
    let mut butin = Butin {
        argent: i64::from(des.lancer(6)) * par_point, // 1d6
        objets: Vec::new(),
        menace: nom_menace.to_string(),
    };
    if let Some(arme) = arme.filter(|a| !a.montee && a.nom != "Mains nues") {
        let mut objet = objet_trouve(&[
            ("nom", Value::from(arme.nom.as_str())),
            ("famille", Value::from(Famille::Arme.valeur())),
        ]);
        if marque {
            objet.insert("marque".to_string(), Value::Bool(true));
        }
        if des.lancer(10) <= CHANCE_USEE {
            objet.insert("qualite".to_string(), Value::from("usé"));
        }
        if arme.munitions.is_some() && !arme.usage_unique {
            objet.insert("charge".to_string(), Value::from(dans_l_arme));
            let rechange = match chargeurs {
                Some(n) => n,
                None => i64::from(des.lancer(3)) - 1,
            };
            objet.insert("chargeurs".to_string(), Value::from(rechange));
        }
        butin.objets.push(objet);
    }
    if let Some(armure) = armure {
        let mut objet = objet_trouve(&[
            ("nom", Value::from(armure.nom.as_str())),
            ("famille", Value::from(Famille::Armure.valeur())),
            ("qualite", Value::from("usé")),
        ]);
        if marque {
            objet.insert("marque".to_string(), Value::Bool(true));
        }
        butin.objets.push(objet);
    }
    if des.lancer(6) <= chances {
        let table = table_du_genre(univers);
        let i = (des.lancer(table.len() as u32) as usize).saturating_sub(1);
        let trouve = table.get(i).cloned().unwrap_or_default();
        let objet = if trouve == OBJET_DE_VALEUR {
            objet_trouve(&[
                ("nom", Value::from(trouve)),
                ("famille", Value::from(Famille::Objet.valeur())),
                ("valeur", Value::from(100)),
            ])
        } else if trouve == inv::GARNISSEUR {
            objet_trouve(&[
                ("nom", Value::from(trouve)),
                ("famille", Value::from(Famille::Outil.valeur())),
            ])
        } else {
            objet_trouve(&[
                ("nom", Value::from(trouve)),
                ("famille", Value::from(Famille::Arme.valeur())),
            ])
        };
        butin.objets.push(objet);
    }
    butin
}

/// La fourchette de valeur d'une cache de cette taille.
pub fn fourchette(taille: &str) -> Option<(i64, i64)> {
    CACHES.iter().find(|(t, _)| *t == taille).map(|(_, f)| *f)
}

/// Un élément tiré au dé dans une liste (un dé à autant de faces qu'elle a d'éléments).
fn tirer<'a, T>(des: &mut Des, liste: &'a [T]) -> Option<&'a T> {
    let i = (des.lancer(liste.len() as u32) as usize).saturating_sub(1);
    liste.get(i)
}

/// La valeur est tirée deux fois dans la fourchette de la taille, et on garde le plus petit résultat. Le contenu :
/// à peu près la moitié en argent, le reste en objets de l'univers. Une cache n'est jamais vide.
pub fn fouiller_une_cache(
    des: &mut Des,
    univers: &dyn Assortiment,
    taille: &str,
) -> Result<Butin, GainImpossible> {
    let (mini, maxi) =
        fourchette(taille).ok_or_else(|| impossible(format!("Taille de cache inconnue : « {taille} ».")))?;
    let echelle: Vec<i64> = PALIERS
        .iter()
        .copied()
        .filter(|p| (mini..=maxi).contains(p))
        .collect();
    let premier = tirer(des, &echelle).copied().unwrap_or(mini);
    let second = tirer(des, &echelle).copied().unwrap_or(mini);
    let valeur = premier.min(second);
    let mut reste = valeur.div_euclid(2);
    let mut butin = Butin {
        argent: valeur - reste,
        ..Butin::default()
    };
    let mut vendables: Vec<Marchandise> = univers
        .armes()
        .iter()
        .filter(|a| !a.montee)
        .map(Marchandise::Arme)
        .chain(univers.armures().iter().map(Marchandise::Armure))
        .filter(|o| economie::disponibilite(*o, Some(univers)) != MILITAIRE)
        .collect();
    vendables.sort_by(|a, b| a.nom().cmp(b.nom())); // stable, comme sorted()
    while reste >= 20 {
        let possibles: Vec<Marchandise> = vendables
            .iter()
            .copied()
            .filter(|o| economie::prix(*o, Some(univers)) <= reste)
            .collect();
        let Some(choisi) = tirer(des, &possibles).copied() else {
            break;
        };
        reste -= economie::prix(choisi, Some(univers));
        let objet = match choisi {
            Marchandise::Arme(arme) => {
                let mut objet = objet_trouve(&[
                    ("nom", Value::from(arme.nom.as_str())),
                    ("famille", Value::from(Famille::Arme.valeur())),
                ]);
                if arme.munitions.is_some() && !arme.usage_unique {
                    let capacite = arme.chargeur().map_or(0, |c| c.capacite);
                    objet.insert("charge".to_string(), Value::from(capacite));
                    objet.insert("chargeurs".to_string(), Value::from(0));
                }
                objet
            }
            autre => objet_trouve(&[
                ("nom", Value::from(autre.nom())),
                ("famille", Value::from(Famille::Armure.valeur())),
            ]),
        };
        butin.objets.push(objet);
    }
    butin.argent += reste; // ce qui n'a pas trouvé d'objet à sa mesure reste en argent
    Ok(butin)
}

/// Range dans l'inventaire un objet trouvé. Un objet de valeur se revendra à son prix.
pub fn prendre(
    inventaire: &mut Inventaire,
    univers: &dyn Assortiment,
    objet: &Dict,
) -> Result<inv::Objet, InventaireImpossible> {
    let nom = economie::texte(objet, "nom");
    let mut details = Dict::new();
    for cle in ["qualite", "marque"] {
        if let Some(valeur) = objet.get(cle) {
            details.insert(cle.to_string(), valeur.clone());
        }
    }
    let famille = Famille::lire(&economie::texte(objet, "famille"))?;
    match famille {
        Famille::Arme => {
            let arme = univers.arme(&nom).ok_or_else(|| {
                InventaireImpossible(format!("Introuvable dans cet univers : arme « {nom} »."))
            })?;
            let mut d = Dict::new();
            d.insert(
                "charge".to_string(),
                objet.get("charge").cloned().unwrap_or(Value::from(0)),
            );
            d.extend(details);
            let entree = inventaire.ajouter(&nom, Famille::Arme, None, d)?;
            for _ in 0..economie::nombre(objet, "chargeurs") {
                inventaire.ajouter_chargeur(arme, None, None)?;
            }
            Ok(entree)
        }
        Famille::Objet => {
            let mut d = Dict::new();
            d.insert("petit".to_string(), Value::Bool(true));
            d.insert(
                "valeur".to_string(),
                objet.get("valeur").cloned().unwrap_or(Value::from(0)),
            );
            inventaire.ajouter(&nom, Famille::Objet, None, d)
        }
        autre => inventaire.ajouter(&nom, autre, None, details),
    }
}

/// Pour un objet de valeur trouvé en butin : ce qu'en donne un receleur. `None` pour tout autre objet (0 pour ce
/// qui ne se vend pas).
pub fn valeur_de_revente(univers: &dyn Assortiment, objet: &Dict) -> Option<i64> {
    if vrai(objet.get("valeur")) {
        return Some(economie::nombre(objet, "valeur"));
    }
    match article(univers, &economie::texte(objet, "nom")) {
        Ok(_) => None,
        Err(_) => Some(0),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::commerce::tests::{depart, yuki};
    use crate::commerce::{PERSUASION, marchander, vendre};
    use crate::economie::passer_les_echeances;
    use crate::economie::tests::{cyberpunk, empreinte};
    use crate::personnage::Caracteristique;

    fn arme(nom: &str) -> &'static Arme {
        cyberpunk().armes.iter().find(|a| a.nom == nom).unwrap()
    }

    fn armure(nom: &str) -> &'static Armure {
        cyberpunk().armures.iter().find(|a| a.nom == nom).unwrap()
    }

    fn texte(objets: &[Dict]) -> String {
        serde_json::to_string(objets).unwrap()
    }

    /// La valeur totale d'un butin : l'argent, et le prix de ce qu'il contient.
    fn valeur(b: &Butin) -> i64 {
        let u = cyberpunk();
        b.argent
            + b.objets
                .iter()
                .map(|o| {
                    let nom = o["nom"].as_str().unwrap();
                    let objet = if o["famille"] == "arme" {
                        Marchandise::Arme(arme(nom))
                    } else {
                        Marchandise::Armure(armure(nom))
                    };
                    economie::prix(objet, Some(u))
                })
                .sum::<i64>()
    }

    // --- Les missions ---------------------------------------------------------------------------------------

    #[test]
    fn une_mission_est_payee_a_la_cloture() {
        let mut p = yuki(1000);
        let m = ouvrir_mission(&mut p, "extraction", "risquée", None, 0).unwrap();
        assert_eq!((m.recompense, m.avance), (2000, 0));
        assert_eq!(
            serde_json::to_string(&p.missions).unwrap(),
            r#"{"extraction":{"recompense":2000,"avance":0,"danger":"risquée"}}"#
        );
        assert_eq!(clore_mission(&mut p, "extraction", true).unwrap(), 2000);
        assert!(p.argent == 3000 && p.missions.is_empty());
        // une mission ratée ne paie pas
        ouvrir_mission(&mut p, "livraison", "simple", None, 0).unwrap();
        assert_eq!(clore_mission(&mut p, "livraison", false).unwrap(), 0);
        assert_eq!(p.argent, 3000);
        assert!(clore_mission(&mut p, "livraison", true).is_err()); // déjà close
        assert!(ouvrir_mission(&mut p, "x", "suicidaire", None, 0).is_err());
    }

    #[test]
    fn marchander_une_mission() {
        for (jet, recompense, avance) in [(1, 5000, 0), (30, 2000, 500), (90, 2000, 0), (100, 1000, 0)] {
            let mut p = yuki(0);
            let m = marchander(&mut Des::truques(&[jet]), 50, "neutre", PERSUASION).unwrap();
            let mission = ouvrir_mission(&mut p, "m", "risquée", Some(&m), 0).unwrap();
            assert_eq!(
                (mission.recompense, mission.avance, p.argent),
                (recompense, avance, avance),
                "{jet}"
            );
            // l'avance est déduite à la fin
            assert_eq!(clore_mission(&mut p, "m", true).unwrap(), recompense - avance);
            assert_eq!(p.argent, recompense);
        }
    }

    #[test]
    fn la_prime_et_le_marchandage() {
        let mut p = yuki(0);
        assert_eq!(
            ouvrir_mission(&mut p, "a", "simple", None, 1).unwrap().recompense,
            1000
        );
        assert_eq!(
            ouvrir_mission(&mut p, "b", "simple", None, 0).unwrap().recompense,
            500
        );
    }

    // --- Exercer son métier ---------------------------------------------------------------------------------

    #[test]
    fn une_semaine_de_travail() {
        for (jet, revenu, ennui) in [
            (1, 1400, false),
            (20, 1050, false),
            (45, 700, false),
            (95, 0, false),
            (100, 0, true),
        ] {
            let mut p = yuki(1000); // un Solo : établi
            p.competences.insert("Athlétisme".to_string(), 60);
            let s = travailler(&mut Des::truques(&[jet]), &mut p, "Athlétisme", "établi").unwrap();
            assert_eq!(
                (s.revenu, s.ennui, p.argent),
                (revenu, ennui, 1000 + revenu),
                "{jet}"
            );
        }
        let mut p = yuki(0);
        assert!(travailler(&mut Des::truques(&[]), &mut p, "Pilotage spatial", "établi").is_err());
    }

    #[test]
    fn un_precaire_paie_tout_juste_sa_semaine() {
        let mut p = yuki(0);
        p.competences.insert("Intimidation".to_string(), 60);
        let s = travailler(&mut Des::truques(&[45]), &mut p, "Intimidation", "précaire").unwrap();
        assert_eq!(s.revenu, 350);
        passer_les_echeances(&mut p, 8, false);
        assert!(p.argent == 0 && !economie::a_la_rue(&p));
    }

    // --- Les dettes et le lien à charge ---------------------------------------------------------------------

    #[test]
    fn emprunter_et_rembourser() {
        let mut p = yuki(0);
        let dette = emprunter(&mut p, "usurier_tanaka", 2000).unwrap();
        assert_eq!(
            (
                economie::nombre(&dette, "echeance"),
                economie::nombre(&dette, "reste")
            ),
            (200, 2400)
        );
        assert_eq!(p.argent, 2000);
        assert_eq!(
            emprunter(&mut p, "usurier_tanaka", 300).unwrap_err().0,
            "On emprunte un palier, de 100 à 5000 : [100, 200, 500, 1000, 2000, 5000]."
        );
        assert!(
            emprunter(&mut p, "autre", 5000)
                .unwrap_err()
                .0
                .contains("déjà trop")
        );
        // la dette d'abord (200), puis le loyer (350)
        let e = passer_les_echeances(&mut p, 8, false);
        assert_eq!(
            e[0].dettes_payees,
            vec![("usurier_tanaka".to_string(), 200, 2200)]
        );
        assert!(e[0].payee && p.argent == 1450);
        p.argent = 100; // plus de quoi payer : l'échéance est manquée, et le loyer aussi
        let e = passer_les_echeances(&mut p, 15, false);
        assert_eq!(e[0].dettes_manquees[0].2, 1);
        assert!(!e[0].payee && p.argent == 100 && economie::nombre(&p.dettes[0], "reste") == 2200);
        p.argent = 50000;
        for jour in (22..22 + 7 * 11).step_by(7) {
            passer_les_echeances(&mut p, jour, false);
        }
        assert!(p.dettes.is_empty()); // onze échéances de plus : la dette est éteinte
    }

    #[test]
    fn le_lien_a_charge() {
        let mut p = yuki(1000);
        p.lien_a_charge = true;
        let e = passer_les_echeances(&mut p, 8, false);
        assert_eq!(e[0].lien, Some(true));
        assert_eq!(p.argent, 1000 - 200 - 350);
        p.argent = 100;
        let e = passer_les_echeances(&mut p, 15, false);
        assert_eq!(e[0].lien, Some(false));
        assert!(!p.charge_payee);
    }

    #[test]
    fn tout_survit_a_la_sauvegarde() {
        let mut p = yuki(1000);
        emprunter(&mut p, "tanaka", 1000).unwrap();
        ouvrir_mission(&mut p, "m", "simple", None, 0).unwrap();
        p.lien_a_charge = true;
        let relu = Personnage::depuis_json(&p.vers_json()).unwrap();
        assert_eq!(relu.dettes, p.dettes);
        assert_eq!(
            Value::Object(relu.missions),
            json!({"m": {"recompense": 500, "avance": 0, "danger": "simple"}})
        );
        assert!(relu.lien_a_charge && relu.argent == 2000);
    }

    // --- Le butin -------------------------------------------------------------------------------------------

    #[test]
    fn la_menace_d_un_pnj() {
        let noms: Vec<&str> = [20, 40, 41, 60, 61, 75, 76, 95]
            .iter()
            .map(|c| menace(*c).0)
            .collect();
        assert_eq!(
            noms,
            [
                "faible", "faible", "moyenne", "moyenne", "forte", "forte", "élite", "élite"
            ]
        );
    }

    #[test]
    fn fouiller_un_corps_donne_ce_qu_il_avait() {
        let u = cyberpunk();
        // 1d6 = 3 (argent : 3 × 20), 1d10 = 4 (usée), 1d6 = 6 (pas d'objet en plus : 2 chances sur 6 en menace
        // moyenne)
        let mut des = Des::truques(&[3, 4, 6]);
        let butin = fouiller_un_corps(
            &mut des,
            u,
            50,
            Some(arme("Pistolet léger")),
            Some(armure("Veste renforcée")),
            7,
            Some(1),
            false,
        );
        assert_eq!((butin.argent, butin.menace.as_str()), (60, "moyenne"));
        assert_eq!(
            texte(&butin.objets),
            r#"[{"nom":"Pistolet léger","famille":"arme","qualite":"usé","charge":7,"chargeurs":1},{"nom":"Veste renforcée","famille":"armure","qualite":"usé"}]"#
        );
        // un tueur d'élite, arme d'origine (1d10 = 9), un objet en plus (1d6 = 2 sur 4 chances), matériel marqué
        let mut des = Des::truques(&[6, 9, 2, 1]);
        let butin = fouiller_un_corps(
            &mut des,
            u,
            85,
            Some(arme("Fusil d'assaut")),
            None,
            0,
            Some(2),
            true,
        );
        assert_eq!(butin.argent, 600);
        assert!(!butin.objets[0].contains_key("qualite") && butin.objets[0]["marque"] == true);
        assert_eq!(butin.objets.len(), 2);
        let nom = butin.objets[1]["nom"].as_str().unwrap().to_string();
        assert!(table_du_genre(u).contains(&nom));
        let sans_arme = fouiller_un_corps(&mut Des::truques(&[1, 6]), u, 30, None, None, 0, None, false);
        assert!(sans_arme.argent == 10 && sans_arme.objets.is_empty());
    }

    /// Relevé avec le moteur Python de la 0.3 : l'empreinte des lignes « graine|combat=argent=menace=objets » de
    /// `gains.fouiller_un_corps(Des(graine), u, combat, arme, armure, dans_l_arme=3, marque=…)`.
    const CORPS_DE_LA_0_3: &str = "6f99707dfe050ecb340c2e1c2ec997d8b375ba2abd6a448252edf33dcc98935d";

    #[test]
    fn les_corps_fouilles_au_hasard_sont_ceux_de_la_0_3() {
        let u = cyberpunk();
        let mut lignes = Vec::new();
        for graine in 0..8 {
            for (combat, nom, sur_lui, marque) in [
                (30, "Pistolet léger", Some("Veste renforcée"), false),
                (55, "Fusil d'assaut", None, true),
                (90, "Katana", Some("Gilet balistique"), false),
            ] {
                let mut des = Des::avec_graine(graine);
                let b = fouiller_un_corps(
                    &mut des,
                    u,
                    combat,
                    Some(arme(nom)),
                    sur_lui.map(armure),
                    3,
                    None,
                    marque,
                );
                lignes.push(format!(
                    "{graine}|{combat}={}={}={}",
                    b.argent,
                    b.menace,
                    texte(&b.objets)
                ));
            }
        }
        assert_eq!(
            lignes[4],
            r#"1|55=40=moyenne=[{"nom":"Fusil d'assaut","famille":"arme","marque":true,"charge":3,"chargeurs":0}]"#
        );
        assert_eq!(empreinte(&lignes.join("\n")), CORPS_DE_LA_0_3);
    }

    #[test]
    fn les_caches() {
        let u = cyberpunk();
        for (taille, (mini, maxi)) in CACHES {
            for graine in 0..30 {
                let butin = fouiller_une_cache(&mut Des::avec_graine(graine), u, taille).unwrap();
                let v = valeur(&butin);
                assert!(
                    mini <= v && v <= maxi && PALIERS.contains(&v) && butin.argent > 0,
                    "{taille} {graine}"
                );
                for o in butin.objets.iter().filter(|o| o["famille"] == "arme") {
                    let a = Marchandise::Arme(arme(o["nom"].as_str().unwrap()));
                    assert_ne!(economie::disponibilite(a, Some(u)), MILITAIRE);
                }
            }
        }
        let valeurs: Vec<i64> = (0..200)
            .map(|g| valeur(&fouiller_une_cache(&mut Des::avec_graine(g), u, "petite").unwrap()))
            .collect();
        // deux tirages, on garde le plus bas : le maximum est rare
        let compte = |x: i64| valeurs.iter().filter(|v| **v == x).count();
        assert!(compte(500) < compte(50));
        assert!(fouiller_une_cache(&mut Des::truques(&[]), u, "énorme").is_err());
    }

    /// Relevé avec le moteur Python de la 0.3 : l'empreinte des lignes « taille|graine=argent=objets » de
    /// `gains.fouiller_une_cache(Des(graine), u, taille)`, pour les 4 tailles et les graines 0 à 29.
    const CACHES_DE_LA_0_3: &str = "e09bd0bea96e804ea82cbfbec2fe705f36ea815f92c6f1485b41f7071770bed0";

    #[test]
    fn les_caches_tirees_sont_celles_de_la_0_3() {
        let u = cyberpunk();
        let mut lignes = Vec::new();
        for (taille, _) in CACHES {
            for graine in 0..30 {
                let b = fouiller_une_cache(&mut Des::avec_graine(graine), u, taille).unwrap();
                lignes.push(format!("{taille}|{graine}={}={}", b.argent, texte(&b.objets)));
            }
        }
        assert_eq!(
            lignes[31],
            r#"moyenne|1=260=[{"nom":"Wakizashi","famille":"arme"},{"nom":"Couteaux de lancer","famille":"arme"},{"nom":"Grenade flash","famille":"arme"}]"#
        );
        assert_eq!(empreinte(&lignes.join("\n")), CACHES_DE_LA_0_3);
    }

    #[test]
    fn une_cache_et_un_objet_de_valeur() {
        let u = cyberpunk();
        let mut p = yuki(0);
        p.caracteristiques.insert(Caracteristique::Force, 80);
        let butin = fouiller_une_cache(&mut Des::avec_graine(2), u, "moyenne").unwrap();
        assert!(butin.argent > 0);
        let mut i = depart(&mut p);
        for objet in &butin.objets {
            prendre(&mut i, u, objet).unwrap();
            assert!(i.a(objet["nom"].as_str().unwrap(), None));
        }
        let valeur = json!({"nom": OBJET_DE_VALEUR, "famille": "objet", "valeur": 100});
        let entree = prendre(&mut i, u, valeur.as_object().unwrap()).unwrap();
        assert!(entree.petit());
        assert_eq!(valeur_de_revente(u, valeur.as_object().unwrap()), Some(100));
        let avant = i.personnage().argent;
        assert_eq!(vendre(&mut i, u, OBJET_DE_VALEUR, false, None).unwrap().prix, 100);
        assert_eq!(i.personnage().argent, avant + 100);
    }

    #[test]
    fn prendre_une_arme_trouvee_avec_ses_chargeurs() {
        let u = cyberpunk();
        let mut p = yuki(0);
        let mut i = depart(&mut p);
        let trouvee = json!({"nom": "Pistolet léger", "famille": "arme", "qualite": "usé", "charge": 5,
                             "chargeurs": 2, "marque": true});
        let entree = prendre(&mut i, u, trouvee.as_object().unwrap()).unwrap();
        assert_eq!(
            serde_json::to_string(&entree.details).unwrap(),
            r#"{"charge":5,"qualite":"usé","marque":true}"#
        );
        let chargeurs = i
            .chargeurs()
            .iter()
            .filter(|c| c.arme == "Pistolet léger")
            .count();
        assert_eq!(chargeurs, 2);
        let inconnue = json!({"nom": "Sabre laser", "famille": "arme"});
        assert!(prendre(&mut i, u, inconnue.as_object().unwrap()).is_err());
        assert_eq!(valeur_de_revente(u, inconnue.as_object().unwrap()), Some(0));
        assert_eq!(valeur_de_revente(u, trouvee.as_object().unwrap()), None);
    }
}
