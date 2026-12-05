//! Les rencontres de rue (REGLES.md 15.5) : ce qui arrive au joueur quand il entre dans un quartier.
//!
//! À chaque entrée, 1d10 : une rencontre sur 1 ou 2 dans un quartier calme, sur 1 à 4 dans un quartier disputé ou
//! un district en guerre ouverte, une face de plus la nuit. Une seule par jour. Le code tire la famille, la
//! rencontre et son PNJ ; le joueur peut passer son chemin. L'état vit sous `etat["rencontres"]`.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::des::Des;
use crate::monde::{self, Monde, Reputation, choisir};
use crate::noms::{self, NomImpossible, ecrire_cle, lire_cle};
use crate::pnj::{self, FAIBLE, FORTE, MOYENNE, ORDRE};
use crate::ressources;

pub const SCENE: &str = "scène";
pub const OCCASION: &str = "occasion";
pub const DANGER: &str = "danger";
pub const FAMILLES: [&str; 3] = [SCENE, OCCASION, DANGER];
pub const PAR_FAMILLE: usize = 10;
/// Sur 1d10 : la chance d'une rencontre dans un quartier calme.
pub const CHANCE_CALME: u32 = 2;
/// Sur 1d10 : la chance dans un quartier disputé ou un district en guerre ouverte.
pub const CHANCE_TENDUE: u32 = 4;
/// La face de plus, la nuit.
pub const FACE_DE_NUIT: u32 = 1;
/// Sur 1d6 : la famille de la rencontre.
pub const FAMILLE_AU_DE: [&str; 6] = [SCENE, SCENE, SCENE, OCCASION, OCCASION, DANGER];
/// Sur 1d6, chez une faction hostile : le danger prend une face de plus.
pub const FAMILLE_HOSTILE: [&str; 6] = [SCENE, SCENE, SCENE, OCCASION, DANGER, DANGER];
/// Sur 1d6 : la menace du PNJ, forte au plus.
pub const MENACES: [&str; 6] = [FAIBLE, FAIBLE, FAIBLE, MOYENNE, MOYENNE, FORTE];
pub const EMBUSCADE: &str = "C'est une embuscade : joue-la avec l'outil embuscade avant tout combat.";
pub const PNJ_DE_RENCONTRE: &str = "S'il entre en scène, crée-le avec creer_pnj et « rencontre » à vrai : son nom, son \
                                    rôle et sa menace sont déjà fixés.";

/// La consigne du MJ pour une famille de rencontres.
pub fn consigne(famille: &str) -> Option<&'static str> {
    match famille {
        SCENE => Some(
            "Une scène de rue : fais-la vivre en passant. Le joueur peut s'y arrêter ou continuer son chemin.",
        ),
        OCCASION => {
            Some("Une occasion : présente-la, sans rien promettre de plus. Le joueur peut passer son chemin.")
        }
        DANGER => Some("Un danger : le joueur choisit comment il réagit. Rien n'est joué d'avance."),
        _ => None,
    }
}

/// Une rencontre de la bibliothèque.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Entree {
    /// Le texte de la rencontre.
    pub t: String,
    pub role: String,
    /// Une occasion qui ouvre une offre de mission.
    #[serde(default)]
    pub offre: bool,
    #[serde(default)]
    pub embuscade: bool,
    /// Un danger pour un joueur recherché.
    #[serde(default)]
    pub traque: bool,
}

/// Par genre, puis par famille.
type Bibliotheque = IndexMap<String, IndexMap<String, Vec<Entree>>>;

fn charge() -> &'static Result<Bibliotheque, String> {
    static B: OnceLock<Result<Bibliotheque, String>> = OnceLock::new();
    B.get_or_init(|| ressources::lire_bibliotheque("rencontres.json").map_err(|e| e.to_string()))
}

fn bibliotheque() -> &'static Bibliotheque {
    static VIDE: OnceLock<Bibliotheque> = OnceLock::new();
    charge()
        .as_ref()
        .unwrap_or_else(|_| VIDE.get_or_init(Bibliotheque::default))
}

/// Les rencontres d'une famille, pour le genre ; celles du jeu générique sinon.
pub fn table(genre: &str, famille: &str) -> &'static [Entree] {
    let b = bibliotheque();
    b.get(genre)
        .or_else(|| b.get("generique"))
        .and_then(|familles| familles.get(famille))
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// Le PNJ d'une rencontre : son nom, son rôle et sa menace sont fixés dès le tirage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PnjDeRencontre {
    pub nom: String,
    pub sexe: String,
    pub role: String,
    pub menace: String,
    pub caractere: String,
    pub signe: String,
}

/// Une rencontre tirée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rencontre {
    pub texte: String,
    pub famille: String,
    pub quartier: String,
    pub pnj: PnjDeRencontre,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub offre: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub embuscade: bool,
}

/// Les rencontres d'une campagne, rangées sous `etat["rencontres"]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rencontres {
    pub genre: String,
    /// Le jour de la dernière rencontre (une seule par jour).
    pub jour: i64,
    pub en_cours: Option<Rencontre>,
}

/// Ce que le MJ reçoit d'une rencontre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VueRencontre {
    pub rencontre: String,
    pub famille: String,
    pub pnj: PnjDeRencontre,
    pub consigne: String,
}

/// Les rencontres de la campagne, si elle en a.
pub fn lire(etat: &Monde) -> Option<Rencontres> {
    lire_cle(etat, "rencontres")
}

/// Range les rencontres dans l'état de la campagne.
pub fn ecrire(etat: &mut Monde, rencontres: &Rencontres) {
    ecrire_cle(etat, "rencontres", rencontres);
}

/// Donne à une campagne ses rencontres de rue.
pub fn installer(etat: &mut Monde, genre: &str) {
    let rencontres = Rencontres {
        genre: genre.to_string(),
        jour: 0,
        en_cours: None,
    };
    ecrire(etat, &rencontres);
}

/// Vrai si la campagne a des rencontres de rue.
pub fn actives(etat: Option<&Monde>) -> bool {
    etat.is_some_and(|e| e.autres.contains_key("rencontres"))
}

/// Le rôle de PNJ du genre, par son nom (`pnj.roles(genre).get(role)` du Python).
fn role_de_pnj(genre: &str, role: &str) -> Option<&'static pnj::Role> {
    pnj::roles(genre).ok()?.get(role).copied()
}

/// La place d'une menace dans l'ordre (faible si elle est inconnue).
fn rang(menace: &str) -> usize {
    pnj::rang(menace).unwrap_or(0)
}

/// Sur 1d10, jusqu'à quelle face une rencontre a lieu dans ce quartier.
pub fn chance(etat: &Monde, quartier: &str, nuit: bool) -> u32 {
    let district = etat
        .quartiers
        .get(quartier)
        .map(|q| q.district.as_str())
        .unwrap_or_default();
    let tendu = monde::dispute(etat, quartier) || monde::domine(etat, district).is_none();
    (if tendu { CHANCE_TENDUE } else { CHANCE_CALME }) + if nuit { FACE_DE_NUIT } else { 0 }
}

/// La menace du PNJ : 1d6 (1-3 faible, 4-5 moyenne, 6 forte), dans les bornes de son rôle, et forte au plus.
pub fn menace(des: &mut Des, genre: &str, role: &str) -> &'static str {
    let r = role_de_pnj(genre, role);
    let borne = |b: Option<&String>, defaut: &str| rang(b.map_or(defaut, String::as_str));
    let jet = des.lancer(6) as usize;
    let tiree = jet
        .checked_sub(1)
        .and_then(|i| MENACES.get(i))
        .copied()
        .unwrap_or(FAIBLE);
    let place = rang(tiree).max(borne(r.and_then(|r| r.min.as_ref()), FAIBLE));
    let place = place
        .min(borne(r.and_then(|r| r.max.as_ref()), FORTE))
        .min(rang(FORTE));
    ORDRE.get(place).copied().unwrap_or(FAIBLE)
}

/// La rencontre du joueur à son entrée dans le quartier où il vient d'arriver ; `None` s'il n'y en a pas (ou si la
/// campagne n'a pas de rencontres). Ordre des dés : 1d10 (y a-t-il une rencontre), [1d6 la famille, sauf pour un
/// joueur recherché], laquelle, puis le PNJ : sexe, [nom], menace, caractère, signe. Une erreur si les noms d'une
/// origine sont épuisés.
pub fn tirer(
    etat: &mut Monde,
    des: &mut Des,
    jour: i64,
    nuit: bool,
) -> Result<Option<Rencontre>, NomImpossible> {
    let Some(mut r) = lire(etat) else {
        return Ok(None);
    };
    let quartier = etat.ici.clone();
    if r.jour == jour || des.lancer(10) > chance(etat, &quartier, nuit) {
        return Ok(None);
    }
    let genre = r.genre.clone();
    let maitre = etat
        .quartiers
        .get(&quartier)
        .map(|q| q.maitre.as_str())
        .unwrap_or_default();
    let cran = monde::reputation(etat, maitre);
    let (famille, entree) = if cran == Reputation::Recherche {
        let traques: Vec<&Entree> = table(&genre, DANGER).iter().filter(|e| e.traque).collect();
        (DANGER, choisir(des, &traques).copied())
    } else {
        let familles = if cran == Reputation::Hostile {
            FAMILLE_HOSTILE
        } else {
            FAMILLE_AU_DE
        };
        let famille = choisir(des, &familles).copied().unwrap_or(SCENE);
        (famille, choisir(des, table(&genre, famille)))
    };
    let Some(entree) = entree else {
        return Ok(None);
    };
    let sexe = choisir(des, &noms::SEXES).copied().unwrap_or(noms::HOMME);
    let nom = if noms::actifs(Some(etat)) {
        noms::tirer(etat, des, sexe, None, false)?
    } else {
        "un inconnu".to_string()
    };
    let menace = menace(des, &genre, &entree.role);
    let (caractere, signe) = pnj::traits(&genre, des).unwrap_or_default();
    let rencontre = Rencontre {
        texte: entree.t.clone(),
        famille: famille.to_string(),
        quartier,
        pnj: PnjDeRencontre {
            nom,
            sexe: sexe.to_string(),
            role: entree.role.clone(),
            menace: menace.to_string(),
            caractere,
            signe,
        },
        offre: entree.offre,
        embuscade: entree.embuscade,
    };
    r.jour = jour;
    r.en_cours = Some(rencontre.clone());
    ecrire(etat, &r);
    Ok(Some(rencontre))
}

/// La rencontre du jour, tant que son PNJ n'a pas été créé et que le joueur n'a pas changé de quartier.
pub fn en_cours(etat: Option<&Monde>) -> Option<Rencontre> {
    let etat = etat?;
    lire(etat)?
        .en_cours
        .filter(|rencontre| rencontre.quartier == etat.ici)
}

/// La rencontre du jour est close : son PNJ est créé.
pub fn clore(etat: &mut Monde) {
    if let Some(mut r) = lire(etat) {
        r.en_cours = None;
        ecrire(etat, &r);
    }
}

/// Ce que le MJ reçoit d'une rencontre.
pub fn decrire(rencontre: &Rencontre) -> VueRencontre {
    let mut texte = consigne(&rencontre.famille).unwrap_or_default().to_string();
    if rencontre.embuscade {
        texte = format!("{texte} {EMBUSCADE}");
    }
    VueRencontre {
        rencontre: rencontre.texte.clone(),
        famille: rencontre.famille.clone(),
        pnj: rencontre.pnj.clone(),
        consigne: format!("{texte} {PNJ_DE_RENCONTRE}"),
    }
}

/// Ce qui cloche dans la bibliothèque des rencontres.
pub fn verifier_tables() -> Vec<String> {
    let b = match charge() {
        Ok(b) => b,
        Err(e) => return vec![e.clone()],
    };
    let mut fautes = Vec::new();
    let attendues: BTreeSet<&str> = FAMILLES.into_iter().collect();
    for (genre, familles) in b {
        if familles.keys().map(String::as_str).collect::<BTreeSet<_>>() != attendues {
            fautes.push(format!(
                "{genre} : familles attendues {}",
                noms::repr_liste(&FAMILLES)
            ));
            continue;
        }
        let textes: Vec<&str> = familles.values().flatten().map(|e| e.t.as_str()).collect();
        if textes.iter().collect::<BTreeSet<_>>().len() != textes.len() {
            fautes.push(format!("{genre} : une rencontre en double"));
        }
        for (famille, liste) in familles {
            if liste.len() != PAR_FAMILLE {
                fautes.push(format!(
                    "{genre} / {famille} : {PAR_FAMILLE} rencontres attendues, {} trouvées",
                    liste.len()
                ));
            }
            for e in liste {
                if role_de_pnj(genre, &e.role).is_none() {
                    fautes.push(format!("{genre} / {famille} : rôle inconnu « {} »", e.role));
                }
                if e.offre && famille != OCCASION {
                    fautes.push(format!(
                        "{genre} / {famille} : seule une occasion ouvre une offre"
                    ));
                }
            }
        }
        let traques = familles
            .get(DANGER)
            .map_or(0, |l| l.iter().filter(|e| e.traque).count());
        if traques < 2 {
            fautes.push(format!(
                "{genre} : au moins deux dangers pour un joueur recherché"
            ));
        }
    }
    fautes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::noms::essais::{imposes, petit};

    /// Le petit monde, avec ses noms et ses rencontres. A est disputé (les Rats sont à côté) ; D est calme, dans
    /// un district que Helix domine.
    fn monde(ici: &str) -> Monde {
        let mut etat = petit();
        etat.ici = ici.to_string();
        noms::installer(&mut etat, "Cyberpunk", "Osaka");
        pnj::installer(&mut etat, "Cyberpunk");
        installer(&mut etat, "Cyberpunk");
        etat
    }

    fn tirer_avec(etat: &mut Monde, des: &[u32], jour: i64, nuit: bool) -> Option<Rencontre> {
        tirer(etat, &mut imposes(des), jour, nuit).unwrap()
    }

    fn changer_reputation(etat: &mut Monde, faction: &str, cran: Reputation) {
        etat.reputation.insert(faction.to_string(), cran);
    }

    #[test]
    fn la_bibliotheque_est_complete() {
        assert_eq!(verifier_tables(), Vec::<String>::new());
    }

    #[test]
    fn la_chance_depend_du_quartier_et_de_l_heure() {
        let etat = monde("A");
        assert_eq!(chance(&etat, "D", false), 2); // calme
        assert_eq!(chance(&etat, "A", false), 4); // disputé
        assert_eq!(chance(&etat, "D", true), 3);
        assert_eq!(chance(&etat, "A", true), 5);
        assert!(actives(Some(&etat)) && !actives(Some(&petit())) && !actives(None));
    }

    #[test]
    fn pas_de_rencontre_au_dessus_du_seuil() {
        let mut etat = monde("D");
        assert_eq!(tirer(&mut etat, &mut Des::truques(&[3]), 1, false), Ok(None));
        assert!(tirer_avec(&mut etat, &[3], 1, true).is_some()); // la nuit ajoute une face
    }

    #[test]
    fn la_famille_se_tire_sur_un_de_a_six() {
        for (de, famille) in [(1, SCENE), (3, SCENE), (4, OCCASION), (5, OCCASION), (6, DANGER)] {
            assert_eq!(
                tirer_avec(&mut monde("A"), &[1, de], 1, false).unwrap().famille,
                famille
            );
        }
    }

    #[test]
    fn une_rencontre_a_son_texte_et_son_pnj() {
        let r = tirer_avec(&mut monde("A"), &[1, 1, 1], 1, false).unwrap();
        assert!(r.texte.starts_with("Un vendeur de nouilles ambulant") && r.quartier == "A");
        assert_eq!(
            r.pnj,
            PnjDeRencontre {
                nom: "Haruto Sato".into(),
                sexe: "homme".into(),
                role: "commerçant".into(),
                menace: "faible".into(),
                caractere: "méfiant".into(),
                signe: "un œil cybernétique qui ne cligne pas".into(),
            }
        );
    }

    #[test]
    fn une_seule_rencontre_par_jour() {
        let mut etat = monde("A");
        assert!(tirer_avec(&mut etat, &[1], 1, false).is_some());
        // aucun dé n'est lancé
        assert_eq!(tirer(&mut etat, &mut Des::truques(&[]), 1, false), Ok(None));
        assert!(tirer_avec(&mut etat, &[1], 2, false).is_some());
    }

    #[test]
    fn chez_une_faction_hostile_le_danger_prend_une_face_de_plus() {
        let mut etat = monde("A");
        changer_reputation(&mut etat, "Lames", Reputation::Hostile);
        assert_eq!(tirer_avec(&mut etat, &[1, 5], 1, false).unwrap().famille, DANGER);
        assert_eq!(
            tirer_avec(&mut etat, &[1, 4], 2, false).unwrap().famille,
            OCCASION
        );
    }

    #[test]
    fn recherche_c_est_toujours_un_controle_ou_une_traque() {
        let mut etat = monde("A");
        changer_reputation(&mut etat, "Lames", Reputation::Recherche);
        // pas de dé de famille : le suivant choisit la rencontre
        let premier = tirer_avec(&mut etat, &[1, 1], 1, false).unwrap();
        let second = tirer_avec(&mut etat, &[1, 2], 2, false).unwrap();
        assert_eq!(
            (premier.famille.as_str(), second.famille.as_str()),
            (DANGER, DANGER)
        );
        assert!(premier.texte.starts_with("Une patrouille t'arrête") && premier.pnj.role == "policier");
        assert!(second.texte.starts_with("Des hommes de main du quartier") && second.pnj.role == "tueur");
    }

    #[test]
    fn la_menace_du_pnj_ne_depasse_pas_forte_ni_les_bornes_du_role() {
        let tirer = |de: u32, role: &str| menace(&mut Des::truques(&[de]), "Cyberpunk", role);
        assert_eq!(tirer(6, "tueur"), FORTE);
        assert_eq!(tirer(6, "passant"), FAIBLE);
        assert_eq!(tirer(4, "voyou"), MOYENNE);
    }

    #[test]
    fn ce_que_le_mj_recoit() {
        // un danger, la cinquième : l'embuscade
        let r = tirer_avec(&mut monde("A"), &[1, 6, 5], 1, false).unwrap();
        let vue = decrire(&r);
        assert!(vue.famille == DANGER && vue.rencontre.starts_with("Une embuscade"));
        assert!(vue.consigne.contains("outil embuscade") && vue.consigne.contains("« rencontre » à vrai"));
        let scene = tirer_avec(&mut monde("A"), &[1, 1], 1, false).unwrap();
        assert!(decrire(&scene).consigne.contains("continuer son chemin"));
    }

    #[test]
    fn la_rencontre_en_cours_s_efface_quand_le_joueur_change_de_quartier() {
        let mut etat = monde("A");
        tirer_avec(&mut etat, &[1], 1, false);
        assert_eq!(en_cours(Some(&etat)).unwrap().quartier, "A");
        etat.ici = "B".to_string();
        assert_eq!(en_cours(Some(&etat)), None);
        assert_eq!(en_cours(Some(&petit())), None);
        etat.ici = "A".to_string();
        clore(&mut etat);
        assert_eq!(en_cours(Some(&etat)), None);
    }

    #[test]
    fn le_json_d_une_rencontre_est_celui_du_python() {
        // une occasion, la deuxième : le fixer qui a un travail
        let mut etat = monde("A");
        let r = tirer_avec(&mut etat, &[1, 4, 2], 1, false).unwrap();
        assert!(r.offre && !r.embuscade);
        assert_eq!(
            serde_json::to_string(etat.autres.get("rencontres").unwrap()).unwrap(),
            JSON_OCCASION
        );
        assert_eq!(serde_json::to_string(&decrire(&r)).unwrap(), VUE_OCCASION);
    }

    // Les valeurs attendues viennent du moteur Python de la 0.3, avec les mêmes graines :
    //   etat = monde(); des = Des(graine) ; pour chaque jour de 1 à 40 : le joueur entre dans le quartier suivant
    //   (A, B, C, D, A…), la nuit un jour sur trois, et rencontres.tirer(etat, des, jour, nuit).

    fn quarante_jours(graine: i128, reputations: &[(&str, Reputation)]) -> (Vec<String>, Monde, Des) {
        let mut etat = monde("A");
        for (faction, cran) in reputations {
            changer_reputation(&mut etat, faction, *cran);
        }
        let mut des = Des::avec_graine(graine);
        let quartiers = ["A", "B", "C", "D"];
        let mut vues = Vec::new();
        for jour in 1..=40i64 {
            let ici = quartiers[(jour as usize - 1) % 4];
            etat.ici = ici.to_string();
            let r = tirer(&mut etat, &mut des, jour, jour % 3 == 0).unwrap();
            if let Some(r) = r {
                let debut: String = r.texte.chars().take(24).collect();
                vues.push(format!(
                    "{jour} {ici} {} « {debut} » {} ({})",
                    r.famille, r.pnj.nom, r.pnj.menace
                ));
            }
        }
        (vues, etat, des)
    }

    #[test]
    fn la_graine_7_tire_les_memes_rencontres_que_python() {
        let (vues, etat, mut des) = quarante_jours(7, &[]);
        assert_eq!(vues, ATTENDU_7);
        assert_eq!(
            serde_json::to_string(etat.autres.get("rencontres").unwrap()).unwrap(),
            DERNIERE_7
        );
        assert_eq!(des.d100(), D100_APRES_7);
    }

    #[test]
    fn la_graine_55_tire_les_memes_rencontres_que_python_chez_des_hostiles() {
        let (vues, _, mut des) = quarante_jours(
            55,
            &[("Rats", Reputation::Hostile), ("Helix", Reputation::Recherche)],
        );
        assert_eq!(vues, ATTENDU_55);
        assert_eq!(des.d100(), D100_APRES_55);
    }

    const JSON_OCCASION: &str = r#"{"genre":"Cyberpunk","jour":1,"en_cours":{"texte":"Un fixer que tu ne connais pas a entendu parler de toi et a un travail à proposer.","famille":"occasion","quartier":"A","pnj":{"nom":"Haruto Sato","sexe":"homme","role":"fixer","menace":"faible","caractere":"méfiant","signe":"un œil cybernétique qui ne cligne pas"},"offre":true}}"#;

    const VUE_OCCASION: &str = r#"{"rencontre":"Un fixer que tu ne connais pas a entendu parler de toi et a un travail à proposer.","famille":"occasion","pnj":{"nom":"Haruto Sato","sexe":"homme","role":"fixer","menace":"faible","caractere":"méfiant","signe":"un œil cybernétique qui ne cligne pas"},"consigne":"Une occasion : présente-la, sans rien promettre de plus. Le joueur peut passer son chemin. S'il entre en scène, crée-le avec creer_pnj et « rencontre » à vrai : son nom, son rôle et sa menace sont déjà fixés."}"#;

    const ATTENDU_7: [&str; 11] = [
        "2 B occasion « Un livreur blessé te ten » Samir Jaziri (faible)",
        "4 D scène « Une patrouille contrôle  » Naomi Takahashi (moyenne)",
        "6 B scène « Une file d'attente s'éti » Pablo Delgado (faible)",
        "9 A occasion « Une rumeur court sur le  » César Navarro (faible)",
        "14 B occasion « Un fixer que tu ne conna » Rafael Guerrero (forte)",
        "21 A scène « Un prêcheur de rue annon » César Mendoza (faible)",
        "24 D scène « Un musicien joue sur un  » Chiyo Watanabe (faible)",
        "25 A occasion « Un gamin a vu quelque ch » Na-yeon Hong (faible)",
        "26 B scène « Quelqu'un te dévisage, s » Aoi Kato (faible)",
        "30 B occasion « Un technicien solde du m » Javier Guerrero (faible)",
        "36 D scène « Un cadre égaré cherche s » Inès Nasser (moyenne)",
    ];

    const DERNIERE_7: &str = r#"{"genre":"Cyberpunk","jour":36,"en_cours":{"texte":"Un cadre égaré cherche son chemin et serre sa mallette contre lui.","famille":"scène","quartier":"D","pnj":{"nom":"Inès Nasser","sexe":"femme","role":"cadre","menace":"moyenne","caractere":"patient à l'excès","signe":"des bottes à semelles magnétiques"}}}"#;

    const D100_APRES_7: u32 = 20;

    const ATTENDU_55: [&str; 14] = [
        "1 A scène « Une gamine vend des puce » Sakura Kato (faible)",
        "10 B danger « Une embuscade : on t'att » Kazuki Sato (moyenne)",
        "11 C occasion « Un portefeuille est tomb » Reda Belkacem (faible)",
        "12 D danger « Des hommes de main du qu » Rin Okabe (faible)",
        "14 B scène « Un cadre égaré cherche s » Hiroshi Kato (moyenne)",
        "17 A danger « Un garde nerveux te pren » Ximena López (moyenne)",
        "18 B danger « Une embuscade : on t'att » Yu-na Jung (faible)",
        "22 B occasion « Un médecin de rue cherch » Keiko Nakamura (moyenne)",
        "25 A danger « Une embuscade : on t'att » Jiro Okabe (faible)",
        "26 B scène « Un technicien répare un  » Damien Lambert (moyenne)",
        "30 B danger « Un pickpocket tente sa c » Rachid Jaziri (moyenne)",
        "31 C danger « Trois voyous barrent la  » Luis Castillo (faible)",
        "33 A occasion « Un portefeuille est tomb » Reiko Sato (faible)",
        "37 A occasion « Un livreur blessé te ten » Jeanne Dubois (faible)",
    ];

    const D100_APRES_55: u32 = 10;
}
