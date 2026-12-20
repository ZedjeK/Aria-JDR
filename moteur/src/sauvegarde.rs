//! La sauvegarde d'une partie en JSON : le personnage, son univers, son équipement et le moment.
//!
//! Une sauvegarde contient tout l'univers, pour rester jouable même si son fichier d'origine change ou disparaît (un
//! univers généré par le LLM n'a pas d'autre copie). Le JSON est celui de la 0.3 (format 1) : les sauvegardes des
//! deux versions se relisent l'une l'autre.

use std::fs;
use std::io;
use std::path::Path;

use serde::Deserialize;
use serde_json::{Map, Value};
use thiserror::Error;

use crate::campagne::{ecrire_atomique, lire_texte};
use crate::personnage::{Dict, Personnage};
use crate::reprise::CombatGarde;
use crate::temps::{Moment, Periode};
use crate::univers::Univers;

/// À augmenter si la structure des sauvegardes change.
pub const FORMAT: i64 = 1;

/// Le fichier de sauvegarde est illisible ou d'un format inconnu.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct SauvegardeInvalide(pub String);

/// Une partie en cours, telle qu'elle se sauvegarde.
#[derive(Debug, Clone, PartialEq)]
pub struct Partie {
    pub personnage: Personnage,
    pub univers: Univers,
    pub moment: Moment,
    /// Les noms des armes de l'univers que le perso possède.
    pub armes: Vec<String>,
    pub arme_en_main: Option<String>,
    pub armure: Option<String>,
    /// Le véhicule du perso, avec sa structure du moment (voir `Engin::vers_json`).
    pub vehicule: Option<Dict>,
    /// La carte, les factions, la réputation (voir `monde`), gardées en JSON et relues en `Monde` par ceux qui s'en
    /// servent ; `None` : une campagne d'avant le monde.
    pub monde: Option<Dict>,
    /// Le combat à pied en cours quand la partie s'est arrêtée, tel qu'au début du dernier tour du joueur
    /// (REGLES.md 7.8) ; la fiche du personnage est alors celle du même moment. Absent sinon, comme dans la 0.3.
    pub combat: Option<CombatGarde>,
}

impl Partie {
    /// Une partie qui commence : jour 1, le matin, sans arme, armure, véhicule ni monde.
    pub fn nouvelle(personnage: Personnage, univers: Univers) -> Self {
        Self {
            personnage,
            univers,
            moment: Moment::new(1, Periode::Matin),
            armes: Vec::new(),
            arme_en_main: None,
            armure: None,
            vehicule: None,
            monde: None,
            combat: None,
        }
    }

    /// La partie en JSON (`partie_vers_dict`) : `vehicule` seulement s'il y en a un (non vide), `monde` dès qu'il
    /// existe.
    pub fn vers_json(&self) -> Value {
        let mut d = Map::new();
        d.insert("format".into(), Value::from(FORMAT));
        d.insert("personnage".into(), self.personnage.vers_json());
        d.insert("univers".into(), self.univers.vers_json());
        d.insert(
            "moment".into(),
            serde_json::to_value(self.moment).unwrap_or(Value::Null),
        );
        d.insert(
            "armes".into(),
            Value::Array(self.armes.iter().map(|a| Value::from(a.as_str())).collect()),
        );
        d.insert("arme_en_main".into(), texte_ou_null(&self.arme_en_main));
        d.insert("armure".into(), texte_ou_null(&self.armure));
        if let Some(vehicule) = self.vehicule.as_ref().filter(|v| !v.is_empty()) {
            d.insert("vehicule".into(), Value::Object(vehicule.clone()));
        }
        if let Some(monde) = &self.monde {
            d.insert("monde".into(), Value::Object(monde.clone()));
        }
        if let Some(combat) = &self.combat {
            d.insert(
                "combat".into(),
                serde_json::to_value(combat).unwrap_or(Value::Null),
            );
        }
        Value::Object(d)
    }

    /// Relit une partie écrite en JSON (`partie_depuis_dict`), univers vérifié.
    pub fn depuis_json(donnees: &Value) -> Result<Self, SauvegardeInvalide> {
        let format = donnees.get("format");
        if format.and_then(Value::as_f64) != Some(FORMAT as f64) {
            return Err(SauvegardeInvalide(format!(
                "Format de sauvegarde inconnu : {} (attendu : {FORMAT}).",
                repr(format)
            )));
        }
        lire(donnees).map_err(|e| SauvegardeInvalide(format!("Sauvegarde illisible : {e}")))
    }
}

fn texte_ou_null(texte: &Option<String>) -> Value {
    texte.as_deref().map_or(Value::Null, Value::from)
}

/// Une valeur JSON comme la montre `repr()` en Python (pour le message d'un format inconnu).
fn repr(valeur: Option<&Value>) -> String {
    match valeur {
        None | Some(Value::Null) => "None".to_string(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        Some(Value::String(texte)) => format!("'{texte}'"),
        Some(autre) => autre.to_string(),
    }
}

/// Une clé obligatoire ; son absence s'écrit comme le `KeyError` de Python (`'univers'`).
fn obligatoire<'a>(d: &'a Value, cle: &str) -> Result<&'a Value, String> {
    d.get(cle).ok_or_else(|| format!("'{cle}'"))
}

/// Une clé facultative ; absente ou `null`, elle vaut `None`.
fn facultatif<T: for<'de> Deserialize<'de>>(d: &Value, cle: &str) -> Result<Option<T>, String> {
    match d.get(cle) {
        None | Some(Value::Null) => Ok(None),
        Some(valeur) => T::deserialize(valeur)
            .map(Some)
            .map_err(|e| format!("{cle} : {e}")),
    }
}

fn lire(d: &Value) -> Result<Partie, String> {
    let personnage =
        Personnage::depuis_json(obligatoire(d, "personnage")?).map_err(|e| format!("personnage : {e}"))?;
    let univers = Univers::depuis_json(obligatoire(d, "univers")?, false).map_err(|e| e.to_string())?;
    let moment = Moment::deserialize(obligatoire(d, "moment")?).map_err(|e| format!("moment : {e}"))?;
    Ok(Partie {
        personnage,
        univers,
        moment,
        armes: facultatif(d, "armes")?.unwrap_or_default(),
        arme_en_main: facultatif(d, "arme_en_main")?,
        armure: facultatif(d, "armure")?,
        vehicule: facultatif(d, "vehicule")?,
        monde: facultatif(d, "monde")?,
        // Un combat illisible ne fait pas perdre la partie : elle reprend sans lui
        combat: d.get("combat").and_then(|c| CombatGarde::deserialize(c).ok()),
    })
}

/// Le texte d'une sauvegarde : le JSON indenté de 2, accents lisibles, comme `json.dumps(…, ensure_ascii=False,
/// indent=2)` (fins de ligne « \n »).
pub fn texte_de(partie: &Partie) -> String {
    serde_json::to_string_pretty(&partie.vers_json()).unwrap_or_default()
}

/// Écrit la partie en JSON, en mode texte comme la 0.3 (sous Windows, les fins de ligne deviennent « \r\n »).
/// On écrit d'abord un fichier temporaire (`kaito.json.tmp`), puis on le met à la place de l'ancien : une coupure
/// en pleine écriture ne détruit jamais la sauvegarde précédente.
pub fn sauvegarder(partie: &Partie, chemin: &Path) -> io::Result<()> {
    if let Some(dossier) = chemin.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dossier)?;
    }
    ecrire_atomique(chemin, &texte_de(partie))
}

/// Relit une partie sauvegardée.
pub fn charger(chemin: &Path) -> Result<Partie, SauvegardeInvalide> {
    let texte =
        lire_texte(chemin).map_err(|e| SauvegardeInvalide(format!("Le fichier est illisible : {e}")))?;
    let donnees: Value = serde_json::from_str(&texte)
        .map_err(|e| SauvegardeInvalide(format!("Le fichier n'est pas du JSON valide : {e}")))?;
    Partie::depuis_json(&donnees)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::campagne::essai::DossierTemporaire;
    use crate::personnage::Etat;
    use crate::sante_mentale::{Trouble, TypeTrouble};
    use crate::univers::tests::{cyberpunk, kaito};

    /// Une partie avec un perso bien abîmé, pour vérifier que tout son état survit à la sauvegarde.
    fn partie_en_cours() -> Partie {
        let univers = cyberpunk();
        let mut kaito = kaito(&univers);
        kaito.pv = 3;
        kaito.sm = 41;
        kaito.etat = Etat::Inconscient;
        kaito.blessure_grave = true;
        kaito.blessure_grave_soignee = true;
        kaito.dernier_repos = Some(Moment::new(2, Periode::ApresMidi));
        kaito.derniere_therapie = Some(Moment::new(1, Periode::Nuit));
        kaito.troubles = vec![Trouble {
            type_trouble: TypeTrouble::Paranoia,
            seuil: 50,
            origine: "Assister à un massacre".into(),
        }];
        kaito.chocs_vecus = [("MASSACRE".to_string(), 1)].into_iter().collect();
        kaito.competences_cochees = ["Technologie", "Esquive"].iter().map(|c| c.to_string()).collect();
        kaito.xp = 4;
        Partie {
            moment: Moment::new(2, Periode::Nuit),
            armes: vec!["Pistolet lourd Arasaka".into(), "Couteau".into()],
            arme_en_main: Some("Pistolet lourd Arasaka".into()),
            armure: Some("Veste renforcée".into()),
            ..Partie::nouvelle(kaito, univers)
        }
    }

    #[test]
    fn sauvegarder_puis_charger() {
        let dossier = DossierTemporaire::new();
        let partie = partie_en_cours();
        let chemin = dossier.chemin().join("parties").join("kaito.json");
        sauvegarder(&partie, &chemin).unwrap();
        assert_eq!(charger(&chemin).unwrap(), partie);
    }

    #[test]
    fn fichier_lisible_et_sans_temporaire() {
        let dossier = DossierTemporaire::new();
        let chemin = dossier.chemin().join("kaito.json");
        sauvegarder(&partie_en_cours(), &chemin).unwrap();
        let texte = fs::read_to_string(&chemin).unwrap();
        assert!(texte.contains("Néo-Tokyo 2087")); // les accents restent lisibles
        assert!(texte.contains("\"paranoïa\""));
        let fichiers: Vec<PathBuf> = fs::read_dir(dossier.chemin())
            .unwrap()
            .map(|f| f.unwrap().path())
            .collect();
        assert_eq!(fichiers, [chemin]);
    }

    #[test]
    fn ecraser_une_sauvegarde() {
        let dossier = DossierTemporaire::new();
        let chemin = dossier.chemin().join("kaito.json");
        let mut partie = partie_en_cours();
        sauvegarder(&partie, &chemin).unwrap();
        partie.personnage.pv = 8;
        sauvegarder(&partie, &chemin).unwrap();
        assert_eq!(charger(&chemin).unwrap().personnage.pv, 8);
    }

    #[test]
    fn format_inconnu() {
        let dossier = DossierTemporaire::new();
        let mut donnees = partie_en_cours().vers_json();
        donnees["format"] = Value::from(99);
        let chemin = dossier.chemin().join("futur.json");
        fs::write(&chemin, donnees.to_string()).unwrap();
        let erreur = charger(&chemin).unwrap_err();
        assert_eq!(erreur.0, "Format de sauvegarde inconnu : 99 (attendu : 1).");
        donnees.as_object_mut().unwrap().shift_remove("format");
        assert_eq!(
            Partie::depuis_json(&donnees).unwrap_err().0,
            "Format de sauvegarde inconnu : None (attendu : 1)."
        );
    }

    #[test]
    fn fichier_corrompu() {
        let dossier = DossierTemporaire::new();
        let chemin = dossier.chemin().join("corrompu.json");
        fs::write(&chemin, "{ pas du json").unwrap();
        let erreur = charger(&chemin).unwrap_err();
        assert!(erreur.0.starts_with("Le fichier n'est pas du JSON valide"));
        assert!(charger(&dossier.chemin().join("absent.json")).is_err());
    }

    #[test]
    fn une_sauvegarde_illisible() {
        let mut donnees = partie_en_cours().vers_json();
        donnees.as_object_mut().unwrap().shift_remove("univers");
        assert_eq!(
            Partie::depuis_json(&donnees).unwrap_err().0,
            "Sauvegarde illisible : 'univers'"
        );
        let mut donnees = partie_en_cours().vers_json();
        donnees["univers"]["curseur"] = Value::from("épique");
        let erreur = Partie::depuis_json(&donnees).unwrap_err().0;
        assert!(
            erreur.starts_with("Sauvegarde illisible : Univers invalide"),
            "{erreur}"
        );
    }

    #[test]
    fn le_vehicule_et_le_monde_s_ecrivent_seulement_s_il_y_en_a() {
        let mut partie = partie_en_cours();
        let cles = |partie: &Partie| -> Vec<String> {
            partie.vers_json().as_object().unwrap().keys().cloned().collect()
        };
        assert_eq!(
            cles(&partie),
            [
                "format",
                "personnage",
                "univers",
                "moment",
                "armes",
                "arme_en_main",
                "armure"
            ]
        );
        partie.vehicule = Some(Dict::new()); // vide : la 0.3 ne l'écrit pas
        partie.monde = Some(Dict::new()); // vide mais là : la 0.3 l'écrit
        assert_eq!(
            cles(&partie),
            [
                "format",
                "personnage",
                "univers",
                "moment",
                "armes",
                "arme_en_main",
                "armure",
                "monde"
            ]
        );
        let mut vehicule = Dict::new();
        vehicule.insert("modele".into(), Value::from("Moto sportive"));
        vehicule.insert("structure".into(), Value::from(12));
        partie.vehicule = Some(vehicule);
        let relue = Partie::depuis_json(&partie.vers_json()).unwrap();
        assert_eq!(relue, partie);
        assert_eq!(relue.vers_json(), partie.vers_json());
    }

    #[test]
    fn une_partie_equipee_se_relit() {
        let univers = cyberpunk();
        let mut perso = kaito(&univers);
        let choix = crate::univers::ChoixDepart {
            arme: Some("Pistolet silencieux".into()),
            armure: Some("Veste renforcée".into()),
            implant: Some("Neuroport".into()),
            objets: vec!["deck".into(), "fausse identité numérique".into()],
            ..crate::univers::ChoixDepart::default()
        };
        univers.equiper(&mut perso, &choix).unwrap();
        let partie = Partie::nouvelle(perso, univers);
        let relue = Partie::depuis_json(&partie.vers_json()).unwrap();
        assert_eq!(relue, partie);
        assert_eq!(relue.personnage.implants[0]["nom"], "Neuroport");
        assert_eq!(relue.moment, Moment::new(1, Periode::Matin));
    }
}
