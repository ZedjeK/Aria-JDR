//! Le temps de jeu, découpé en demi-journées et en nuits (REGLES.md 8.2).

use std::fmt;

use serde::{Deserialize, Serialize};

/// Une période de la journée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Periode {
    #[serde(rename = "matin")]
    Matin,
    #[serde(rename = "après-midi")]
    ApresMidi,
    #[serde(rename = "nuit")]
    Nuit,
}

impl Periode {
    pub const ORDRE: [Periode; 3] = [Periode::Matin, Periode::ApresMidi, Periode::Nuit];

    /// Vrai pour le matin et l'après-midi.
    pub fn demi_journee(self) -> bool {
        self != Periode::Nuit
    }

    /// Le nom de la période, tel qu'il s'écrit dans les sauvegardes et les outils du MJ.
    pub fn valeur(self) -> &'static str {
        match self {
            Periode::Matin => "matin",
            Periode::ApresMidi => "après-midi",
            Periode::Nuit => "nuit",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::ORDRE.into_iter().find(|p| p.valeur() == valeur)
    }
}

/// Un moment de la campagne : le jour et sa période. Le jour 1 est le premier jour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Moment {
    pub jour: i64,
    pub periode: Periode,
}

impl Moment {
    pub fn new(jour: i64, periode: Periode) -> Self {
        Self { jour, periode }
    }

    /// Le moment d'après : matin → après-midi → nuit → matin du jour suivant.
    pub fn suivant(self) -> Self {
        match self.periode {
            Periode::Matin => Moment::new(self.jour, Periode::ApresMidi),
            Periode::ApresMidi => Moment::new(self.jour, Periode::Nuit),
            Periode::Nuit => Moment::new(self.jour + 1, Periode::Matin),
        }
    }
}

impl fmt::Display for Moment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "jour {}, {}", self.jour, self.periode.valeur())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_temps_avance_d_une_periode_a_la_fois() {
        let matin = Moment::new(1, Periode::Matin);
        assert_eq!(matin.suivant(), Moment::new(1, Periode::ApresMidi));
        assert_eq!(matin.suivant().suivant(), Moment::new(1, Periode::Nuit));
        assert_eq!(
            matin.suivant().suivant().suivant(),
            Moment::new(2, Periode::Matin)
        );
        assert_eq!(matin.to_string(), "jour 1, matin");
        assert!(Periode::ApresMidi.demi_journee() && !Periode::Nuit.demi_journee());
    }

    #[test]
    fn un_moment_s_ecrit_comme_dans_les_sauvegardes_python() {
        let texte = serde_json::to_string(&Moment::new(3, Periode::ApresMidi)).unwrap();
        assert_eq!(texte, r#"{"jour":3,"periode":"après-midi"}"#);
        let relu: Moment = serde_json::from_str(&texte).unwrap();
        assert_eq!(relu, Moment::new(3, Periode::ApresMidi));
    }
}
