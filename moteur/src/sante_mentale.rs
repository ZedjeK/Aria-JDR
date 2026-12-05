//! La Santé mentale : chocs, troubles, folie et récupération (REGLES.md 9).

use serde::{Deserialize, Serialize};

/// Les troubles durables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TypeTrouble {
    #[serde(rename = "phobie")]
    Phobie,
    #[serde(rename = "cauchemars")]
    Cauchemars,
    #[serde(rename = "paranoïa")]
    Paranoia,
    #[serde(rename = "tremblements")]
    Tremblements,
}

impl TypeTrouble {
    pub const TOUS: [TypeTrouble; 4] = [
        TypeTrouble::Phobie,
        TypeTrouble::Cauchemars,
        TypeTrouble::Paranoia,
        TypeTrouble::Tremblements,
    ];

    pub fn valeur(self) -> &'static str {
        match self {
            TypeTrouble::Phobie => "phobie",
            TypeTrouble::Cauchemars => "cauchemars",
            TypeTrouble::Paranoia => "paranoïa",
            TypeTrouble::Tremblements => "tremblements",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUS.into_iter().find(|t| t.valeur() == valeur)
    }
}

/// Un trouble durable : −20 dans les situations liées, jusqu'à ce que la SM retrouve `seuil`, son niveau du début de
/// la journée où il est apparu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trouble {
    #[serde(rename = "type")]
    pub type_trouble: TypeTrouble,
    pub seuil: i32,
    pub origine: String,
}
