//! De quoi remplir les formulaires de création : les genres (et ce qu'ils permettent), les tons, les types de
//! campagne, les expériences, et les personnages prêts de chaque genre.

use std::path::Path;

use aria_moteur::bibliotheque::{self, GENRES};
use aria_moteur::generateur::{self, OPTION};
use aria_moteur::personnage::CRANS;
use aria_moteur::personnages::{self, Predefini};
use aria_moteur::reglages::Curseur;
use aria_moteur::trame::{STANDARD, TYPES};
use serde::Serialize;
use serde_json::Value;

/// Un personnage prêt, pour une liste : son identifiant (le nom de son fichier, « livre » pour celui du jeu) et son
/// titre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PersonnagePret {
    pub id: String,
    pub titre: String,
}

/// L'identifiant d'un personnage prêt : le nom de son fichier, « livre » pour celui qui vient avec le jeu.
pub fn identifiant(p: &Predefini) -> String {
    p.fichier
        .as_ref()
        .and_then(|f| f.file_name())
        .map_or_else(|| "livre".to_string(), |n| n.to_string_lossy().into_owned())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenreOffert {
    pub nom: String,
    /// Le seul genre dont toute la bibliothèque est écrite.
    pub complet: bool,
    pub magie_au_choix: bool,
    /// Le ton proposé d'office pour ce genre.
    pub ton: String,
    pub personnages: Vec<PersonnagePret>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TypeOffert {
    pub nom: String,
    pub description: String,
    /// L'expérience de départ conseillée.
    pub cran: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionsCreation {
    pub genres: Vec<GenreOffert>,
    pub tons: Vec<String>,
    pub types: Vec<TypeOffert>,
    pub type_standard: String,
    pub crans: Vec<String>,
}

/// Les choix offerts par les formulaires de création.
pub fn options(donnees: &Path) -> Result<OptionsCreation, String> {
    let bib = bibliotheque::charger().map_err(|e| e.to_string())?;
    let prets = personnages::lister(donnees, None);
    let mut genres = Vec::new();
    for g in GENRES {
        let statut = bib
            .genres
            .get(g)
            .and_then(|f| f.get("magie"))
            .and_then(|m| m.get("statut"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let ton = generateur::choix_par_defaut(bib, g, "", "", None)
            .map(|c| c.curseur)
            .unwrap_or_else(|_| Curseur::Standard.valeur().to_string());
        genres.push(GenreOffert {
            nom: g.to_string(),
            complet: g == "Cyberpunk",
            magie_au_choix: statut == OPTION,
            ton,
            personnages: prets
                .iter()
                .filter(|p| p.genre == g)
                .map(|p| PersonnagePret {
                    id: identifiant(p),
                    titre: p.titre(),
                })
                .collect(),
        });
    }
    Ok(OptionsCreation {
        genres,
        tons: Curseur::TOUS.iter().map(|c| c.valeur().to_string()).collect(),
        types: TYPES
            .iter()
            .map(|t| TypeOffert {
                nom: t.nom.valeur().to_string(),
                description: t.description.to_string(),
                cran: t.depart.to_string(),
            })
            .collect(),
        type_standard: STANDARD.to_string(),
        crans: CRANS.iter().map(|c| c.nom.to_string()).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_choix_offerts_sont_ceux_de_la_0_3() {
        let dossier = std::env::temp_dir().join(format!("aria-appli-options-{}", std::process::id()));
        let o = options(&dossier).unwrap();
        assert_eq!(o.genres.len(), 8);
        let cyber = o.genres.iter().find(|g| g.nom == "Cyberpunk").unwrap();
        assert!(cyber.complet && !cyber.magie_au_choix);
        assert_eq!(cyber.personnages[0].id, "livre");
        assert_eq!(o.tons, ["héroïque", "standard", "réaliste"]);
        assert_eq!(o.types.len(), 5);
        assert_eq!(o.type_standard, "standard");
        assert_eq!(o.crans, ["débutant", "aguerri", "vétéran"]);
    }
}
