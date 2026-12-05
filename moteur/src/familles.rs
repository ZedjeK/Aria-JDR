//! Les familles d'outils du MJ : ce qu'il a sous la main, et ce qu'il va chercher.
//!
//! Tous les outils ensemble pèsent plus de 10 000 jetons, envoyés à chaque requête. Avec les familles, le MJ n'a
//! d'office que le socle : de quoi savoir où on en est, arbitrer une action, faire entrer quelqu'un, ouvrir un
//! affrontement, tenir le temps et la mémoire. Le reste est rangé par famille :
//!
//! - le moteur ouvre seul celles que l'état du jeu impose (un combat en cours ouvre « combat ») ;
//! - le MJ ouvre les autres avec l'outil `outils`, deux au plus, jusqu'à la fin de la scène.
//!
//! Ce module ne porte que le découpage. La session (`outils`) décide de ce qui est ouvert.

/// Familles ouvertes par le MJ en même temps ; la troisième referme la plus ancienne.
pub const PLAFOND: usize = 2;

pub const COMBAT: &str = "combat";
pub const POURSUITE: &str = "poursuite et véhicules";
pub const COMMERCE: &str = "commerce";
pub const MISSIONS: &str = "missions et trame";
pub const SOINS: &str = "soins et santé mentale";
pub const MAGIE: &str = "magie";

/// Une famille d'outils : son nom, ses outils, et ce qu'on en dit au MJ quand elle est fermée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Famille {
    pub nom: &'static str,
    pub outils: &'static [&'static str],
    pub resume: &'static str,
}

/// Les familles, dans l'ordre de la 0.3.
pub const FAMILLES: [Famille; 6] = [
    Famille {
        nom: COMBAT,
        outils: &[
            "attaquer_zone",
            "action_combat",
            "rejoindre_combat",
            "fin_de_tour",
            "fin_combat",
            "stabiliser",
            "lancer_drone",
        ],
        resume: "attaquer une zone, agir en combat, faire entrer un combattant, finir un tour ou le combat, \
                 stabiliser un mourant, lancer un drone",
    },
    Famille {
        nom: POURSUITE,
        outils: &[
            "debut_poursuite",
            "round_poursuite",
            "fin_poursuite",
            "piloter",
            "reparer",
            "tirer_sur_vehicule",
            "eperonner",
            "tirer_arme_montee",
            "lance_fumigenes",
        ],
        resume: "lancer une poursuite et la jouer, piloter, réparer, se battre en véhicule",
    },
    Famille {
        nom: COMMERCE,
        outils: &[
            "voir_boutique",
            "acheter",
            "vendre",
            "payer",
            "commander",
            "niveau_de_vie",
            "emprunter",
            "semaine_de_travail",
            "poser_implant",
        ],
        resume: "voir une boutique, acheter, vendre, payer un service, commander, niveau de vie, emprunter, \
                 travailler, poser un implant",
    },
    Famille {
        nom: MISSIONS,
        outils: &[
            "ouvrir_mission",
            "accepter_mission",
            "indice",
            "reputation",
            "melee",
        ],
        resume: "ouvrir ou accepter une mission, donner un indice, changer une réputation, jouer une mêlée",
    },
    // `choc` est dans le socle : un choc se décide sur le moment, et le MJ ne pense pas à aller chercher l'outil.
    Famille {
        nom: SOINS,
        outils: &["soigner", "repos", "recuperer_sante_mentale"],
        resume: "soigner, se reposer, récupérer de la Santé mentale",
    },
    Famille {
        nom: MAGIE,
        outils: &["lancer_sort"],
        resume: "lancer un sort",
    },
];

/// La famille d'un outil ; `None` pour un outil du socle, toujours sous la main.
pub fn famille_de(outil: &str) -> Option<&'static str> {
    FAMILLES.iter().find(|f| f.outils.contains(&outil)).map(|f| f.nom)
}

/// Ce qu'on dit au MJ d'une famille fermée.
pub fn resume(famille: &str) -> Option<&'static str> {
    FAMILLES.iter().find(|f| f.nom == famille).map(|f| f.resume)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaque_outil_n_a_qu_une_famille() {
        let mut vus = std::collections::BTreeSet::new();
        for f in &FAMILLES {
            for outil in f.outils {
                assert!(vus.insert(*outil), "{outil} est dans deux familles");
                assert_eq!(famille_de(outil), Some(f.nom));
            }
        }
        assert_eq!(famille_de("test_competence"), None);
        assert_eq!(resume(MAGIE), Some("lancer un sort"));
    }
}
