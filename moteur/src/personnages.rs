//! Les personnages prêts (prédéfinis) : préparés à l'avance par le joueur, hors campagne, pour un genre.
//!
//! Un personnage prêt est créé (REGLES.md 5) avec les métiers et l'équipement de base du genre, tels que la
//! bibliothèque les donne. Il est rangé dans le dossier `personnages` du dossier des données, un fichier par
//! personnage. Quand une campagne de ce genre commence avec lui, le générateur garde son métier dans l'univers, et
//! son équipement prend les noms que le cadre lui a donnés. Kaito, le Netrunner de la démo, est livré avec le jeu.
//! Un personnage d'une campagne terminée peut rejoindre les personnages prêts, à l'expérience gagnée
//! (REGLES.md 14.11).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use serde_json::{Value, json};
use thiserror::Error;

use crate::bibliotheque;
use crate::campagne::{ecrire_atomique, lire_texte, nom_valide};
use crate::console::Console;
use crate::creation::{
    Brouillon, Etape, EtapeInvalide, proposer_chiffres, proposer_domaines, proposer_equipement,
};
use crate::creation_texte::{ErreurGuide, Guide};
use crate::generateur::{ErreurGenerateur, choix_par_defaut, generer, texte_python};
use crate::hasard::Hasard;
use crate::llm::Discuter;
use crate::personnage::{Caracteristique, DEBUTANT, Dict, Personnage};
use crate::univers::Univers;

/// Les cases de l'équipement qui portent un objet du catalogue.
pub const CASES: [&str; 4] = ["arme", "armure", "implant", "vehicule"];

/// Ce qui peut empêcher de préparer ou de ranger un personnage prêt.
#[derive(Debug, Error)]
pub enum ErreurPersonnages {
    #[error(transparent)]
    Generateur(#[from] ErreurGenerateur),
    #[error(transparent)]
    Etape(#[from] EtapeInvalide),
    #[error(transparent)]
    Guide(#[from] ErreurGuide),
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Le dossier des personnages prêts, dans le dossier des données.
pub fn dossier(donnees: &Path) -> PathBuf {
    donnees.join("personnages")
}

/// Un personnage prêt.
#[derive(Debug, Clone, PartialEq)]
pub struct Predefini {
    pub genre: String,
    /// Son nom dans la bibliothèque.
    pub parcours: String,
    /// caracteristiques, points_parcours, points_personnels, domaines, equipement, roleplay (et cran).
    pub fiche: Dict,
    /// `None` : livré avec le jeu, on ne le supprime pas.
    pub fichier: Option<PathBuf>,
}

impl Predefini {
    fn roleplay(&self) -> Option<&Dict> {
        self.fiche.get("roleplay").and_then(Value::as_object)
    }

    /// Son nom.
    pub fn nom(&self) -> String {
        self.roleplay()
            .and_then(|r| r.get("nom"))
            .map(|n| texte_python(Some(n)))
            .unwrap_or_default()
    }

    /// Son expérience de départ (débutant si la fiche ne la dit pas).
    pub fn cran(&self) -> String {
        self.fiche
            .get("cran")
            .map_or_else(|| DEBUTANT.to_string(), |c| texte_python(Some(c)))
    }

    /// La ligne qui le présente dans la liste des personnages prêts.
    pub fn titre(&self) -> String {
        let sexe = self
            .roleplay()
            .and_then(|r| r.get("sexe"))
            .filter(|s| crate::commerce::vrai(Some(s)))
            .map(|s| format!("{}, ", texte_python(Some(s))))
            .unwrap_or_default();
        let cran = self.cran();
        let cran = if cran == DEBUTANT {
            String::new()
        } else {
            format!(", {cran}")
        };
        let livre = if self.fichier.is_some() {
            ""
        } else {
            " · livré avec le jeu"
        };
        format!(
            "{} — {sexe}{} ({}){cran}{livre}",
            self.nom(),
            self.parcours,
            self.genre
        )
    }
}

/// Kaito, le Netrunner de la démo (REGLES.md 5), livré avec le jeu.
pub fn kaito() -> Predefini {
    let fiche = json!({
        "caracteristiques": {"force": 35, "constitution": 45, "dexterite": 60, "intelligence": 75, "volonte": 50,
                             "presence": 35},
        "points_parcours": {"Technologie": 70, "Investigation": 45, "Sécurité": 50, "Perception": 25,
                            "Discrétion": 30, "Artisanat": 40, "Tromperie": 25, "Esquive": 15},
        "points_personnels": {"Armes à distance": 30, "Esquive": 5, "Pilotage": 20, "Perspicacité": 30,
                              "Athlétisme": 15},
        "domaines": [],
        "equipement": {"arme": "Pistolet silencieux", "armure": "Veste renforcée", "implant": "Neuroport",
                       "vehicule": null, "objets": ["deck", "fausse identité numérique"]},
        "roleplay": {"nom": "Kaito", "motivation": "Effacer sa dette envers une corpo",
                     "lien": "Sa petite sœur Hana, sa seule famille", "defaut": "Fait trop confiance aux machines",
                     "sexe": "homme"},
    });
    Predefini {
        genre: "Cyberpunk".to_string(),
        parcours: "Netrunner".to_string(),
        fiche: fiche.as_object().cloned().unwrap_or_default(),
        fichier: None,
    }
}

/// L'univers du genre tel que la bibliothèque le donne, sans cadre : celui où l'on prépare un personnage.
pub fn univers_de_base(genre: &str) -> Result<Univers, ErreurGenerateur> {
    let bibliotheque = bibliotheque::charger()?;
    let choix = choix_par_defaut(bibliotheque, genre, "", "", None)?;
    let donnees = generer(bibliotheque, &choix)?;
    Ok(Univers::depuis_json(&Value::Object(donnees), false)?)
}

fn points(points: &IndexMap<String, i32>) -> Value {
    Value::Object(points.iter().map(|(c, v)| (c.clone(), Value::from(*v))).collect())
}

/// Range un personnage créé dans l'univers de base du genre. Deux personnages du même nom ne s'écrasent pas.
pub fn enregistrer(brouillon: &Brouillon, genre: &str, donnees: &Path) -> io::Result<Predefini> {
    let b = brouillon;
    let mut fiche = Dict::new();
    fiche.insert(
        "caracteristiques".into(),
        Value::Object(
            b.caracteristiques
                .iter()
                .map(|(c, v)| (c.valeur().to_string(), Value::from(*v)))
                .collect(),
        ),
    );
    fiche.insert("points_parcours".into(), points(&b.points_parcours));
    fiche.insert("points_personnels".into(), points(&b.points_personnels));
    fiche.insert(
        "domaines".into(),
        Value::from(
            b.domaines
                .iter()
                .map(|d| Value::from(d.as_str()))
                .collect::<Vec<_>>(),
        ),
    );
    fiche.insert("equipement".into(), Value::Object(b.equipement.clone()));
    fiche.insert(
        "roleplay".into(),
        Value::Object(
            b.roleplay
                .iter()
                .map(|(k, v)| (k.clone(), Value::from(v.as_str())))
                .collect(),
        ),
    );
    fiche.insert("cran".into(), Value::from(b.cran.as_str()));
    let dossier = dossier(donnees);
    fs::create_dir_all(&dossier)?;
    let nom = b.roleplay.get("nom").map_or("", String::as_str);
    let base = nom_valide(nom).unwrap_or_else(|| "personnage".to_string());
    let mut numero = 1;
    let mut chemin = dossier.join(format!("{base}.json"));
    while chemin.exists() {
        numero += 1;
        chemin = dossier.join(format!("{base}-{numero}.json"));
    }
    let mut ecrit = Dict::new();
    ecrit.insert("genre".into(), Value::from(genre));
    ecrit.insert("parcours".into(), Value::from(b.parcours.as_str()));
    ecrit.extend(fiche.clone());
    let texte = serde_json::to_string_pretty(&ecrit).map_err(io::Error::other)?;
    ecrire_atomique(&chemin, &texte)?;
    Ok(Predefini {
        genre: genre.to_string(),
        parcours: b.parcours.clone(),
        fiche,
        fichier: Some(chemin),
    })
}

/// Range parmi les personnages prêts celui d'une campagne terminée, à l'expérience donnée (REGLES.md 14.11) : le
/// même métier, le même nom, la même personnalité, refait avec les chiffres de ce cran. `None` si son métier
/// n'existe pas dans l'univers de base du genre (un métier propre au cadre).
pub fn garder(
    perso: &Personnage,
    univers: &Univers,
    cran_de_depart: &str,
    hasard: &mut Hasard,
    donnees: &Path,
) -> Result<Option<Predefini>, ErreurPersonnages> {
    let base = univers_de_base(&univers.genre)?;
    let parcours = univers
        .origines
        .get(&perso.parcours)
        .cloned()
        .unwrap_or_else(|| perso.parcours.clone());
    if !base.parcours.contains_key(&parcours) {
        return Ok(None);
    }
    let mut b = Brouillon::au_cran(&base, cran_de_depart);
    proposer_chiffres(&mut b, hasard, Some(&parcours))?;
    let mut roleplay: IndexMap<String, String> = [
        ("nom", &perso.nom),
        ("motivation", &perso.motivation),
        ("lien", &perso.lien),
        ("defaut", &perso.defaut),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.clone()))
    .collect();
    if !perso.allure.is_empty() {
        roleplay.insert("allure".into(), perso.allure.clone());
    }
    if !perso.sexe.is_empty() {
        roleplay.insert("sexe".into(), perso.sexe.clone());
    }
    b.fixer(Etape::Roleplay(roleplay))?;
    Ok(Some(enregistrer(&b, &univers.genre, donnees)?))
}

/// Un fichier de personnage prêt, relu ; `None` s'il est abîmé.
fn relire(chemin: &Path) -> Option<Predefini> {
    let texte = lire_texte(chemin).ok()?;
    let mut d = match serde_json::from_str::<Value>(&texte).ok()? {
        Value::Object(d) => d,
        _ => return None,
    };
    let genre = d.shift_remove("genre")?.as_str()?.to_string();
    let parcours = d.shift_remove("parcours")?.as_str()?.to_string();
    // la fiche a bien un nom
    d.get("roleplay")?.as_object()?.get("nom")?;
    Some(Predefini {
        genre,
        parcours,
        fiche: d,
        fichier: Some(chemin.to_path_buf()),
    })
}

/// Kaito, puis les personnages du joueur, par nom de fichier ; ceux d'un seul genre si on le donne. Un fichier abîmé
/// est ignoré.
pub fn lister(donnees: &Path, genre: Option<&str>) -> Vec<Predefini> {
    let mut trouves = vec![kaito()];
    let dossier = dossier(donnees);
    let mut fichiers: Vec<PathBuf> = fs::read_dir(&dossier)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        })
        .collect();
    // l'ordre des chemins sous Windows : sans tenir compte de la casse
    fichiers.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    trouves.extend(fichiers.iter().filter_map(|chemin| relire(chemin)));
    trouves
        .into_iter()
        .filter(|p| genre.is_none_or(|g| p.genre == g))
        .collect()
}

/// Crée un personnage dans l'univers de base d'un genre, puis le range. `mj` : le serveur du LLM et son budget,
/// s'il est disponible et si le joueur le veut : c'est lui qui propose le nom et la personnalité. `None` si la
/// création est abandonnée (la console le dit). Charger le MJ reste au jeu.
pub fn creer(
    donnees: &Path,
    genre: &str,
    cran_de_depart: &str,
    mj: Option<(&dyn Discuter, Option<u32>)>,
    console: &mut dyn Console,
) -> Result<Option<Predefini>, ErreurPersonnages> {
    let univers = univers_de_base(genre)?;
    let compose = {
        let mut guide = Guide::new(&univers, console);
        guide.cran = cran_de_depart.to_string();
        if let Some((serveur, budget)) = mj {
            guide.serveur = Some(serveur);
            guide.budget = budget;
        }
        guide.composer()
    };
    let brouillon = match compose {
        Ok(b) => b,
        Err(ErreurGuide::Abandon) => {
            console
                .sortie("Création abandonnée.")
                .map_err(ErreurGuide::from)?;
            return Ok(None);
        }
        Err(erreur) => return Err(erreur.into()),
    };
    let pret = enregistrer(&brouillon, genre, donnees)?;
    console
        .sortie(&format!(
            "\n{} est prêt : tu pourras le prendre en lançant une nouvelle campagne de {genre}.",
            pret.nom()
        ))
        .map_err(ErreurGuide::from)?;
    Ok(Some(pret))
}

/// Supprime un personnage prêt (sans effet sur celui livré avec le jeu).
pub fn supprimer(predefini: &Predefini) -> io::Result<()> {
    match &predefini.fichier {
        Some(fichier) => match fs::remove_file(fichier) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            autre => autre,
        },
        None => Ok(()),
    }
}

fn points_de(fiche: &Dict, cle: &str) -> IndexMap<String, i32> {
    fiche
        .get(cle)
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .map(|(c, v)| (c.clone(), crate::personnage::entier(Some(v))))
        .collect()
}

/// Le personnage prêt, posé dans l'univers d'une campagne. Son métier et son équipement prennent les noms que le
/// cadre leur a donnés ; ce que le cadre a retiré est reproposé, et les notes le disent. Rend [`EtapeInvalide`]
/// s'il ne peut pas y vivre (métier absent, magie sans magie…).
pub fn brouillon_dans<'a>(
    univers: &'a Univers,
    predefini: &Predefini,
    hasard: &mut Hasard,
) -> Result<(Brouillon<'a>, Vec<String>), EtapeInvalide> {
    let f = &predefini.fiche;
    let local = |nom: &str| univers.nom_local(nom).to_string();
    let mut notes = Vec::new();
    let mut b = Brouillon::au_cran(univers, &predefini.cran());
    b.fixer(Etape::Parcours(local(&predefini.parcours)))?;
    let caracteristiques: IndexMap<Caracteristique, i32> = f
        .get("caracteristiques")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(c, v)| {
            Some((
                Caracteristique::depuis_valeur(c)?,
                crate::personnage::entier(Some(v)),
            ))
        })
        .collect();
    b.fixer(Etape::Caracteristiques(caracteristiques))?;
    b.fixer(Etape::PointsParcours(points_de(f, "points_parcours")))?;
    b.fixer(Etape::PointsPersonnels(points_de(f, "points_personnels")))?;
    let domaines: Vec<String> = f
        .get("domaines")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|d| texte_python(Some(d)))
        .collect();
    if b.fixer(Etape::Domaines(domaines)).is_err() {
        let proposes = proposer_domaines(&b, hasard);
        b.fixer(Etape::Domaines(proposes))?;
        let lisibles = if b.domaines.is_empty() {
            "aucun".to_string()
        } else {
            b.domaines.join(", ")
        };
        notes.push(format!("Ses domaines de magie n'existent pas ici : {lisibles}."));
    }
    let mut equipement = f
        .get("equipement")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for case in CASES {
        if crate::commerce::vrai(equipement.get(case))
            && let Some(nom) = equipement.get(case).and_then(Value::as_str)
        {
            let nouveau = local(nom);
            equipement.insert(case.into(), Value::from(nouveau));
        }
    }
    if crate::commerce::vrai(equipement.get("pieces")) {
        let pieces: Vec<Value> = equipement
            .get("pieces")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|p| Value::from(local(&texte_python(Some(p)))))
            .collect();
        equipement.insert("pieces".into(), Value::Array(pieces));
    }
    if b.fixer(Etape::Equipement(equipement)).is_err() {
        let propose = proposer_equipement(&b, hasard);
        b.fixer(Etape::Equipement(propose))?;
        notes.push(
            "Son équipement ne colle pas à ce cadre : il a été reproposé dans les listes de son métier."
                .to_string(),
        );
    }
    let roleplay: IndexMap<String, String> = f
        .get("roleplay")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .map(|(k, v)| (k.clone(), texte_python(Some(v))))
        .collect();
    b.fixer(Etape::Roleplay(roleplay))?;
    b.finaliser()?; // le moteur refait toutes les vérifications
    Ok((b, notes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campagne::essai::DossierTemporaire;
    use crate::console::ConsoleScriptee;
    use crate::creation::tests::roleplay;
    use crate::creation::tout_proposer;
    use crate::generateur::tests::empreinte_fichier;
    use crate::personnage::AGUERRI;

    fn yuki<'a>(univers: &'a Univers, parcours: &str) -> Brouillon<'a> {
        let mut b = Brouillon::new(univers);
        proposer_chiffres(&mut b, &mut Hasard::avec_graine(3), Some(parcours)).unwrap();
        b.fixer(Etape::Roleplay(roleplay(&[("sexe", "femme")]))).unwrap();
        b
    }

    fn noms(liste: &[Predefini]) -> Vec<String> {
        liste.iter().map(Predefini::nom).collect()
    }

    // --- test_personnages.py ---

    #[test]
    fn enregistrer_et_relire() {
        let donnees = DossierTemporaire::new();
        let donnees = donnees.chemin();
        let cyberpunk = univers_de_base("Cyberpunk").unwrap();
        assert!(lister(donnees, None) == [kaito()] && kaito().titre().contains("livré avec le jeu"));
        let pret = enregistrer(&yuki(&cyberpunk, "Solo"), "Cyberpunk", donnees).unwrap();
        let autre = enregistrer(&yuki(&cyberpunk, "Solo"), "Cyberpunk", donnees).unwrap(); // même nom : un autre fichier
        let nom_de = |p: &Predefini| {
            p.fichier
                .as_ref()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        };
        assert_eq!(
            (nom_de(&pret), nom_de(&autre)),
            ("yuki-sato.json".into(), "yuki-sato-2.json".into())
        );
        // le même fichier que la 0.3
        assert_eq!(
            empreinte_fichier(pret.fichier.as_ref().unwrap()),
            "d080fc5ed190cc793e301af3ae75a306adc824303be123ba4c6ca6f889fff404"
        );
        fs::write(dossier(donnees).join("abime.json"), "{").unwrap();
        let relus = lister(donnees, Some("Cyberpunk"));
        assert_eq!(noms(&relus), ["Kaito", "Yuki Sato", "Yuki Sato"]);
        assert!(lister(donnees, Some("Fantasy")).is_empty());
        assert_eq!(relus[1].titre(), "Yuki Sato — femme, Solo (Cyberpunk)");
        assert_eq!(relus[1].fiche, pret.fiche);
        supprimer(&relus[1]).unwrap();
        supprimer(&kaito()).unwrap(); // sans effet : il est livré avec le jeu
        assert_eq!(noms(&lister(donnees, None)), ["Kaito", "Yuki Sato"]);
    }

    #[test]
    fn poser_un_personnage_dans_un_univers() {
        let cyberpunk = univers_de_base("Cyberpunk").unwrap();
        let (brouillon, notes) = brouillon_dans(&cyberpunk, &kaito(), &mut Hasard::avec_graine(0)).unwrap();
        let (perso, depart) = brouillon.finaliser().unwrap();
        assert!(
            notes.is_empty()
                && perso.nom == "Kaito"
                && perso.parcours == "Netrunner"
                && perso.sexe == "homme"
        );
        assert_eq!(depart.unwrap().arme.as_deref(), Some("Pistolet silencieux"));
        assert_eq!(perso.objets, ["deck", "fausse identité numérique"]);
        // Un cadre qui a renommé son métier et son arme : le personnage les retrouve sous leur nouveau nom
        let mut renomme = cyberpunk.clone();
        let nouveau = |p: &String| {
            if p == "Netrunner" {
                "Plongeur".to_string()
            } else {
                p.clone()
            }
        };
        renomme.parcours = cyberpunk
            .parcours
            .iter()
            .map(|(p, c)| (nouveau(p), c.clone()))
            .collect();
        renomme.equipements = cyberpunk
            .equipements
            .iter()
            .map(|(p, e)| {
                let mut e = e.clone();
                if p == "Netrunner" {
                    for arme in e["armes"].as_array_mut().unwrap() {
                        if arme == "Pistolet silencieux" {
                            *arme = json!("Type-9 muet");
                        }
                    }
                }
                (nouveau(p), e)
            })
            .collect();
        for arme in &mut renomme.armes {
            if arme.nom == "Pistolet silencieux" {
                arme.nom = "Type-9 muet".into();
            }
        }
        renomme.origines = [("Plongeur", "Netrunner"), ("Type-9 muet", "Pistolet silencieux")]
            .into_iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        let (brouillon, notes) = brouillon_dans(&renomme, &kaito(), &mut Hasard::avec_graine(0)).unwrap();
        assert!(notes.is_empty() && brouillon.parcours == "Plongeur");
        assert_eq!(brouillon.equipement["arme"], "Type-9 muet");
        // Une arme que le cadre a retirée : l'équipement est reproposé, et on le dit
        let mut retiree = kaito();
        retiree.fiche["equipement"]["arme"] = json!("Canon orbital");
        let (brouillon, notes) = brouillon_dans(&cyberpunk, &retiree, &mut Hasard::avec_graine(1)).unwrap();
        assert_eq!(notes.len(), 1);
        let armes = cyberpunk.equipements["Netrunner"]["armes"].as_array().unwrap();
        assert!(armes.contains(&brouillon.equipement["arme"]));
        let fantasy = univers_de_base("Fantasy").unwrap();
        let erreur = brouillon_dans(&fantasy, &kaito(), &mut Hasard::avec_graine(0)).unwrap_err();
        assert!(erreur.to_string().contains("Parcours inconnu"));
    }

    #[test]
    fn creer_sans_le_mj_puis_abandonner() {
        // Ce que le menu des personnages fait faire au moteur (le menu lui-même vit dans le jeu).
        let donnees = DossierTemporaire::new();
        let donnees = donnees.chemin();
        // une Solo sans le MJ : « tout », femme, les quatre lignes, pas d'allure, valider
        let mut console = ConsoleScriptee::new(&[
            "tout",
            "f",
            "Yuki Sato",
            "Sa dette",
            "Sa mère",
            "Curieuse",
            "",
            "",
        ]);
        let pret = creer(donnees, "Cyberpunk", DEBUTANT, None, &mut console)
            .unwrap()
            .unwrap();
        assert!(pret.nom() == "Yuki Sato" && console.texte().contains("Yuki Sato est prêt"));
        assert_eq!(noms(&lister(donnees, None)), ["Kaito", "Yuki Sato"]);
        let mut console = ConsoleScriptee::new(&["q"]);
        assert!(
            creer(donnees, "Cyberpunk", DEBUTANT, None, &mut console)
                .unwrap()
                .is_none()
        );
        assert!(console.dits.contains(&"Création abandonnée.".to_string()));
        assert_eq!(lister(donnees, None).len(), 2);
    }

    // --- test_trame.py : un personnage prêt garde son cran ---

    #[test]
    fn un_personnage_pret_garde_son_cran() {
        let donnees = DossierTemporaire::new();
        let donnees = donnees.chemin();
        let base = univers_de_base("Cyberpunk").unwrap();
        let mut b = tout_proposer(
            &base,
            None,
            None,
            &mut Hasard::avec_graine(2),
            Some("Solo"),
            AGUERRI,
        )
        .unwrap();
        let mut r = roleplay(&[]);
        r.shift_remove("allure");
        b.fixer(Etape::Roleplay(r)).unwrap();
        let pret = enregistrer(&b, "Cyberpunk", donnees).unwrap();
        let relu = lister(donnees, Some("Cyberpunk"))
            .into_iter()
            .find(|p| p.fichier.is_some())
            .unwrap();
        assert!(relu.cran() == AGUERRI && relu.titre().contains("aguerri") && kaito().cran() == DEBUTANT);
        let neo_tokyo = crate::univers::tests::cyberpunk();
        let (brouillon, notes) = brouillon_dans(&neo_tokyo, &relu, &mut Hasard::avec_graine(1)).unwrap();
        let (perso, _) = brouillon.finaliser().unwrap();
        assert!(perso.cran == AGUERRI && notes.is_empty());
        assert_eq!(brouillon.equipement["pieces"], pret.fiche["equipement"]["pieces"]);
    }

    #[test]
    fn garder_le_personnage_d_une_campagne_terminee() {
        let donnees = DossierTemporaire::new();
        let donnees = donnees.chemin();
        let mut univers = univers_de_base("Cyberpunk").unwrap();
        let mut perso = brouillon_dans(&univers, &kaito(), &mut Hasard::avec_graine(0))
            .unwrap()
            .0
            .finaliser()
            .unwrap()
            .0;
        // son métier a été renommé par le cadre : il retrouve celui de la bibliothèque
        perso.parcours = "Plongeur".into();
        univers.origines.insert("Plongeur".into(), "Netrunner".into());
        let garde = garder(&perso, &univers, AGUERRI, &mut Hasard::avec_graine(4), donnees)
            .unwrap()
            .unwrap();
        assert!(garde.parcours == "Netrunner" && garde.cran() == AGUERRI && garde.nom() == "Kaito");
        assert_eq!(garde.fiche["roleplay"]["sexe"], "homme");
        perso.parcours = "Métier du cadre".into();
        assert!(
            garder(&perso, &univers, AGUERRI, &mut Hasard::avec_graine(4), donnees)
                .unwrap()
                .is_none()
        );
    }
}
