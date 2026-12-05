//! Le temps qu'il fait (REGLES.md 15.3) : le code le tire chaque matin, le MJ le raconte.
//!
//! Le cadre a un climat, la campagne une saison de départ. Chaque matin, 1d6 : sur 1 à 3 le temps de la veille
//! continue, sur 4 à 6 on retire 1d10 dans la table du climat et de la saison. Les effets ne jouent que dehors.
//! L'état vit sous `etat["meteo"]` ; une campagne sans cette clé n'a pas de météo.

use std::sync::OnceLock;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::des::Des;
use crate::monde::Monde;
use crate::noms::{ecrire_cle, lire_cle};
use crate::ressources;

pub const SAISONS: [&str; 4] = ["printemps", "été", "automne", "hiver"];
pub const SAISONS_TROPICALES: [&str; 2] = ["sèche", "humide"];
/// Jours : quatre saisons de 90 jours, ou deux de 180.
pub const ANNEE: i64 = 360;
pub const TROPICAL: &str = "tropical";
pub const ORAGE: &str = "orage";
pub const TEMPS: [&str; 8] = [
    "clair",
    "couvert",
    "pluie",
    ORAGE,
    "brouillard",
    "vent fort",
    "neige",
    "canicule",
];
/// Sur 1d6 : à partir de 4, le temps change.
pub const CHANGE: u32 = 4;
/// Jours : au-delà, on ne retire pas chaque jour sauté.
pub const RATTRAPAGE: i64 = 30;

/// Ce que le moteur applique dehors (REGLES.md 15.3) : compétences, tir à distance, tir à longue portée, suivre une
/// piste, dégâts par période passée dehors sans armure, malus de chacun dans une poursuite à pied, repos qui ne
/// rend rien. Un champ à zéro (ou faux) n'a pas d'effet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Effets {
    pub competences: &'static [(&'static str, i32)],
    pub tir: i32,
    pub tir_long: i32,
    pub piste: i32,
    pub degats_periode: i32,
    pub poursuite_a_pied: i32,
    pub repos_nul: bool,
}

const AUCUN: Effets = Effets {
    competences: &[],
    tir: 0,
    tir_long: 0,
    piste: 0,
    degats_periode: 0,
    poursuite_a_pied: 0,
    repos_nul: false,
};

/// Les effets de chaque temps qui en a, dans l'ordre du Python.
pub const EFFETS: [(&str, Effets); 8] = [
    (
        "pluie",
        Effets {
            competences: &[("Perception", -10)],
            piste: -20,
            ..AUCUN
        },
    ),
    (
        ORAGE,
        Effets {
            competences: &[("Perception", -20)],
            tir: -10,
            ..AUCUN
        },
    ),
    (
        "pluie acide",
        Effets {
            competences: &[("Perception", -20)],
            tir: -10,
            degats_periode: 1,
            ..AUCUN
        },
    ),
    (
        "tempête de cendres",
        Effets {
            competences: &[("Perception", -20)],
            tir: -10,
            ..AUCUN
        },
    ),
    (
        "brouillard",
        Effets {
            competences: &[("Discrétion", 10)],
            tir_long: -20,
            ..AUCUN
        },
    ),
    ("vent fort", Effets { tir: -10, ..AUCUN }),
    (
        "neige",
        Effets {
            competences: &[("Pilotage", -10)],
            piste: 10,
            poursuite_a_pied: -10,
            ..AUCUN
        },
    ),
    (
        "canicule",
        Effets {
            competences: &[("Athlétisme", -10)],
            repos_nul: true,
            ..AUCUN
        },
    ),
];

/// Les effets d'un temps ; `None` s'il n'en a aucun.
pub fn effets_du_temps(temps: &str) -> Option<&'static Effets> {
    EFFETS.iter().find(|(nom, _)| *nom == temps).map(|(_, e)| e)
}

#[derive(Debug, Default, Deserialize)]
struct Bibliotheque {
    /// Par climat : ses indices, puis les dix temps de chaque saison.
    climats: IndexMap<String, IndexMap<String, Vec<String>>>,
    climat_du_genre: IndexMap<String, String>,
    climat_par_defaut: String,
    temps_du_genre: IndexMap<String, String>,
}

fn charge() -> &'static Result<Bibliotheque, String> {
    static B: OnceLock<Result<Bibliotheque, String>> = OnceLock::new();
    B.get_or_init(|| ressources::lire_bibliotheque("meteo.json").map_err(|e| e.to_string()))
}

fn bibliotheque() -> &'static Bibliotheque {
    static VIDE: OnceLock<Bibliotheque> = OnceLock::new();
    charge()
        .as_ref()
        .unwrap_or_else(|_| VIDE.get_or_init(Bibliotheque::default))
}

/// La météo d'une campagne, rangée sous `etat["meteo"]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meteo {
    pub climat: String,
    pub genre: String,
    /// La saison du premier jour, rang dans les saisons du climat.
    pub depart: i64,
    /// Le dernier jour tiré.
    pub jour: i64,
    pub temps: Option<String>,
}

impl Meteo {
    /// La saison d'un jour de la campagne.
    pub fn saison(&self, jour: i64) -> &'static str {
        let saisons = saisons_de(&self.climat);
        let nombre = saisons.len() as i64;
        let rang = (self.depart + (jour - 1).div_euclid(ANNEE / nombre)).rem_euclid(nombre);
        saisons.get(rang as usize).copied().unwrap_or_default()
    }
}

/// Ce que le MJ reçoit du temps qu'il fait.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VueMeteo {
    pub saison: String,
    pub temps: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dehors: Option<Vec<String>>,
}

/// Le nom d'une compétence tel quel (le `nom_affiche` par défaut du Python).
pub fn tel_quel(competence: &str) -> String {
    competence.to_string()
}

/// Les saisons d'un climat : deux sous les tropiques, quatre ailleurs.
pub fn saisons_de(climat: &str) -> &'static [&'static str] {
    if climat == TROPICAL {
        &SAISONS_TROPICALES
    } else {
        &SAISONS
    }
}

/// Le climat que le cadre désigne (« sous la pluie acide » : pluvieux) ; sinon celui du genre.
pub fn climat_du_cadre(genre: &str, cadre: &str) -> String {
    let b = bibliotheque();
    let texte = cadre.to_lowercase();
    for (climat, table) in &b.climats {
        let indices = table.get("indices").map(Vec::as_slice).unwrap_or_default();
        if indices.iter().any(|indice| texte.contains(indice.as_str())) {
            return climat.clone();
        }
    }
    b.climat_du_genre
        .get(genre)
        .unwrap_or(&b.climat_par_defaut)
        .clone()
}

/// La météo de la campagne, si elle en a une.
pub fn lire(etat: &Monde) -> Option<Meteo> {
    lire_cle(etat, "meteo")
}

/// Range la météo dans l'état de la campagne.
pub fn ecrire(etat: &mut Monde, meteo: &Meteo) {
    ecrire_cle(etat, "meteo", meteo);
}

/// Donne à une campagne son climat et sa saison de départ (1d4, ou 1d2 sous les tropiques), et tire le temps du
/// premier jour.
pub fn installer(etat: &mut Monde, des: &mut Des, genre: &str, cadre: &str, jour: i64) {
    let climat = climat_du_cadre(genre, cadre);
    let depart = i64::from(des.lancer(saisons_de(&climat).len() as u32)) - 1;
    let meteo = Meteo {
        climat,
        genre: genre.to_string(),
        depart,
        jour: jour - 1,
        temps: None,
    };
    ecrire(etat, &meteo);
    avancer(etat, des, jour);
}

/// Vrai si la campagne a une météo.
pub fn actif(etat: Option<&Monde>) -> bool {
    etat.is_some_and(|e| e.autres.contains_key("meteo"))
}

/// La saison d'un jour de la campagne ; `None` sans météo.
pub fn saison(etat: &Monde, jour: i64) -> Option<&'static str> {
    lire(etat).map(|m| m.saison(jour))
}

/// Les dix temps possibles ; l'orage devient le temps propre au genre, s'il en a un.
pub fn table(climat: &str, saison: &str, genre: &str) -> Vec<String> {
    let b = bibliotheque();
    let propre = b.temps_du_genre.get(genre).map_or(ORAGE, String::as_str);
    b.climats
        .get(climat)
        .and_then(|c| c.get(saison))
        .map(|temps| {
            temps
                .iter()
                .map(|t| if t == ORAGE { propre.to_string() } else { t.clone() })
                .collect()
        })
        .unwrap_or_default()
}

/// Tire le temps de chaque matin jusqu'au jour donné. Ordre des dés, par jour : 1d6 (sauf le premier jour), puis
/// 1d10 si le temps change.
pub fn avancer(etat: &mut Monde, des: &mut Des, jour: i64) {
    let Some(mut m) = lire(etat) else {
        return;
    };
    if jour - m.jour > RATTRAPAGE {
        m.jour = jour - RATTRAPAGE;
    }
    while m.jour < jour {
        m.jour += 1;
        if m.temps.is_none() || des.lancer(6) >= CHANGE {
            let possibles = table(&m.climat, m.saison(m.jour), &m.genre);
            let jet = des.lancer(10) as usize;
            if let Some(nouveau) = jet.checked_sub(1).and_then(|i| possibles.get(i)) {
                m.temps = Some(nouveau.clone());
            }
        }
    }
    ecrire(etat, &m);
}

/// Le temps du jour ; `None` sans météo.
pub fn temps(etat: &Monde) -> Option<String> {
    lire(etat).and_then(|m| m.temps)
}

/// Les effets du temps du jour, dehors ; `None` sans météo ou pour un temps sans effet.
fn effets_du_jour(etat: Option<&Monde>) -> Option<&'static Effets> {
    if !actif(etat) {
        return None;
    }
    effets_du_temps(&temps(etat?)?)
}

/// Ce que le temps du jour change à une compétence, dehors.
pub fn modificateur(etat: Option<&Monde>, competence: &str) -> i32 {
    effets_du_jour(etat)
        .and_then(|e| e.competences.iter().find(|(c, _)| *c == competence))
        .map_or(0, |(_, v)| *v)
}

/// Dehors : (ce que perd tout tir à distance, ce que perd en plus un tir à longue portée).
pub fn malus_de_tir(etat: Option<&Monde>) -> (i32, i32) {
    effets_du_jour(etat).map_or((0, 0), |e| (e.tir, e.tir_long))
}

/// Ce que le temps du jour change à un test pour suivre une piste, dehors.
pub fn modificateur_de_piste(etat: Option<&Monde>) -> i32 {
    effets_du_jour(etat).map_or(0, |e| e.piste)
}

/// Les dégâts que prend, à chaque période passée dehors, un personnage sans armure.
pub fn degats_par_periode(etat: Option<&Monde>) -> i32 {
    effets_du_jour(etat).map_or(0, |e| e.degats_periode)
}

/// Ce que perd chacun, à chaque jet, dans une poursuite à pied dehors.
pub fn malus_poursuite_a_pied(etat: Option<&Monde>) -> i32 {
    effets_du_jour(etat).map_or(0, |e| e.poursuite_a_pied)
}

/// Vrai si un repos pris dehors ne rend rien aujourd'hui.
pub fn repos_nul(etat: Option<&Monde>) -> bool {
    effets_du_jour(etat).is_some_and(|e| e.repos_nul)
}

/// « +10 », « −20 » (avec le vrai signe moins).
fn signe(n: i32) -> String {
    if n > 0 {
        format!("+{n}")
    } else {
        format!("−{}", -i64::from(n))
    }
}

/// Les effets du temps du jour, en clair. `nom_affiche` : le nom d'une compétence dans l'univers.
pub fn effets(etat: &Monde, nom_affiche: &dyn Fn(&str) -> String) -> Vec<String> {
    let Some(e) = temps(etat).and_then(|t| effets_du_temps(&t)) else {
        return Vec::new();
    };
    let mut lignes: Vec<String> = e
        .competences
        .iter()
        .map(|(c, v)| format!("{} {}", nom_affiche(c), signe(*v)))
        .collect();
    if e.tir != 0 {
        lignes.push(format!("tir à distance {}", signe(e.tir)));
    }
    if e.tir_long != 0 {
        lignes.push(format!("tir à longue portée {}", signe(e.tir_long)));
    }
    if e.piste != 0 {
        lignes.push(format!("suivre une piste {}", signe(e.piste)));
    }
    if e.degats_periode != 0 {
        lignes.push(format!(
            "{} point de dégâts par période passée dehors sans armure",
            e.degats_periode
        ));
    }
    if e.poursuite_a_pied != 0 {
        lignes.push(format!(
            "{} à chacun dans une poursuite à pied",
            signe(e.poursuite_a_pied)
        ));
    }
    if e.repos_nul {
        lignes.push("un repos pris dehors ne rend rien".to_string());
    }
    lignes
}

/// Ce que le MJ reçoit du temps qu'il fait ; `None` sans météo.
pub fn decrire(etat: &Monde, nom_affiche: &dyn Fn(&str) -> String) -> Option<VueMeteo> {
    let m = lire(etat)?;
    let lignes = effets(etat, nom_affiche);
    Some(VueMeteo {
        saison: m.saison(m.jour).to_string(),
        temps: m.temps,
        dehors: (!lignes.is_empty()).then_some(lignes),
    })
}

/// « été » → « Été », comme `str.capitalize` de Python.
fn capitaliser(texte: &str) -> String {
    let mut lettres = texte.chars();
    match lettres.next() {
        Some(premiere) => premiere
            .to_uppercase()
            .chain(lettres.flat_map(char::to_lowercase))
            .collect(),
        None => String::new(),
    }
}

/// Le temps du jour en une ligne, pour le joueur et pour le prompt du MJ ; `None` sans météo.
pub fn phrase(etat: &Monde, nom_affiche: &dyn Fn(&str) -> String) -> Option<String> {
    let vue = decrire(etat, nom_affiche)?;
    let suite = vue
        .dehors
        .map(|lignes| format!(" Dehors : {}", lignes.join(" ; ")))
        .unwrap_or_default();
    // Python écrit None pour un temps pas encore tiré : on garde le même texte.
    let temps = vue.temps.as_deref().unwrap_or("None");
    Some(format!("{}, {temps}.{suite}", capitaliser(&vue.saison)))
}

/// La section du prompt du MJ sur le temps qu'il fait. Vide sans météo.
pub fn bloc(etat: Option<&Monde>, nom_affiche: &dyn Fn(&str) -> String) -> String {
    let Some(ligne) = etat
        .filter(|e| actif(Some(e)))
        .and_then(|e| phrase(e, nom_affiche))
    else {
        return String::new();
    };
    format!(
        "### Le temps qu'il fait\n\n- {ligne}\n- Tu le racontes, tu ne le choisis pas. Les effets ne jouent que \
         dehors.\n"
    )
}

/// Ce qui cloche dans la bibliothèque de la météo.
pub fn verifier_tables() -> Vec<String> {
    let b = match charge() {
        Ok(b) => b,
        Err(e) => return vec![e.clone()],
    };
    let mut fautes = Vec::new();
    for (climat, t) in &b.climats {
        let saisons = saisons_de(climat);
        for s in saisons {
            let liste = t.get(*s).map(Vec::as_slice).unwrap_or_default();
            if liste.len() != 10 || liste.iter().any(|temps| !TEMPS.contains(&temps.as_str())) {
                fautes.push(format!("{climat} / {s} : dix temps connus attendus"));
            }
        }
        if t.keys()
            .any(|cle| cle != "indices" && !saisons.contains(&cle.as_str()))
        {
            fautes.push(format!("{climat} : saison inconnue"));
        }
    }
    let genres = b
        .climat_du_genre
        .iter()
        .map(|(g, c)| (g.as_str(), c))
        .chain([("défaut", &b.climat_par_defaut)]);
    for (genre, climat) in genres {
        if !b.climats.contains_key(climat) {
            fautes.push(format!("{genre} : climat inconnu « {climat} »"));
        }
    }
    for (genre, t) in &b.temps_du_genre {
        if effets_du_temps(t).is_none() {
            fautes.push(format!("{genre} : le temps « {t} » n'a pas d'effets"));
        }
    }
    fautes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::noms::essais::{imposes, petit};

    /// Un monde avec sa météo. Les dés : saison de départ, temps du premier jour.
    fn monde(des: &[u32], genre: &str, cadre: &str) -> Monde {
        let mut etat = petit();
        installer(&mut etat, &mut imposes(des), genre, cadre, 1);
        etat
    }

    fn osaka(des: &[u32]) -> Monde {
        monde(des, "Cyberpunk", "Osaka sous la pluie acide")
    }

    fn changer_temps(etat: &mut Monde, temps: &str) {
        let mut m = lire(etat).unwrap();
        m.temps = Some(temps.to_string());
        ecrire(etat, &m);
    }

    fn jour(etat: &Monde) -> i64 {
        lire(etat).unwrap().jour
    }

    #[test]
    fn la_bibliotheque_est_complete() {
        assert_eq!(verifier_tables(), Vec::<String>::new());
    }

    #[test]
    fn le_climat_vient_du_cadre_sinon_du_genre() {
        assert_eq!(climat_du_cadre("Cyberpunk", ""), "pluvieux");
        assert_eq!(climat_du_cadre("Post-apo", ""), "aride");
        assert_eq!(climat_du_cadre("Fantasy", "Le royaume d'Aldmar"), "tempéré");
        assert_eq!(climat_du_cadre("Militaire", "Le Mékong, 1968"), "tropical");
        assert_eq!(climat_du_cadre("Fantasy", "Les glaces du Nord"), "froid");
    }

    #[test]
    fn installer_tire_la_saison_et_le_premier_temps() {
        let etat = osaka(&[3, 3]); // automne ; troisième ligne de la table
        assert_eq!(
            serde_json::to_value(lire(&etat).unwrap()).unwrap(),
            serde_json::json!({"climat": "pluvieux", "genre": "Cyberpunk", "depart": 2, "jour": 1, "temps": "pluie"})
        );
        assert!(actif(Some(&etat)) && !actif(Some(&petit())) && !actif(None));
        assert_eq!(saison(&etat, 1), Some("automne"));
    }

    #[test]
    fn la_saison_tourne_tous_les_quatre_vingt_dix_jours() {
        let etat = osaka(&[3, 1]);
        let saisons: Vec<_> = [90, 91, 181, 271, 361].map(|j| saison(&etat, j).unwrap()).into();
        assert_eq!(saisons, ["automne", "hiver", "printemps", "été", "automne"]);
        let tropiques = monde(&[2, 1], "Militaire", "Le Mékong, 1968");
        let saisons: Vec<_> = [1, 180, 181, 361].map(|j| saison(&tropiques, j).unwrap()).into();
        assert_eq!(saisons, ["humide", "humide", "sèche", "humide"]);
    }

    #[test]
    fn le_temps_dure_une_fois_sur_deux() {
        let mut etat = osaka(&[3, 3]);
        // 1 à 3 : le temps d'hier continue, sans dé de table
        let mut des = Des::truques(&[3]);
        avancer(&mut etat, &mut des, 2);
        assert_eq!((jour(&etat), temps(&etat).unwrap().as_str()), (2, "pluie"));
        // 4 à 6 : on retire
        let mut des = Des::truques(&[4, 7]);
        avancer(&mut etat, &mut des, 3);
        assert_eq!(temps(&etat).as_deref(), Some("brouillard"));
        // le même jour : rien ne bouge, aucun dé
        avancer(&mut etat, &mut Des::truques(&[]), 3);
        assert_eq!(temps(&etat).as_deref(), Some("brouillard"));
    }

    #[test]
    fn plusieurs_jours_d_un_coup() {
        let mut etat = osaka(&[3, 3]);
        // jour 2 : dure ; jour 3 : vent fort ; jour 4 : dure
        avancer(&mut etat, &mut Des::truques(&[1, 6, 8, 2]), 4);
        assert_eq!((jour(&etat), temps(&etat).unwrap().as_str()), (4, "vent fort"));
        // un long saut : trente jours tirés au plus
        let mut des = Des::truques(&[1; 30]);
        avancer(&mut etat, &mut des, 400);
        assert_eq!(jour(&etat), 400);
        assert_eq!(des.restantes(), 0);
    }

    #[test]
    fn l_orage_devient_le_temps_du_genre() {
        assert_eq!(table("pluvieux", "automne", "Cyberpunk")[8], "pluie acide");
        assert_eq!(table("pluvieux", "automne", "Fantasy")[8], "orage");
        assert!(
            table("aride", "été", "Post-apo").contains(&"tempête de cendres".to_string())
                || !table("aride", "été", "Fantasy").contains(&"orage".to_string())
        );
    }

    #[test]
    fn les_effets_du_temps() {
        for (temps, competence, attendu, tir) in [
            ("clair", "Perception", 0, (0, 0)),
            ("pluie", "Perception", -10, (0, 0)),
            ("pluie acide", "Perception", -20, (-10, 0)),
            ("brouillard", "Discrétion", 10, (0, -20)),
            ("vent fort", "Perception", 0, (-10, 0)),
            ("neige", "Pilotage", -10, (0, 0)),
            ("canicule", "Athlétisme", -10, (0, 0)),
        ] {
            let mut etat = osaka(&[3, 3]);
            changer_temps(&mut etat, temps);
            assert_eq!(modificateur(Some(&etat), competence), attendu, "{temps}");
            assert_eq!(malus_de_tir(Some(&etat)), tir, "{temps}");
            assert_eq!(modificateur(None, competence), 0);
            assert_eq!(malus_de_tir(Some(&petit())), (0, 0));
        }
    }

    #[test]
    fn les_effets_chiffres_de_la_meteo() {
        let mut etat = osaka(&[3, 3]);
        for (temps, piste, degats, poursuite, repos) in [
            ("pluie", -20, 0, 0, false),
            ("neige", 10, 0, -10, false),
            ("clair", 0, 0, 0, false),
            ("pluie acide", 0, 1, 0, false),
            ("canicule", 0, 0, 0, true),
        ] {
            changer_temps(&mut etat, temps);
            assert_eq!(modificateur_de_piste(Some(&etat)), piste, "{temps}");
            assert_eq!(degats_par_periode(Some(&etat)), degats, "{temps}");
            assert_eq!(malus_poursuite_a_pied(Some(&etat)), poursuite, "{temps}");
            assert_eq!(repos_nul(Some(&etat)), repos, "{temps}");
        }
        assert_eq!(modificateur_de_piste(None), 0);
        assert!(!repos_nul(Some(&petit())));
    }

    #[test]
    fn ce_que_le_mj_lit() {
        let mut etat = osaka(&[3, 9]); // pluie acide
        let vigilance = |c: &str| {
            if c == "Perception" {
                "Vigilance".to_string()
            } else {
                c.to_string()
            }
        };
        let vue = decrire(&etat, &vigilance).unwrap();
        assert_eq!(vue.saison, "automne");
        assert_eq!(vue.temps.as_deref(), Some("pluie acide"));
        let dehors = vue.dehors.unwrap();
        assert_eq!(dehors[..2], ["Vigilance −20", "tir à distance −10"]);
        assert!(dehors[2].contains("dégâts"));
        let texte = bloc(Some(&etat), &tel_quel);
        assert!(texte.starts_with("### Le temps qu'il fait") && texte.contains("Automne, pluie acide."));
        assert_eq!(bloc(Some(&petit()), &tel_quel), "");
        assert_eq!(bloc(None, &tel_quel), "");
        changer_temps(&mut etat, "clair");
        assert!(decrire(&etat, &tel_quel).unwrap().dehors.is_none());
        assert_eq!(phrase(&etat, &tel_quel).unwrap(), "Automne, clair.");
    }

    #[test]
    fn le_bloc_et_la_vue_sont_ceux_du_python() {
        let etat = osaka(&[3, 9]);
        // meteo.bloc(etat) et json.dumps(meteo.decrire(etat)) du Python
        assert_eq!(
            bloc(Some(&etat), &tel_quel),
            "### Le temps qu'il fait\n\n- Automne, pluie acide. Dehors : Perception −20 ; tir à distance −10 ; 1 \
             point de dégâts par période passée dehors sans armure\n- Tu le racontes, tu ne le choisis pas. Les \
             effets ne jouent que dehors.\n"
        );
        assert_eq!(
            serde_json::to_string(&decrire(&etat, &tel_quel).unwrap()).unwrap(),
            r#"{"saison":"automne","temps":"pluie acide","dehors":["Perception −20","tir à distance −10","1 point de dégâts par période passée dehors sans armure"]}"#
        );
    }

    // Les valeurs attendues viennent du moteur Python de la 0.3, avec les mêmes graines :
    //   etat = petit(); des = Des(graine); meteo.installer(etat, des, genre, cadre)
    //   puis, pour chaque jour de 2 à 120 : meteo.avancer(etat, des, jour) ; le temps de chaque jour.

    fn cent_vingt_jours(graine: i128, genre: &str, cadre: &str) -> (i64, String) {
        let mut etat = petit();
        let mut des = Des::avec_graine(graine);
        installer(&mut etat, &mut des, genre, cadre, 1);
        let depart = lire(&etat).unwrap().depart;
        let mut jours = vec![temps(&etat).unwrap()];
        for jour in 2..=120 {
            avancer(&mut etat, &mut des, jour);
            jours.push(temps(&etat).unwrap());
        }
        (depart, jours.join(", "))
    }

    #[test]
    fn la_graine_7_fait_le_meme_temps_que_python() {
        // l'automne, puis l'hiver à partir du jour 91
        let (depart, jours) = cent_vingt_jours(7, "Cyberpunk", "Osaka sous la pluie acide");
        assert_eq!(depart, 2);
        assert_eq!(jours, ATTENDU_7);
    }

    #[test]
    fn la_graine_31_fait_le_meme_temps_que_python_sous_les_tropiques() {
        let (depart, jours) = cent_vingt_jours(31, "Militaire", "Le Mékong, 1968");
        assert_eq!(depart, 0);
        assert_eq!(jours, ATTENDU_31);
    }

    #[test]
    fn un_long_saut_tire_comme_python() {
        // des = Des(99); meteo.installer(etat, des, "Fantasy", "Les glaces du Nord"); meteo.avancer(etat, des, 200)
        let mut etat = petit();
        let mut des = Des::avec_graine(99);
        installer(&mut etat, &mut des, "Fantasy", "Les glaces du Nord", 1);
        avancer(&mut etat, &mut des, 200);
        assert_eq!(
            serde_json::to_string(etat.autres.get("meteo").unwrap()).unwrap(),
            r#"{"climat":"froid","genre":"Fantasy","depart":3,"jour":200,"temps":"pluie"}"#
        );
        assert_eq!(des.d100(), 26); // le dé suivant : les deux moteurs en sont au même point
    }

    const ATTENDU_7: &str = "pluie, couvert, couvert, couvert, couvert, couvert, pluie, pluie, pluie, brouillard, \
        brouillard, brouillard, brouillard, brouillard, brouillard, couvert, couvert, clair, clair, clair, couvert, \
        couvert, couvert, pluie, pluie, pluie, couvert, pluie, pluie, pluie, clair, pluie, pluie, pluie, couvert, \
        couvert, pluie, pluie acide, pluie, clair, pluie, pluie, pluie, pluie, pluie, pluie, pluie, vent fort, \
        vent fort, vent fort, vent fort, couvert, couvert, brouillard, brouillard, brouillard, brouillard, \
        brouillard, brouillard, couvert, clair, clair, clair, pluie, vent fort, vent fort, vent fort, vent fort, \
        vent fort, couvert, couvert, pluie, clair, vent fort, vent fort, brouillard, pluie, pluie, pluie, pluie, \
        couvert, couvert, couvert, couvert, couvert, pluie, brouillard, couvert, couvert, brouillard, pluie, pluie, \
        vent fort, vent fort, brouillard, brouillard, brouillard, brouillard, brouillard, brouillard, brouillard, \
        brouillard, brouillard, pluie, pluie, neige, neige, neige, neige, neige, neige, vent fort, vent fort, neige, \
        neige, neige, vent fort, couvert, vent fort, brouillard";

    const ATTENDU_31: &str = "canicule, canicule, clair, clair, clair, clair, clair, clair, clair, clair, clair, \
        clair, clair, canicule, couvert, couvert, clair, clair, clair, couvert, couvert, couvert, couvert, couvert, \
        clair, clair, clair, orage, canicule, canicule, canicule, canicule, canicule, canicule, canicule, canicule, \
        clair, clair, canicule, clair, clair, couvert, couvert, couvert, clair, clair, clair, clair, clair, clair, \
        couvert, couvert, couvert, clair, clair, clair, orage, clair, clair, clair, clair, clair, couvert, clair, \
        couvert, couvert, couvert, clair, clair, clair, clair, couvert, couvert, clair, clair, clair, clair, clair, \
        clair, clair, clair, clair, clair, orage, clair, clair, canicule, orage, orage, orage, clair, orage, \
        canicule, canicule, canicule, canicule, canicule, canicule, canicule, canicule, orage, orage, clair, clair, \
        clair, clair, orage, orage, clair, clair, clair, clair, canicule, canicule, canicule, clair, clair, orage, \
        clair, canicule";
}
