//! Les PNJ tirés par le moteur (REGLES.md 15.2) : le MJ choisit un rôle et une menace, le code tire le reste.
//!
//! La menace donne le combat, les points de vie et le niveau des compétences ; le rôle donne trois compétences,
//! l'équipement (pris dans l'armurerie de l'univers) et les menaces permises. Deux traits, un caractère et un signe
//! physique, évitent que les PNJ se ressemblent. Une campagne sans `etat["pnj"]` garde l'ancien fonctionnement.
//!
//! Les rôles et les traits viennent de `bibliotheque\roles.json`.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

use crate::des::Des;
use crate::equipement::{ARMES_A_DISTANCE, Arme, Armure, CORPS_A_CORPS, Portee, Propriete};
use crate::monde::Monde;
use crate::ressources;

pub const FAIBLE: &str = "faible";
pub const MOYENNE: &str = "moyenne";
pub const FORTE: &str = "forte";
pub const ELITE: &str = "élite";

/// Ce que donne une menace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Menace {
    pub nom: &'static str,
    /// Le combat : base + dés × faces.
    pub combat: (i32, u32, u32),
    /// Les points de vie : base + 1 dé de tant de faces.
    pub pv: (i32, u32),
    /// Le niveau des compétences du rôle.
    pub niveau: i32,
}

/// Les menaces, de la plus faible à la plus forte.
pub const MENACES: [Menace; 4] = [
    Menace {
        nom: FAIBLE,
        combat: (20, 2, 10),
        pv: (6, 6),
        niveau: 40,
    },
    Menace {
        nom: MOYENNE,
        combat: (40, 2, 10),
        pv: (10, 6),
        niveau: 55,
    },
    Menace {
        nom: FORTE,
        combat: (55, 2, 10),
        pv: (14, 8),
        niveau: 70,
    },
    Menace {
        nom: ELITE,
        combat: (75, 1, 10),
        pv: (20, 10),
        niveau: 80,
    },
];
/// Les noms des menaces, de la plus faible à la plus forte (l'ordre de [`MENACES`]).
pub const ORDRE: [&str; 4] = [FAIBLE, MOYENNE, FORTE, ELITE];
/// La Dextérité : base + dés × faces.
pub const DEXTERITE: (i32, u32, u32) = (40, 2, 10);
pub const ROLES_PAR_GENRE: usize = 12;
/// Les caractères, et les signes physiques par genre.
pub const TRAITS: usize = 40;

/// Le plafond de menace d'une mission d'après son danger ; [`ELITE`] pour un danger qui n'est pas ici.
pub const PLAFONDS: [(&str, &str); 3] = [("un service", MOYENNE), ("simple", MOYENNE), ("risquée", FORTE)];
/// Le plafond de menace hors mission.
pub const HORS_MISSION: &str = FORTE;

pub const MELEE: &str = "mêlée";
pub const POING: &str = "poing";
pub const LONGUE: &str = "longue";
pub const CLASSES_D_ARMES: [&str; 3] = [MELEE, POING, LONGUE];
/// Classe d'armure → la protection visée, par menace (dans l'ordre de [`MENACES`]).
pub const ARMURES: [(&str, [i32; 4]); 3] = [
    ("aucune", [0, 0, 0, 0]),
    ("légère", [1, 1, 2, 2]),
    ("lourde", [2, 3, 3, 4]),
];

/// Ce que les règles des PNJ ne permettent pas : le message est renvoyé tel quel au MJ.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct PnjImpossible(pub String);

/// Un rôle de la bibliothèque.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Role {
    pub nom: String,
    pub competences: Vec<String>,
    /// Les classes d'arme permises ([`CLASSES_D_ARMES`]).
    pub armes: Vec<String>,
    /// La classe d'armure ([`ARMURES`]).
    pub armure: String,
    /// La menace la plus basse permise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<String>,
    /// La menace la plus haute permise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<String>,
}

/// `bibliotheque\roles.json` : les rôles et les signes par genre (« generique » pour les autres), les caractères.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Bibliotheque {
    roles: IndexMap<String, Vec<Role>>,
    caracteres: Vec<String>,
    signes: IndexMap<String, Vec<String>>,
}

/// Les armes et les armures où le PNJ prend son équipement : celles de l'univers.
#[derive(Debug, Clone, Copy)]
pub struct Armurerie<'a> {
    pub armes: &'a [Arme],
    pub armures: &'a [Armure],
}

/// Le profil tiré d'un PNJ. Les champs suivent l'ordre des clés du dict de la 0.3.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profil {
    pub combat: i32,
    pub pv: i32,
    pub dexterite: i32,
    pub niveau: i32,
    /// Les trois compétences du rôle, au niveau de la menace.
    pub competences: IndexMap<String, i32>,
    pub arme: Option<String>,
    pub armure: Option<String>,
    pub caractere: String,
    pub signe: String,
}

fn bibliotheque() -> Result<&'static Bibliotheque, PnjImpossible> {
    static BIBLIOTHEQUE: OnceLock<Result<Bibliotheque, String>> = OnceLock::new();
    BIBLIOTHEQUE
        .get_or_init(|| ressources::lire_bibliotheque("roles.json").map_err(|e| e.to_string()))
        .as_ref()
        .map_err(|e| PnjImpossible(e.clone()))
}

/// La table du genre ; celle du jeu générique sinon.
fn table<'a, T>(tables: &'a IndexMap<String, T>, genre: &str) -> Result<&'a T, PnjImpossible> {
    tables
        .get(genre)
        .or_else(|| tables.get("generique"))
        .ok_or_else(|| PnjImpossible("La bibliothèque des rôles n'a pas de table « generique ».".to_string()))
}

/// La place d'une menace dans l'ordre (`ORDRE.index` du Python), de faible (0) à élite (3) ; `None` pour une
/// menace inconnue.
pub fn rang(menace: &str) -> Option<usize> {
    ORDRE.iter().position(|m| *m == menace)
}

/// Une menace par son nom.
pub fn menace(nom: &str) -> Option<&'static Menace> {
    MENACES.iter().find(|m| m.nom == nom)
}

/// Un texte comme l'écrit `repr` de Python : entre apostrophes, ou entre guillemets s'il contient une apostrophe.
fn repr(texte: &str) -> String {
    let guillemet = if texte.contains('\'') && !texte.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut sortie = String::from(guillemet);
    for c in texte.chars() {
        match c {
            '\\' => sortie.push_str("\\\\"),
            '\n' => sortie.push_str("\\n"),
            '\r' => sortie.push_str("\\r"),
            '\t' => sortie.push_str("\\t"),
            c if c == guillemet => {
                sortie.push('\\');
                sortie.push(c);
            }
            c => sortie.push(c),
        }
    }
    sortie.push(guillemet);
    sortie
}

/// Une liste de textes comme l'écrit Python : `['a', 'b']`.
fn repr_liste<'a>(textes: impl IntoIterator<Item = &'a str>) -> String {
    let morceaux: Vec<String> = textes.into_iter().map(repr).collect();
    format!("[{}]", morceaux.join(", "))
}

/// Les rôles du genre, par leur nom ; ceux du jeu générique sinon.
pub fn roles(genre: &str) -> Result<IndexMap<&'static str, &'static Role>, PnjImpossible> {
    let liste = table(&bibliotheque()?.roles, genre)?;
    Ok(liste.iter().map(|r| (r.nom.as_str(), r)).collect())
}

/// Allume les PNJ tirés par le moteur dans l'état du monde (sous `etat["pnj"]`, dans [`Monde::autres`]).
pub fn installer(etat: &mut Monde, genre: &str) {
    etat.autres
        .insert("pnj".into(), json!({"genre": genre, "elite": null}));
}

/// Vrai si la campagne tire ses PNJ (elle a `etat["pnj"]`).
pub fn actifs(etat: Option<&Monde>) -> bool {
    etat.is_some_and(|e| e.autres.contains_key("pnj"))
}

/// Le genre des PNJ de la campagne (`etat["pnj"]["genre"]`).
fn genre(etat: &Monde) -> Result<&str, PnjImpossible> {
    etat.autres
        .get("pnj")
        .and_then(|p| p.get("genre"))
        .and_then(Value::as_str)
        .ok_or_else(|| {
            PnjImpossible("Cette campagne ne tire pas ses PNJ (pas de genre des PNJ).".to_string())
        })
}

/// Les noms des rôles de la campagne.
pub fn noms_des_roles(etat: &Monde) -> Result<Vec<String>, PnjImpossible> {
    Ok(roles(genre(etat)?)?.keys().map(|n| n.to_string()).collect())
}

/// La menace la plus haute permise : d'après la mission la plus dangereuse en cours, sinon forte.
pub fn plafond(dangers: &[&str]) -> &'static str {
    let mut haut: Option<&'static str> = None;
    for danger in dangers {
        let permis = PLAFONDS
            .iter()
            .find(|(d, _)| d == danger)
            .map_or(ELITE, |(_, m)| *m);
        // Le premier des plus hauts, comme `max` de Python.
        if haut.is_none_or(|h| rang(permis) > rang(h)) {
            haut = Some(permis);
        }
    }
    haut.unwrap_or(HORS_MISSION)
}

/// Refuse un rôle inconnu, une menace que le rôle ne permet pas, ou plus haute que le plafond.
pub fn verifier(etat: &Monde, role: &str, menace: &str, dangers: &[&str]) -> Result<(), PnjImpossible> {
    let connus = roles(genre(etat)?)?;
    let Some(r) = connus.get(role) else {
        return Err(PnjImpossible(format!(
            "Le rôle « {role} » n'existe pas. Rôles : {}.",
            repr_liste(connus.keys().copied())
        )));
    };
    let Some(place) = rang(menace) else {
        return Err(PnjImpossible(format!(
            "La menace vaut {}, mais doit être l'une de ces valeurs : {}.",
            repr(menace),
            repr_liste(MENACES.iter().map(|m| m.nom))
        )));
    };
    let borne = |m: &str| {
        rang(m).ok_or_else(|| PnjImpossible(format!("Le rôle « {role} » a une menace inconnue : « {m} ».")))
    };
    if let Some(max) = &r.max
        && place > borne(max)?
    {
        return Err(PnjImpossible(format!("Un {role} est de menace {max} au plus.")));
    }
    if let Some(min) = &r.min
        && place < borne(min)?
    {
        return Err(PnjImpossible(format!("Un {role} est de menace {min} au moins.")));
    }
    let haut = plafond(dangers);
    if rang(haut).is_some_and(|h| place > h) {
        let raison = if dangers.is_empty() {
            "hors mission"
        } else {
            "pour une mission de ce danger"
        };
        return Err(PnjImpossible(format!("Menace {haut} au plus, {raison}.")));
    }
    Ok(())
}

fn somme(des: &mut Des, (base, nombre, faces): (i32, u32, u32)) -> i32 {
    // Un dé du jeu a au plus 100 faces : son résultat tient dans un i32.
    base + (0..nombre).map(|_| des.lancer(faces) as i32).sum::<i32>()
}

/// Un élément de la liste, tiré par un dé d'autant de faces qu'elle a d'éléments ; aucun si elle est vide.
fn choisir<'a, T>(des: &mut Des, liste: &'a [T]) -> Option<&'a T> {
    let faces = u32::try_from(liste.len()).ok().filter(|&n| n > 0)?;
    let tire = usize::try_from(des.lancer(faces)).ok()?;
    liste.get(tire.checked_sub(1)?)
}

/// Les armes ordinaires de l'armurerie pour une classe : ni marque, ni arme de zone, montée ou à usage unique.
pub fn armes_de_classe<'a>(armes: &'a [Arme], classe: &str) -> Vec<&'a Arme> {
    let present = |texte: &Option<String>| texte.as_deref().is_some_and(|t| !t.is_empty());
    let ordinaires = armes.iter().filter(|a| {
        !(a.montee || a.usage_unique || present(&a.zone) || present(&a.fabricant) || a.categorie == "drones")
    });
    if classe == MELEE {
        return ordinaires.filter(|a| a.competence == CORPS_A_CORPS).collect();
    }
    let tir =
        ordinaires.filter(|a| a.competence == ARMES_A_DISTANCE && !a.proprietes.contains(&Propriete::Lancer));
    if classe == POING {
        return tir
            .filter(|a| a.portee == Portee::Courte && !a.proprietes.contains(&Propriete::DeuxMains))
            .collect();
    }
    tir.filter(|a| a.proprietes.contains(&Propriete::DeuxMains) && a.categorie != "armes lourdes")
        .collect()
}

fn armure<'a>(
    des: &mut Des,
    armures: &'a [Armure],
    classe: &str,
    menace: &str,
) -> Result<Option<&'a Armure>, PnjImpossible> {
    let visees = ARMURES
        .iter()
        .find(|(c, _)| *c == classe)
        .map(|(_, v)| v)
        .ok_or_else(|| PnjImpossible(format!("Classe d'armure inconnue : « {classe} ».")))?;
    let mut vise = rang(menace).and_then(|i| visees.get(i)).copied().unwrap_or(0);
    while vise > 0 {
        let possibles: Vec<&Armure> = armures
            .iter()
            .filter(|a| a.protection == vise && a.fabricant.as_deref().is_none_or(str::is_empty))
            .collect();
        if !possibles.is_empty() {
            return Ok(choisir(des, &possibles).copied());
        }
        vise -= 1;
    }
    Ok(None)
}

/// Un caractère et un signe physique, dans cet ordre de dés.
pub fn traits(genre: &str, des: &mut Des) -> Result<(String, String), PnjImpossible> {
    let b = bibliotheque()?;
    let vide = |quoi: &str| PnjImpossible(format!("La bibliothèque des rôles n'a aucun {quoi}."));
    let caractere = choisir(des, &b.caracteres).ok_or_else(|| vide("caractère"))?;
    let signe = choisir(des, table(&b.signes, genre)?).ok_or_else(|| vide("signe"))?;
    Ok((caractere.clone(), signe.clone()))
}

/// Tire le profil d'un PNJ. Ordre des dés : combat, points de vie, Dextérité (2d10), [classe d'arme, arme],
/// [armure], caractère, signe.
pub fn tirer(
    etat: &Monde,
    des: &mut Des,
    armurerie: Armurerie<'_>,
    role: &str,
    menace: &str,
    dangers: &[&str],
) -> Result<Profil, PnjImpossible> {
    verifier(etat, role, menace, dangers)?;
    let genre = genre(etat)?;
    let inconnu = || PnjImpossible(format!("Le rôle « {role} » n'existe pas."));
    let r = *roles(genre)?.get(role).ok_or_else(inconnu)?;
    let m = self::menace(menace).ok_or_else(inconnu)?;
    let combat = somme(des, m.combat);
    let pv = m.pv.0 + des.lancer(m.pv.1) as i32;
    let dexterite = somme(des, DEXTERITE);
    let classes: Vec<&String> = r
        .armes
        .iter()
        .filter(|c| !armes_de_classe(armurerie.armes, c).is_empty())
        .collect();
    let mut arme = None;
    if let Some(classe) = choisir(des, &classes) {
        arme = choisir(des, &armes_de_classe(armurerie.armes, classe)).map(|a| a.nom.clone());
    }
    let armure = armure(des, armurerie.armures, &r.armure, menace)?.map(|a| a.nom.clone());
    let (caractere, signe) = traits(genre, des)?;
    Ok(Profil {
        combat,
        pv,
        dexterite,
        niveau: m.niveau,
        competences: r.competences.iter().map(|c| (c.clone(), m.niveau)).collect(),
        arme,
        armure,
        caractere,
        signe,
    })
}

/// Ce qui cloche dans la bibliothèque des rôles. `competences` : les compétences permises, si on les connaît.
pub fn verifier_tables(competences: Option<&BTreeSet<String>>) -> Vec<String> {
    let b = match bibliotheque() {
        Ok(b) => b,
        Err(e) => return vec![e.0],
    };
    let mut fautes = Vec::new();
    for (genre, liste) in &b.roles {
        let noms: BTreeSet<&str> = liste.iter().map(|r| r.nom.as_str()).collect();
        if liste.len() != ROLES_PAR_GENRE || noms.len() != ROLES_PAR_GENRE {
            fautes.push(format!(
                "rôles / {genre} : {ROLES_PAR_GENRE} rôles différents attendus"
            ));
        }
        for r in liste {
            let ou = format!("{genre} / {}", r.nom);
            let siennes: BTreeSet<&str> = r.competences.iter().map(String::as_str).collect();
            if siennes.len() != 3 {
                fautes.push(format!("{ou} : trois compétences différentes attendues"));
            }
            if let Some(permises) = competences {
                let inconnues: Vec<&str> = siennes
                    .iter()
                    .copied()
                    .filter(|c| !permises.contains(*c))
                    .collect();
                if !inconnues.is_empty() {
                    fautes.push(format!("{ou} : compétences inconnues {}", repr_liste(inconnues)));
                }
            }
            let armes_connues = r.armes.iter().all(|a| CLASSES_D_ARMES.contains(&a.as_str()));
            if !armes_connues || !ARMURES.iter().any(|(c, _)| *c == r.armure) {
                fautes.push(format!("{ou} : classe d'arme ou d'armure inconnue"));
            }
            let bornes = [
                r.min.as_deref().unwrap_or(FAIBLE),
                r.max.as_deref().unwrap_or(ELITE),
            ];
            if bornes.iter().any(|m| rang(m).is_none()) {
                fautes.push(format!("{ou} : menace inconnue"));
            }
        }
    }
    let signes = b.signes.iter().map(|(g, s)| (format!("signes / {g}"), s));
    for (nom, liste) in std::iter::once(("caractères".to_string(), &b.caracteres)).chain(signes) {
        let differentes: BTreeSet<&String> = liste.iter().collect();
        if liste.len() != TRAITS || differentes.len() != TRAITS {
            fautes.push(format!(
                "{nom} : {TRAITS} entrées différentes attendues, {} trouvées",
                differentes.len()
            ));
        }
    }
    fautes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::noms::{
        self,
        essais::{imposes as imposes_puis_des_1, petit},
    };
    use crate::personnage::noms_du_socle;

    /// L'armurerie de l'univers étalon Cyberpunk (ses armes et ses armures, comme les lit la 0.3).
    fn cyberpunk() -> (Vec<Arme>, Vec<Armure>) {
        let u: Value = ressources::lire_univers("cyberpunk.json").unwrap();
        let armes = u["armes"].as_array().unwrap();
        let armures = u["armures"].as_array().unwrap();
        (
            armes.iter().map(|a| Arme::depuis_json(a).unwrap()).collect(),
            armures.iter().map(|a| Armure::depuis_json(a).unwrap()).collect(),
        )
    }

    /// Le petit monde des tests, avec ses noms et ses PNJ (`monde()` de `tests\test_pnj.py`).
    fn monde(genre: &str) -> Monde {
        let mut etat = petit();
        noms::installer(&mut etat, genre, "Osaka");
        installer(&mut etat, genre);
        etat
    }

    /// Les valeurs données d'abord, puis des 1, pour `lancers` dés en tout (`Imposes` de la 0.3).
    fn imposes(valeurs: &[u32], lancers: usize) -> Des {
        let mut toutes = valeurs.to_vec();
        toutes.resize(lancers.max(valeurs.len()), 1);
        Des::truques(&toutes)
    }

    fn tirer_cyberpunk(
        des: &mut Des,
        role: &str,
        menace: &str,
        dangers: &[&str],
    ) -> Result<Profil, PnjImpossible> {
        let (armes, armures) = cyberpunk();
        let armurerie = Armurerie {
            armes: &armes,
            armures: &armures,
        };
        tirer(&monde("Cyberpunk"), des, armurerie, role, menace, dangers)
    }

    #[test]
    fn la_bibliotheque_est_complete() {
        assert_eq!(verifier_tables(None), Vec::<String>::new());
        // (La 0.3 vérifie aussi les rôles du Cyberpunk contre les compétences de Kaito : il faut l'univers.)
        let socle: BTreeSet<String> = noms_du_socle().map(String::from).collect();
        let generiques: BTreeSet<&str> = roles("Western")
            .unwrap()
            .values()
            .flat_map(|r| r.competences.iter().map(String::as_str))
            .collect();
        assert!(generiques.iter().all(|c| socle.contains(*c))); // les rôles génériques valent dans tous les genres
    }

    #[test]
    fn les_roles_viennent_du_genre_sinon_du_generique() {
        let cyberpunk = roles("Cyberpunk").unwrap();
        assert_eq!(
            cyberpunk.keys().take(3).copied().collect::<Vec<_>>(),
            ["passant", "commerçant", "voyou"]
        );
        let fantasy = roles("Fantasy").unwrap();
        assert!(fantasy.contains_key("homme de loi") && !fantasy.contains_key("policier"));
        assert!(actifs(Some(&monde("Cyberpunk"))) && !actifs(Some(&petit())) && !actifs(None));
    }

    #[test]
    fn la_menace_donne_les_chiffres() {
        for (menace, des, combat, pv) in [
            (FAIBLE, [1, 1, 1], 22, 7),
            (FAIBLE, [10, 10, 6], 40, 12),
            (MOYENNE, [1, 1, 1], 42, 11),
            (MOYENNE, [10, 10, 6], 60, 16),
            (FORTE, [1, 1, 1], 57, 15),
            (FORTE, [10, 10, 8], 75, 22),
        ] {
            // combat ×2, pv, dextérité ×2, classe d'arme, arme, caractère, signe
            let mut des = imposes(&des, 9);
            let p = tirer_cyberpunk(&mut des, "voyou", menace, &["exceptionnelle"]).unwrap();
            assert_eq!((p.combat, p.pv), (combat, pv), "{menace}");
            assert_eq!(des.restantes(), 0);
        }
    }

    #[test]
    fn l_elite_ne_lance_qu_un_de_de_combat() {
        // combat, pv, dextérité ×2, classe d'arme, arme, armure, caractère, signe
        let mut des = imposes(&[1, 1], 9);
        assert_eq!(
            tirer_cyberpunk(&mut des, "tueur", ELITE, &["dangereuse"])
                .unwrap()
                .combat,
            76
        );
        let mut des = imposes(&[10, 10], 9);
        let haut = tirer_cyberpunk(&mut des, "tueur", ELITE, &["dangereuse"]).unwrap();
        assert_eq!((haut.combat, haut.pv), (85, 30));
        assert_eq!(des.restantes(), 0);
    }

    #[test]
    fn le_role_donne_trois_competences_au_niveau_de_la_menace() {
        let mut des = imposes(&[], 7);
        let p = tirer_cyberpunk(&mut des, "technicien", MOYENNE, &[]).unwrap();
        let attendu: IndexMap<String, i32> = [("Technologie", 55), ("Artisanat", 55), ("Sécurité", 55)]
            .map(|(c, n)| (c.to_string(), n))
            .into_iter()
            .collect();
        assert_eq!(p.competences, attendu);
        assert_eq!((p.dexterite, p.arme, p.armure), (42, None, None));
        assert_eq!(p.caractere, "méfiant");
        assert_eq!(p.signe, "un œil cybernétique qui ne cligne pas");
        assert_eq!(des.restantes(), 0);
    }

    #[test]
    fn l_equipement_vient_de_l_armurerie() {
        let (armes, armures) = cyberpunk();
        // combat ×2, pv, dextérité ×2, puis la classe d'arme, l'arme, l'armure
        let mut des = imposes(&[1, 1, 1, 1, 1, 1, 2, 1], 10);
        let soldat = tirer_cyberpunk(&mut des, "soldat de corpo", MOYENNE, &["risquée"]).unwrap();
        assert_eq!(
            soldat.arme.as_deref(),
            Some(armes_de_classe(&armes, LONGUE)[1].nom.as_str())
        );
        let nom = soldat.armure.unwrap();
        assert_eq!(armures.iter().find(|a| a.nom == nom).unwrap().protection, 3);
        assert_eq!(des.restantes(), 0);
        let mut des = imposes(&[1, 1, 1, 1, 1, 2, 1], 9);
        let voyou = tirer_cyberpunk(&mut des, "voyou", FAIBLE, &[]).unwrap();
        assert_eq!(
            voyou.arme.as_deref(),
            Some(armes_de_classe(&armes, POING)[0].nom.as_str())
        );
        assert_eq!(voyou.armure, None);
        assert_eq!(des.restantes(), 0);
    }

    #[test]
    fn les_armes_tirees_sont_ordinaires() {
        let (armes, _) = cyberpunk();
        let noms = |classe| -> BTreeSet<String> {
            armes_de_classe(&armes, classe)
                .iter()
                .map(|a| a.nom.clone())
                .collect()
        };
        for classe in CLASSES_D_ARMES {
            let tirees = armes_de_classe(&armes, classe);
            assert!(!tirees.is_empty());
            assert!(
                !tirees
                    .iter()
                    .any(|a| a.fabricant.is_some() || a.zone.is_some() || a.montee || a.usage_unique)
            );
        }
        assert!(noms(POING).contains("Pistolet léger") && noms(POING).contains("Pistolet lourd"));
        assert!(noms(LONGUE).contains("Fusil d'assaut"));
        assert!(!noms(LONGUE).contains("Mitrailleuse légère"));
        assert!(noms(MELEE).contains("Katana"));
    }

    /// Les listes exactes de la 0.3, dans son ordre (relevées avec le Python de la 0.3).
    #[test]
    fn les_armes_de_classe_sont_celles_de_python() {
        let (armes, _) = cyberpunk();
        let noms = |classe| -> Vec<&str> {
            armes_de_classe(&armes, classe)
                .iter()
                .map(|a| a.nom.as_str())
                .collect()
        };
        assert_eq!(
            noms(MELEE),
            [
                "Poing américain",
                "Couteau",
                "Tantō",
                "Matraque télescopique",
                "Tonfa",
                "Batte de baseball",
                "Matraque électrique",
                "Hachette",
                "Machette",
                "Wakizashi",
                "Katana",
                "Nodachi",
                "Marteau lourd",
                "Naginata électrique",
                "Tronçonneuse",
                "Couteau en céramique",
                "Katana monomoléculaire",
            ]
        );
        assert_eq!(
            noms(POING),
            [
                "Pistolet compact",
                "Pistolet léger",
                "Pistolet silencieux",
                "Mitraillette compacte",
                "Pistolet intelligent",
                "Pistolet-mitrailleur",
                "Pistolet lourd",
                "Revolver lourd",
            ]
        );
        assert_eq!(
            noms(LONGUE),
            [
                "Arbalète à poulies",
                "Carabine",
                "Fusil à pompe",
                "Fusil à pompe automatique",
                "Fusil d'assaut",
                "Fusil de précision",
                "Fusil à rail",
            ]
        );
    }

    #[test]
    fn ce_que_les_regles_refusent() {
        for (role, menace, dangers, morceau) in [
            ("passant", MOYENNE, &[][..], "faible au plus"),
            ("chef", MOYENNE, &[], "forte au moins"),
            ("voyou", ELITE, &[], "hors mission"),
            ("voyou", FORTE, &["simple"], "pour une mission de ce danger"),
            ("voyou", ELITE, &["risquée"], "forte au plus"),
            ("sorcier", FAIBLE, &[], "n'existe pas"),
        ] {
            let mut des = Des::truques(&[]);
            let erreur = tirer_cyberpunk(&mut des, role, menace, dangers).unwrap_err();
            assert!(erreur.0.contains(morceau), "{role} {menace} : {erreur}");
        }
    }

    /// Les messages entiers, mot pour mot ceux de la 0.3 (relevés avec le Python de la 0.3).
    #[test]
    fn les_refus_disent_les_memes_mots_que_python() {
        let etat = monde("Cyberpunk");
        let message = |role, menace, dangers: &[&str]| verifier(&etat, role, menace, dangers).unwrap_err().0;
        assert_eq!(
            message("sorcier", FAIBLE, &[]),
            "Le rôle « sorcier » n'existe pas. Rôles : ['passant', 'commerçant', 'voyou', 'garde', 'policier', \
             'soldat de corpo', 'tueur', 'technicien', 'médecin de rue', 'fixer', 'cadre', 'chef']."
        );
        assert_eq!(
            message("voyou", "terrible", &[]),
            "La menace vaut 'terrible', mais doit être l'une de ces valeurs : ['faible', 'moyenne', 'forte', \
             'élite']."
        );
        assert_eq!(
            message("passant", MOYENNE, &[]),
            "Un passant est de menace faible au plus."
        );
        assert_eq!(
            message("chef", MOYENNE, &[]),
            "Un chef est de menace forte au moins."
        );
        assert_eq!(
            message("voyou", ELITE, &[]),
            "Menace forte au plus, hors mission."
        );
        assert_eq!(
            message("voyou", FORTE, &["simple"]),
            "Menace moyenne au plus, pour une mission de ce danger."
        );
        assert_eq!(repr("l'arme"), "\"l'arme\"");
    }

    /// Ce que les lieux et les rencontres lisent des PNJ : l'ordre des menaces, les bornes d'un rôle, les traits.
    #[test]
    fn l_ordre_des_menaces_les_bornes_des_roles_et_les_traits_se_lisent() {
        assert_eq!(ORDRE, MENACES.map(|m| m.nom));
        assert_eq!(rang(FAIBLE), Some(0));
        assert_eq!(rang(ELITE), Some(3));
        assert_eq!(rang("terrible"), None);
        let chef = *roles("Cyberpunk").unwrap().get("chef").unwrap();
        assert_eq!(chef.min.as_deref(), Some(FORTE));
        let mut des = imposes_puis_des_1(&[]);
        let (caractere, signe) = traits("Cyberpunk", &mut des).unwrap();
        assert_eq!(caractere, "méfiant");
        assert_eq!(signe, "un œil cybernétique qui ne cligne pas");
    }

    #[test]
    fn le_plafond_suit_la_mission_la_plus_dangereuse() {
        assert_eq!(plafond(&[]), FORTE);
        assert_eq!(plafond(&["un service"]), MOYENNE);
        assert_eq!(plafond(&["simple"]), MOYENNE);
        assert_eq!(plafond(&["risquée"]), FORTE);
        assert_eq!(plafond(&["simple", "dangereuse"]), ELITE);
    }

    #[test]
    fn installer_ecrit_le_meme_json_que_python() {
        assert_eq!(
            monde("Cyberpunk").autres["pnj"].to_string(),
            r#"{"genre":"Cyberpunk","elite":null}"#
        );
        assert_eq!(noms_des_roles(&monde("Fantasy")).unwrap().len(), ROLES_PAR_GENRE);
    }

    /// Avec les mêmes dés au hasard (même graine), le même PNJ que la 0.3, au caractère près, et le même JSON
    /// (relevé avec le Python de la 0.3).
    #[test]
    fn avec_la_meme_graine_le_meme_pnj_que_python() {
        let (armes, armures) = cyberpunk();
        let armurerie = Armurerie {
            armes: &armes,
            armures: &armures,
        };
        // genre, graine, rôle, menace, dangers, profil en JSON
        type Cas = (
            &'static str,
            i128,
            &'static str,
            &'static str,
            &'static [&'static str],
            &'static str,
        );
        let cas: [Cas; 12] = [
            (
                "Cyberpunk",
                1,
                "voyou",
                MOYENNE,
                &[],
                r#"{"combat":53,"pv":11,"dexterite":47,"niveau":55,"competences":{"Intimidation":55,"Discrétion":55,"Escamotage":55},"arme":"Revolver lourd","armure":null,"caractere":"ambitieux","signe":"une prothèse de jambe qui siffle"}"#,
            ),
            (
                "Cyberpunk",
                2,
                "soldat de corpo",
                FORTE,
                &[],
                r#"{"combat":58,"pv":16,"dexterite":49,"niveau":70,"competences":{"Athlétisme":70,"Perception":70,"Commandement":70},"arme":"Fusil à pompe","armure":"Gilet balistique","caractere":"têtu","signe":"des tatouages lumineux sur le cou"}"#,
            ),
            (
                "Cyberpunk",
                3,
                "tueur",
                ELITE,
                &["dangereuse"],
                r#"{"combat":79,"pv":30,"dexterite":52,"niveau":80,"competences":{"Discrétion":80,"Perception":80,"Athlétisme":80},"arme":"Couteau en céramique","armure":"Gilet pare-balles léger","caractere":"têtu","signe":"un œil cybernétique qui ne cligne pas"}"#,
            ),
            (
                "Cyberpunk",
                4,
                "chef",
                FORTE,
                &["risquée"],
                r#"{"combat":64,"pv":16,"dexterite":55,"niveau":70,"competences":{"Commandement":70,"Intimidation":70,"Perspicacité":70},"arme":"Pistolet léger","armure":"Gilet pare-balles léger","caractere":"bavard","signe":"une peau trop lisse, refaite"}"#,
            ),
            (
                "Cyberpunk",
                5,
                "garde",
                FAIBLE,
                &["simple"],
                r#"{"combat":35,"pv":12,"dexterite":55,"niveau":40,"competences":{"Perception":40,"Intimidation":40,"Sécurité":40},"arme":"Revolver lourd","armure":"Veste renforcée","caractere":"nerveux","signe":"une veste couverte d'écussons de gang"}"#,
            ),
            (
                "Cyberpunk",
                6,
                "passant",
                FAIBLE,
                &[],
                r#"{"combat":32,"pv":10,"dexterite":46,"niveau":40,"competences":{"Perception":40,"Athlétisme":40,"Persuasion":40},"arme":null,"armure":null,"caractere":"méfiant","signe":"un masque filtrant pendu au cou"}"#,
            ),
            (
                "Fantasy",
                1,
                "voyou",
                MOYENNE,
                &[],
                r#"{"combat":53,"pv":11,"dexterite":47,"niveau":55,"competences":{"Intimidation":55,"Discrétion":55,"Escamotage":55},"arme":"Tronçonneuse","armure":null,"caractere":"ambitieux","signe":"un accent d'ailleurs"}"#,
            ),
            (
                "Fantasy",
                3,
                "tueur",
                ELITE,
                &["dangereuse"],
                r#"{"combat":79,"pv":30,"dexterite":52,"niveau":80,"competences":{"Discrétion":80,"Perception":80,"Athlétisme":80},"arme":"Revolver lourd","armure":"Gilet pare-balles léger","caractere":"têtu","signe":"une cicatrice en travers du sourcil"}"#,
            ),
            (
                "Fantasy",
                4,
                "chef",
                FORTE,
                &["risquée"],
                r#"{"combat":64,"pv":16,"dexterite":55,"niveau":70,"competences":{"Commandement":70,"Intimidation":70,"Perspicacité":70},"arme":"Tantō","armure":"Gilet pare-balles léger","caractere":"bavard","signe":"une voix très douce"}"#,
            ),
            (
                "Fantasy",
                5,
                "garde",
                FAIBLE,
                &["simple"],
                r#"{"combat":35,"pv":12,"dexterite":55,"niveau":40,"competences":{"Perception":40,"Intimidation":40,"Athlétisme":40},"arme":"Tronçonneuse","armure":"Veste renforcée","caractere":"nerveux","signe":"des ongles rongés"}"#,
            ),
            (
                "Fantasy",
                7,
                "soldat",
                FORTE,
                &[],
                r#"{"combat":64,"pv":21,"dexterite":43,"niveau":70,"competences":{"Athlétisme":70,"Perception":70,"Commandement":70},"arme":"Nodachi","armure":"Gilet balistique","caractere":"rieur","signe":"des épaules voûtées"}"#,
            ),
            (
                "Fantasy",
                8,
                "homme de loi",
                MOYENNE,
                &[],
                r#"{"combat":50,"pv":14,"dexterite":47,"niveau":55,"competences":{"Investigation":55,"Perception":55,"Intimidation":55},"arme":"Tantō","armure":"Veste renforcée","caractere":"colérique","signe":"un débit de mitraille"}"#,
            ),
        ];
        for (genre, graine, role, menace, dangers, attendu) in cas {
            let mut des = Des::avec_graine(graine);
            let profil = tirer(&monde(genre), &mut des, armurerie, role, menace, dangers).unwrap();
            assert_eq!(
                serde_json::to_string(&profil).unwrap(),
                attendu,
                "{genre} {graine}"
            );
        }
        let traits_de = |genre, graine| traits(genre, &mut Des::avec_graine(graine)).unwrap();
        assert_eq!(
            traits_de("Fantasy", 9),
            (
                "fatigué de tout".to_string(),
                "une manie de tout compter".to_string()
            )
        );
        assert_eq!(
            traits_de("Cyberpunk", 9),
            (
                "fatigué de tout".to_string(),
                "un regard qui lit ton prix".to_string()
            )
        );
    }
}
