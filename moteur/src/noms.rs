//! Les noms des PNJ (REGLES.md 15.1) : le code les tire, le MJ ne les invente plus.
//!
//! Chaque genre a ses origines ; chaque origine a 20 prénoms d'homme, 20 de femme et 20 noms de famille. L'origine
//! du cadre sort une fois sur deux. Un nom tiré ne ressort plus de la campagne : il est rangé dans l'état du
//! monde, sous `etat["noms"]` (dans [`Monde::autres`]). Une campagne sans cette clé garde l'ancien fonctionnement.
//!
//! Le module garde aussi les petits outils communs aux tirages du monde (noms, météo, lieux, rencontres) : lire et
//! ranger leur clé dans l'état du monde, écrire une valeur comme `repr` de Python.

use std::collections::{BTreeSet, HashSet};
use std::sync::OnceLock;

use indexmap::IndexMap;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::des::Des;
use crate::monde::{Monde, choisir};
use crate::ressources;

pub const HOMME: &str = "homme";
pub const FEMME: &str = "femme";
pub const SEXES: [&str; 2] = [HOMME, FEMME];
/// Prénoms d'homme, prénoms de femme, noms de famille, par origine.
pub const PAR_LISTE: usize = 20;
/// Les surnoms, par genre.
pub const SURNOMS: usize = 40;
/// Sur 1d10, les faces qui donnent l'origine du cadre.
pub const FACES_DU_CADRE: u32 = 5;
/// Un membre de gang porte un surnom 1 fois sur 3.
pub const CHANCE_SURNOM: u32 = 3;
/// La longueur d'un nom dans la mémoire de la campagne.
pub const LONGUEUR_MAX: usize = 40;
pub const ESSAIS: usize = 20;

/// Le nom demandé ne peut pas être tiré : le message est renvoyé tel quel au MJ.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct NomImpossible(pub String);

/// Les noms d'une origine.
#[derive(Debug, Clone, Default, Deserialize)]
struct Origine {
    #[serde(default)]
    indices: Vec<String>,
    m: Vec<String>,
    f: Vec<String>,
    famille: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
struct Bibliotheque {
    origines: IndexMap<String, Origine>,
    surnoms: IndexMap<String, Vec<String>>,
    genres: IndexMap<String, Vec<String>>,
    generique: Vec<String>,
}

fn charge() -> &'static Result<Bibliotheque, String> {
    static B: OnceLock<Result<Bibliotheque, String>> = OnceLock::new();
    B.get_or_init(|| ressources::lire_bibliotheque("noms.json").map_err(|e| e.to_string()))
}

fn bibliotheque() -> &'static Bibliotheque {
    static VIDE: OnceLock<Bibliotheque> = OnceLock::new();
    charge()
        .as_ref()
        .unwrap_or_else(|_| VIDE.get_or_init(Bibliotheque::default))
}

/// Les tables de noms d'une campagne, rangées sous `etat["noms"]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Noms {
    pub genre: String,
    /// L'origine du cadre d'abord, puis les autres du genre.
    pub origines: Vec<String>,
    /// Les noms qui ont déjà servi (ou sont réservés).
    pub pris: Vec<String>,
    pub surnoms: Vec<String>,
}

// --- Les outils communs aux tirages du monde -------------------------------------------------------------------

/// Lit la clé d'un module dans l'état du monde (parmi ses [`Monde::autres`]), dans le type voulu ; `None` si elle
/// manque ou ne s'y lit pas.
pub(crate) fn lire_cle<T: DeserializeOwned>(etat: &Monde, cle: &str) -> Option<T> {
    T::deserialize(etat.autres.get(cle)?).ok()
}

/// Range la valeur d'un module sous sa clé dans l'état du monde (à sa place si la clé existait déjà).
pub(crate) fn ecrire_cle<T: Serialize>(etat: &mut Monde, cle: &str, valeur: &T) {
    if let Ok(valeur) = serde_json::to_value(valeur) {
        etat.autres.insert(cle.to_string(), valeur);
    }
}

/// Un texte écrit comme le fait `repr` de Python : `'Bob'`, ou `"bar Pluie d'or"` s'il contient une apostrophe.
pub(crate) fn repr_texte(texte: &str) -> String {
    let guillemet = if texte.contains('\'') && !texte.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut sortie = String::with_capacity(texte.len() + 2);
    sortie.push(guillemet);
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
            c if c.is_control() && u32::from(c) < 0x100 => {
                sortie.push_str(&format!("\\x{:02x}", u32::from(c)))
            }
            c => sortie.push(c),
        }
    }
    sortie.push(guillemet);
    sortie
}

/// Une liste de textes écrite comme le fait `repr` de Python : `['homme', 'femme']`.
pub(crate) fn repr_liste<S: AsRef<str>>(liste: &[S]) -> String {
    let morceaux: Vec<String> = liste.iter().map(|t| repr_texte(t.as_ref())).collect();
    format!("[{}]", morceaux.join(", "))
}

// --- Les tables -------------------------------------------------------------------------------------------------

/// Les origines des noms du genre ; celles du jeu générique sinon.
pub fn origines(genre: &str) -> Vec<String> {
    let b = bibliotheque();
    b.genres.get(genre).unwrap_or(&b.generique).clone()
}

/// Les surnoms du genre ; ceux du jeu générique sinon.
pub fn surnoms(genre: &str) -> &'static [String] {
    let b = &bibliotheque().surnoms;
    b.get(genre)
        .or_else(|| b.get("generique"))
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// L'origine que le cadre désigne (« Osaka sous la pluie acide » : japonaise) ; sinon la première du genre.
pub fn origine_du_cadre(genre: &str, cadre: &str) -> String {
    let texte = cadre.to_lowercase();
    for (origine, table) in &bibliotheque().origines {
        if table.indices.iter().any(|indice| texte.contains(indice.as_str())) {
            return origine.clone();
        }
    }
    origines(genre).into_iter().next().unwrap_or_default()
}

// --- L'état de la campagne --------------------------------------------------------------------------------------

/// Les tables de noms de la campagne, si elle en a.
pub fn lire(etat: &Monde) -> Option<Noms> {
    lire_cle(etat, "noms")
}

/// Range les tables de noms dans l'état de la campagne.
pub fn ecrire(etat: &mut Monde, noms: &Noms) {
    ecrire_cle(etat, "noms", noms);
}

/// Donne à une campagne ses tables de noms : l'origine du cadre d'abord, puis les autres du genre. Les chefs des
/// factions sont réservés.
pub fn installer(etat: &mut Monde, genre: &str, cadre: &str) {
    let principale = origine_du_cadre(genre, cadre);
    let mut liste = vec![principale.clone()];
    liste.extend(origines(genre).into_iter().filter(|o| *o != principale));
    let chefs: BTreeSet<String> = etat
        .factions
        .values()
        .map(|f| f.chef.clone())
        .filter(|chef| !chef.is_empty())
        .collect();
    let noms = Noms {
        genre: genre.to_string(),
        origines: liste,
        pris: chefs.into_iter().collect(),
        surnoms: Vec::new(),
    };
    ecrire(etat, &noms);
}

/// Vrai si la campagne tire les noms de ses PNJ.
pub fn actifs(etat: Option<&Monde>) -> bool {
    etat.is_some_and(|e| e.autres.contains_key("noms"))
}

/// Un nom donné ailleurs (par l'amorce, par la carte) ne sera pas tiré une seconde fois.
pub fn reserver(etat: &mut Monde, nom: &str) {
    if let Some(mut n) = lire(etat)
        && !n.pris.iter().any(|p| p == nom)
    {
        n.pris.push(nom.to_string());
        ecrire(etat, &n);
    }
}

/// Tire un nom qui n'a jamais servi dans la campagne. Ordre des dés : [origine d10], prénom, nom de famille
/// (retirés tant que le nom est pris), puis pour un membre de gang : surnom d3, [lequel].
pub fn tirer(
    etat: &mut Monde,
    des: &mut Des,
    sexe: &str,
    origine: Option<&str>,
    gang: bool,
) -> Result<String, NomImpossible> {
    let mut n =
        lire(etat).ok_or_else(|| NomImpossible("Cette campagne n'a pas de tables de noms.".to_string()))?;
    if !SEXES.contains(&sexe) {
        return Err(NomImpossible(format!(
            "Le sexe vaut {}, mais doit être l'une de ces valeurs : {}.",
            repr_texte(sexe),
            repr_liste(&SEXES)
        )));
    }
    let origine = match origine {
        None => {
            let jet = des.lancer(10);
            let autres = n.origines.get(1..).unwrap_or_default();
            let choisie = if jet <= FACES_DU_CADRE || autres.is_empty() {
                n.origines.first()
            } else {
                autres.get((jet - FACES_DU_CADRE - 1) as usize % autres.len())
            };
            choisie
                .cloned()
                .ok_or_else(|| NomImpossible("Cette campagne n'a aucune origine de noms.".to_string()))?
        }
        Some(o) if n.origines.iter().any(|c| c == o) => o.to_string(),
        Some(o) => {
            return Err(NomImpossible(format!(
                "L'origine « {o} » n'existe pas dans cette campagne. Origines : {}.",
                repr_liste(&n.origines)
            )));
        }
    };
    let table = bibliotheque().origines.get(&origine).ok_or_else(|| {
        NomImpossible(format!(
            "L'origine « {origine} » n'a pas de noms dans la bibliothèque."
        ))
    })?;
    let prenoms = if sexe == HOMME { &table.m } else { &table.f };
    let familles = &table.famille;
    let pris: HashSet<&str> = n.pris.iter().map(String::as_str).collect();
    let mut trouve = None;
    for _ in 0..ESSAIS {
        let prenom = choisir(des, prenoms);
        let famille = choisir(des, familles);
        let (Some(prenom), Some(famille)) = (prenom, famille) else {
            break;
        };
        let nom = format!("{prenom} {famille}");
        if !pris.contains(nom.as_str()) {
            trouve = Some(nom);
            break;
        }
    }
    let nom = match trouve {
        Some(nom) => nom,
        None => {
            let libres: Vec<String> = prenoms
                .iter()
                .flat_map(|p| familles.iter().map(move |f| format!("{p} {f}")))
                .filter(|nom| !pris.contains(nom.as_str()))
                .collect();
            choisir(des, &libres).cloned().ok_or_else(|| {
                NomImpossible(format!(
                    "Tous les noms d'origine {origine} ont servi : prends une autre origine."
                ))
            })?
        }
    };
    n.pris.push(nom.clone());
    let mut nom = nom;
    if gang && des.lancer(CHANCE_SURNOM) == 1 {
        let libres: Vec<&String> = surnoms(&n.genre)
            .iter()
            .filter(|s| !n.surnoms.contains(s))
            .collect();
        if let Some(surnom) = choisir(des, &libres) {
            let avec = format!("{nom}, dit{} {surnom}", if sexe == FEMME { "e" } else { "" });
            if avec.chars().count() <= LONGUEUR_MAX {
                n.surnoms.push((*surnom).clone());
                nom = avec;
            }
        }
    }
    ecrire(etat, &n);
    Ok(nom)
}

/// Ce qui cloche dans la bibliothèque des noms : listes incomplètes, doublons, origine inconnue.
pub fn verifier_tables() -> Vec<String> {
    let b = match charge() {
        Ok(b) => b,
        Err(e) => return vec![e.clone()],
    };
    let differents = |liste: &[String]| liste.iter().collect::<BTreeSet<_>>().len();
    let longueur = |liste: &[String]| liste.iter().map(|t| t.chars().count()).max().unwrap_or(0);
    let mut fautes = Vec::new();
    for (origine, table) in &b.origines {
        for (cle, liste) in [("m", &table.m), ("f", &table.f), ("famille", &table.famille)] {
            if liste.len() != PAR_LISTE || differents(liste) != PAR_LISTE {
                fautes.push(format!(
                    "{origine} / {cle} : {PAR_LISTE} noms différents attendus, {} trouvés",
                    differents(liste)
                ));
            }
        }
        let le_plus_long = longueur(&table.m).max(longueur(&table.f)) + 1 + longueur(&table.famille);
        if le_plus_long > LONGUEUR_MAX {
            fautes.push(format!(
                "{origine} : un nom peut faire {le_plus_long} caractères, {LONGUEUR_MAX} au plus"
            ));
        }
    }
    let genres = b
        .genres
        .iter()
        .map(|(g, l)| (g.as_str(), l))
        .chain([("generique", &b.generique)]);
    for (genre, liste) in genres {
        for origine in liste {
            if !b.origines.contains_key(origine) {
                fautes.push(format!("{genre} : origine inconnue « {origine} »"));
            }
        }
        if differents(liste) != liste.len() || liste.is_empty() {
            fautes.push(format!("{genre} : origines vides ou en double"));
        }
    }
    for (genre, liste) in &b.surnoms {
        if liste.len() != SURNOMS || differents(liste) != SURNOMS {
            fautes.push(format!(
                "surnoms / {genre} : {SURNOMS} surnoms différents attendus, {} trouvés",
                differents(liste)
            ));
        }
    }
    fautes
}

/// Le petit monde et les dés imposés de `tests\test_monde.py`, communs aux tests des tirages du monde (noms, météo,
/// lieux, rencontres, PNJ).
#[cfg(test)]
pub(crate) mod essais {
    use serde_json::json;

    use crate::des::Des;
    use crate::monde::Monde;

    /// Les dés imposés des tests Python (`Imposes`) : les valeurs données, puis des 1.
    pub(crate) fn imposes(valeurs: &[u32]) -> Des {
        let mut toutes = valeurs.to_vec();
        toutes.resize(valeurs.len() + 5000, 1);
        Des::truques(&toutes)
    }

    /// Quatre quartiers en ligne : A (Lames) — B (Rats) — C (Rats) — D (Helix). Les Rats dominent le Nord.
    pub(crate) fn petit() -> Monde {
        let q = |district: &str, voisins: &[&str], maitre: &str, controle: i32| {
            json!({"district": district, "voisins": voisins, "maitre": maitre, "controle": controle,
                   "attaque": null, "attaquant": null})
        };
        Monde::depuis_json(&json!({
            "districts": {"Nord": ["A", "B", "C"], "Sud": ["D"]},
            "quartiers": {"A": q("Nord", &["B"], "Lames", 6), "B": q("Nord", &["A", "C"], "Rats", 3),
                          "C": q("Nord", &["B", "D"], "Rats", 8), "D": q("Sud", &["C"], "Helix", 7)},
            "factions": {"Lames": {"type": "gang", "chef": "Rin", "rivale": "Rats"},
                         "Rats": {"type": "gang", "chef": "Nour", "rivale": "Lames"},
                         "Helix": {"type": "corporation", "chef": "Vera", "rivale": ""}},
            "reputation": {"Lames": "neutre", "Rats": "neutre", "Helix": "neutre"}, "ici": "D", "journal": [],
            "lu": 0, "genre": "Cyberpunk", "en_cours": [], "vus": {},
            "evenements": {"quartier": 999, "ville": 999, "monde": 999},
            "offres": [], "prochaines_offres": 999
        }))
        .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::essais::{imposes, petit};
    use super::*;

    fn monde(cadre: &str, genre: &str) -> Monde {
        let mut etat = petit();
        installer(&mut etat, genre, cadre);
        etat
    }

    fn osaka() -> Monde {
        monde("Osaka sous la pluie acide", "Cyberpunk")
    }

    fn tirer_simple(etat: &mut Monde, des: &[u32], sexe: &str) -> Result<String, NomImpossible> {
        tirer(etat, &mut imposes(des), sexe, None, false)
    }

    fn pris(etat: &Monde) -> Vec<String> {
        lire(etat).unwrap().pris
    }

    #[test]
    fn la_bibliotheque_est_complete() {
        assert_eq!(verifier_tables(), Vec::<String>::new());
    }

    #[test]
    fn l_origine_vient_du_cadre_sinon_du_genre() {
        assert_eq!(
            origine_du_cadre("Cyberpunk", "Osaka sous la pluie acide"),
            "japonaise"
        );
        assert_eq!(origine_du_cadre("Cyberpunk", "Séoul, 2077"), "coréenne");
        assert_eq!(origine_du_cadre("Fantasy", "Le royaume d'Aldmar"), "royaumes");
        assert_eq!(origine_du_cadre("Western", ""), "européenne"); // un genre sans table : le jeu générique
    }

    #[test]
    fn installer_met_l_origine_du_cadre_en_tete_et_reserve_les_chefs() {
        let etat = monde("Séoul, 2077", "Cyberpunk");
        let n = lire(&etat).unwrap();
        assert_eq!(
            n.origines,
            [
                "coréenne",
                "japonaise",
                "chinoise",
                "européenne",
                "arabe",
                "latine"
            ]
        );
        let chefs: BTreeSet<String> = ["Rin", "Nour", "Vera"].map(String::from).into();
        assert_eq!(n.pris.iter().cloned().collect::<BTreeSet<_>>(), chefs);
        assert_eq!(n.pris, ["Nour", "Rin", "Vera"]); // triés, comme sorted() du Python
        assert!(actifs(Some(&etat)) && !actifs(Some(&petit())) && !actifs(None));
    }

    #[test]
    fn le_cadre_prend_cinq_faces_sur_dix() {
        let mut etat = osaka();
        assert_eq!(tirer_simple(&mut etat, &[5, 1, 1], HOMME).unwrap(), "Haruto Sato");
        assert_eq!(tirer_simple(&mut etat, &[6, 1, 1], HOMME).unwrap(), "Min-jun Kim");
        assert_eq!(
            tirer_simple(&mut etat, &[10, 1, 1], FEMME).unwrap(),
            "Sofía García"
        );
    }

    #[test]
    fn une_origine_imposee_ne_lance_pas_le_de_d_origine() {
        let mut etat = osaka();
        let mut des = Des::truques(&[2, 3]);
        assert_eq!(
            tirer(&mut etat, &mut des, FEMME, Some("arabe"), false).unwrap(),
            "Nour Benali"
        );
        assert_eq!(des.restantes(), 0);
        let erreur = tirer(&mut etat, &mut Des::truques(&[]), HOMME, Some("elfique"), false).unwrap_err();
        assert!(erreur.0.contains("n'existe pas dans cette campagne"), "{erreur}");
        assert_eq!(
            erreur.0,
            "L'origine « elfique » n'existe pas dans cette campagne. Origines : ['japonaise', 'coréenne', \
             'chinoise', 'européenne', 'arabe', 'latine']."
        );
    }

    #[test]
    fn un_sexe_inconnu_est_refuse() {
        let mut etat = osaka();
        let erreur = tirer(&mut etat, &mut Des::truques(&[]), "autre", None, false).unwrap_err();
        assert_eq!(
            erreur.0,
            "Le sexe vaut 'autre', mais doit être l'une de ces valeurs : ['homme', 'femme']."
        );
    }

    #[test]
    fn un_nom_ne_sort_jamais_deux_fois() {
        let mut etat = osaka();
        let premier = tirer_simple(&mut etat, &[1, 1, 1], HOMME).unwrap();
        // le même tirage, puis un autre nom de famille
        let second = tirer_simple(&mut etat, &[1, 1, 1, 1, 2], HOMME).unwrap();
        assert_eq!(
            (premier.as_str(), second.as_str()),
            ("Haruto Sato", "Haruto Suzuki")
        );
        let n = pris(&etat);
        assert_eq!(n[n.len() - 2..], [premier, second]);
    }

    #[test]
    fn quand_tous_les_tirages_tombent_sur_un_nom_pris_le_code_prend_un_nom_libre() {
        let mut etat = osaka();
        reserver(&mut etat, "Haruto Sato");
        // vingt fois Haruto Sato, puis le premier libre
        assert_eq!(tirer_simple(&mut etat, &[1], HOMME).unwrap(), "Haruto Suzuki");
    }

    #[test]
    fn une_origine_epuisee_le_dit() {
        let mut etat = osaka();
        let table = bibliotheque().origines.get("japonaise").unwrap();
        for prenom in &table.m {
            for famille in &table.famille {
                reserver(&mut etat, &format!("{prenom} {famille}"));
            }
        }
        let erreur = tirer_simple(&mut etat, &[1], HOMME).unwrap_err();
        assert!(erreur.0.contains("ont servi"), "{erreur}");
    }

    #[test]
    fn un_membre_de_gang_porte_un_surnom_une_fois_sur_trois() {
        let mut etat = osaka();
        let gang = |etat: &mut Monde, des: &[u32], sexe: &str, gang: bool| {
            tirer(etat, &mut imposes(des), sexe, None, gang).unwrap()
        };
        assert_eq!(
            gang(&mut etat, &[1, 1, 1, 1, 1], HOMME, true),
            "Haruto Sato, dit Rasoir"
        );
        // Rasoir est pris
        assert_eq!(
            gang(&mut etat, &[1, 2, 1, 1, 1], FEMME, true),
            "Aoi Sato, dite Chrome"
        );
        assert_eq!(gang(&mut etat, &[1, 3, 1, 2], HOMME, true), "Daichi Sato");
        // hors d'un gang, pas de dé de surnom
        assert_eq!(gang(&mut etat, &[1, 4, 1], HOMME, false), "Sora Sato");
        assert_eq!(lire(&etat).unwrap().surnoms, ["Rasoir", "Chrome"]);
    }

    #[test]
    fn le_json_des_noms_est_celui_du_python() {
        let mut etat = osaka();
        tirer_simple(&mut etat, &[1, 1, 1], HOMME).unwrap();
        assert_eq!(
            serde_json::to_string(etat.autres.get("noms").unwrap()).unwrap(),
            r#"{"genre":"Cyberpunk","origines":["japonaise","coréenne","chinoise","européenne","arabe","latine"],"pris":["Nour","Rin","Vera","Haruto Sato"],"surnoms":[]}"#
        );
    }

    // Les valeurs attendues viennent du moteur Python de la 0.3, avec les mêmes graines.
    //   etat = petit(); noms.installer(etat, "Cyberpunk", "Osaka sous la pluie acide"); des = Des(graine)
    //   [noms.tirer(etat, des, (HOMME, FEMME)[i % 2], gang=i % 3 == 0) for i in range(12)]

    fn douze_noms(graine: i128) -> Vec<String> {
        let mut etat = osaka();
        let mut des = Des::avec_graine(graine);
        (0..12)
            .map(|i| tirer(&mut etat, &mut des, SEXES[i % 2], None, i % 3 == 0).unwrap())
            .collect()
    }

    #[test]
    fn la_graine_7_tire_les_memes_noms_que_python() {
        assert_eq!(douze_noms(7), ATTENDU_7);
    }

    #[test]
    fn la_graine_2024_tire_les_memes_noms_que_python() {
        assert_eq!(douze_noms(2024), ATTENDU_2024);
    }

    const ATTENDU_7: [&str; 12] = [
        "Jun-seo Seo",
        "Hana Inoue",
        "Jiro Kimura",
        "Reiko Yamamoto, dite Câble",
        "Qiang Zhang",
        "Kaede Suzuki",
        "Javier Vargas",
        "Valentina Salazar",
        "Gustavo Rodríguez",
        "Aoi Inoue, dite Mèche",
        "Ming Gao",
        "Tomoe Kato",
    ];
    const ATTENDU_2024: [&str; 12] = [
        "Julien Rivière",
        "Kaede Kobayashi",
        "Hakim Rahmani",
        "Ji-min Ahn",
        "Rafael Reyes",
        "Karima Sahraoui",
        "Kenji Mori",
        "Sayuri Yamamoto",
        "Jun Sun",
        "Wen Liu",
        "Akira Sasaki",
        "Na-yeon Cho",
    ];
}
