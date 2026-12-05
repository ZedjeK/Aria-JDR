//! Les ressources du jeu, embarquées dans l'exe : la bibliothèque, les univers étalons et les prompts du MJ.
//!
//! Les fichiers restent à la racine du dépôt (`bibliotheque\`, `univers\`, `prompts\`), communs au moteur Python de
//! la 0.3 et à celui-ci : les deux lisent exactement les mêmes données.

use serde::de::DeserializeOwned;
use thiserror::Error;

macro_rules! fichiers {
    ($dossier:literal : $($nom:literal),* $(,)?) => {
        &[$(($nom, include_str!(concat!("../../", $dossier, "/", $nom)))),*]
    };
}

/// Les fichiers de la bibliothèque (REGLES.md 1.3) : nom du fichier, contenu.
pub const BIBLIOTHEQUE: &[(&str, &str)] = fichiers!("bibliotheque":
    "amorces.json", "armes.json", "armures.json", "domaines.json", "evenements.json", "fabricants.json",
    "genres.json", "implants.json", "lieux.json", "meteo.json", "missions.json", "modeles.json",
    "modifications.json", "monde.json", "noms.json", "parcours.json", "prix.json", "rencontres.json",
    "roles.json", "trame.json", "vehicules.json",
);

/// Les univers étalons, écrits à la main.
pub const UNIVERS: &[(&str, &str)] = fichiers!("univers": "cyberpunk.json", "fantasy.json");

/// Les prompts du MJ.
pub const PROMPTS: &[(&str, &str)] = fichiers!("prompts":
    "aleatoire.md", "combat_classique.md", "economie.md", "generateur.md", "magie.md", "magie_interdite.md",
    "mj.md", "monde.md", "outils.md",
);

fn chercher(liste: &'static [(&'static str, &'static str)], nom: &str) -> Option<&'static str> {
    liste.iter().find(|(n, _)| *n == nom).map(|(_, contenu)| *contenu)
}

/// Une ressource absente ou illisible : une erreur du dépôt, que les tests repèrent.
#[derive(Debug, Error)]
pub enum RessourceInvalide {
    #[error("Ressource introuvable : « {0} ».")]
    Introuvable(String),
    #[error("Ressource illisible : « {nom} » ({erreur}).")]
    Illisible { nom: String, erreur: serde_json::Error },
}

/// Le texte d'un fichier de la bibliothèque (`"lieux.json"`).
pub fn bibliotheque(nom: &str) -> Result<&'static str, RessourceInvalide> {
    chercher(BIBLIOTHEQUE, nom).ok_or_else(|| RessourceInvalide::Introuvable(format!("bibliotheque/{nom}")))
}

/// Le texte d'un univers étalon (`"cyberpunk.json"`).
pub fn univers(nom: &str) -> Result<&'static str, RessourceInvalide> {
    chercher(UNIVERS, nom).ok_or_else(|| RessourceInvalide::Introuvable(format!("univers/{nom}")))
}

/// Le texte d'un prompt du MJ (`"mj.md"`).
pub fn prompt(nom: &str) -> Result<&'static str, RessourceInvalide> {
    chercher(PROMPTS, nom).ok_or_else(|| RessourceInvalide::Introuvable(format!("prompts/{nom}")))
}

/// Un fichier de la bibliothèque, lu en JSON dans le type voulu.
pub fn lire_bibliotheque<T: DeserializeOwned>(nom: &str) -> Result<T, RessourceInvalide> {
    serde_json::from_str(bibliotheque(nom)?).map_err(|erreur| RessourceInvalide::Illisible {
        nom: format!("bibliotheque/{nom}"),
        erreur,
    })
}

/// Un univers étalon, lu en JSON dans le type voulu.
pub fn lire_univers<T: DeserializeOwned>(nom: &str) -> Result<T, RessourceInvalide> {
    serde_json::from_str(univers(nom)?).map_err(|erreur| RessourceInvalide::Illisible {
        nom: format!("univers/{nom}"),
        erreur,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tous_les_fichiers_json_sont_lisibles() {
        for (nom, _) in BIBLIOTHEQUE {
            lire_bibliotheque::<serde_json::Value>(nom).unwrap();
        }
        for (nom, _) in UNIVERS {
            lire_univers::<serde_json::Value>(nom).unwrap();
        }
        assert!(prompt("mj.md").unwrap().len() > 100);
        assert!(bibliotheque("absent.json").is_err());
    }
}
