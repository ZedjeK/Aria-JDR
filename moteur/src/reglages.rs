//! Les réglages d'univers qui modulent les règles (REGLES.md 1.2).

use serde::{Deserialize, Serialize};

/// Le curseur de létalité de l'univers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Curseur {
    #[serde(rename = "héroïque")]
    Heroique,
    #[default]
    #[serde(rename = "standard")]
    Standard,
    #[serde(rename = "réaliste")]
    Realiste,
}

impl Curseur {
    pub const TOUS: [Curseur; 3] = [Curseur::Heroique, Curseur::Standard, Curseur::Realiste];

    /// Points de destin par campagne (REGLES.md 7.7).
    pub fn points_destin(self) -> i32 {
        match self {
            Curseur::Heroique => 3,
            Curseur::Standard => 2,
            Curseur::Realiste => 1,
        }
    }

    /// PV ajoutés à (Force + Constitution) / 10 (REGLES.md 3.2).
    pub fn bonus_pv(self) -> i32 {
        match self {
            Curseur::Heroique => 25,
            Curseur::Standard => 15,
            Curseur::Realiste => 0,
        }
    }

    /// Un seul coup qui inflige au moins les PV max tue net (REGLES.md 7.6).
    pub fn mort_instantanee(self) -> bool {
        self == Curseur::Realiste
    }

    pub fn valeur(self) -> &'static str {
        match self {
            Curseur::Heroique => "héroïque",
            Curseur::Standard => "standard",
            Curseur::Realiste => "réaliste",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUS.into_iter().find(|c| c.valeur() == valeur)
    }
}

/// Les étapes de campagne enregistrées par le code. Elles donnent de la Santé mentale (REGLES.md 9.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Jalon {
    #[serde(rename = "session jouée")]
    Session,
    #[serde(rename = "objectif ou quête réussis")]
    Objectif,
    #[serde(rename = "arc de campagne terminé")]
    Arc,
    #[serde(rename = "motivation accomplie")]
    Motivation,
}

impl Jalon {
    pub const TOUS: [Jalon; 4] = [Jalon::Session, Jalon::Objectif, Jalon::Arc, Jalon::Motivation];

    pub fn valeur(self) -> &'static str {
        match self {
            Jalon::Session => "session jouée",
            Jalon::Objectif => "objectif ou quête réussis",
            Jalon::Arc => "arc de campagne terminé",
            Jalon::Motivation => "motivation accomplie",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUS.into_iter().find(|j| j.valeur() == valeur)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_curseur_regle_les_pv_le_destin_et_la_mort() {
        let bonus: Vec<i32> = Curseur::TOUS.iter().map(|c| c.bonus_pv()).collect();
        assert_eq!(bonus, [25, 15, 0]);
        assert_eq!(Curseur::Standard.points_destin(), 2);
        assert!(Curseur::Realiste.mort_instantanee() && !Curseur::Heroique.mort_instantanee());
        assert_eq!(Curseur::depuis_valeur("réaliste"), Some(Curseur::Realiste));
        assert_eq!(serde_json::to_string(&Curseur::Heroique).unwrap(), "\"héroïque\"");
    }
}
