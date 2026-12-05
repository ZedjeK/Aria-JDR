//! La résolution des actions : le jet de d100, ses degrés de réussite et la difficulté.
//!
//! Référence : REGLES.md, section 2 (et 7.3 pour les jets en opposition).

use thiserror::Error;

use crate::des::Des;

/// Les degrés de réussite, du pire au meilleur : `Critique > Majeure`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Degre {
    Maladresse = 0,
    Echec = 1,
    /// Réussite avec complication (hors combat seulement).
    Complication = 2,
    Reussite = 3,
    Majeure = 4,
    Critique = 5,
}

impl Degre {
    pub fn est_reussite(self) -> bool {
        self >= Degre::Complication
    }

    pub fn libelle(self) -> &'static str {
        match self {
            Degre::Maladresse => "maladresse",
            Degre::Echec => "échec",
            Degre::Complication => "réussite avec complication",
            Degre::Reussite => "réussite",
            Degre::Majeure => "réussite majeure",
            Degre::Critique => "critique",
        }
    }
}

/// La liste fermée des difficultés que le MJ peut choisir (REGLES.md 2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Difficulte {
    Facile,
    #[default]
    Normale,
    Difficile,
    Extreme,
}

impl Difficulte {
    pub const TOUTES: [Difficulte; 4] = [
        Difficulte::Facile,
        Difficulte::Normale,
        Difficulte::Difficile,
        Difficulte::Extreme,
    ];

    pub fn modificateur(self) -> i32 {
        match self {
            Difficulte::Facile => 20,
            Difficulte::Normale => 0,
            Difficulte::Difficile => -20,
            Difficulte::Extreme => -40,
        }
    }

    /// Le nom de la difficulté dans la liste fermée des outils du MJ (`FACILE`, `NORMALE`…).
    pub fn nom(self) -> &'static str {
        match self {
            Difficulte::Facile => "FACILE",
            Difficulte::Normale => "NORMALE",
            Difficulte::Difficile => "DIFFICILE",
            Difficulte::Extreme => "EXTREME",
        }
    }

    pub fn depuis_nom(nom: &str) -> Option<Self> {
        Self::TOUTES.into_iter().find(|d| d.nom() == nom)
    }
}

/// Un jet de d100 hors de 1 à 100.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("Un jet de d100 va de 1 à 100, pas {0}.")]
pub struct JetImpossible(pub u32);

/// Le degré de réussite d'un jet de d100 contre une valeur finale (difficulté déjà appliquée).
///
/// En combat, la réussite avec complication n'existe pas : elle compte comme une réussite simple.
pub fn calculer_degre(jet: u32, valeur: i32, combat: bool) -> Result<Degre, JetImpossible> {
    if !(1..=100).contains(&jet) {
        return Err(JetImpossible(jet));
    }
    let j = i64::from(jet);
    let v = i64::from(valeur);
    let seuil_maladresse = if valeur >= 50 { 100 } else { 96 };
    if j >= seuil_maladresse {
        return Ok(Degre::Maladresse);
    }
    let mut degre = if j <= v.div_euclid(5) {
        Degre::Critique
    } else if j <= v.div_euclid(2) {
        Degre::Majeure
    } else if j <= v {
        if j > v - 10 && !combat {
            Degre::Complication
        } else {
            Degre::Reussite
        }
    } else {
        Degre::Echec
    };
    // Un 01 est toujours une réussite, au minimum une réussite simple.
    if jet == 1 && degre < Degre::Reussite {
        degre = Degre::Reussite;
    }
    Ok(degre)
}

/// Le degré d'un jet tiré par le moteur, toujours entre 1 et 100.
fn degre_du_d100(jet: u32, valeur: i32, combat: bool) -> Degre {
    calculer_degre(jet, valeur, combat).unwrap_or(Degre::Echec)
}

/// Le pourcentage de chances de réussir un jet contre cette valeur finale, d'après les 100 jets possibles.
pub fn chance_de_reussite(valeur: i32, combat: bool) -> u32 {
    (1..=100u32)
        .filter(|jet| degre_du_d100(*jet, valeur, combat).est_reussite())
        .count() as u32
}

/// Le résultat complet d'un test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resultat {
    pub jet: u32,
    /// La valeur finale, après la difficulté.
    pub valeur: i32,
    pub degre: Degre,
    /// Vrai pour un jet forcé (REGLES.md 2.4).
    pub force: bool,
}

impl Resultat {
    pub fn nouveau(jet: u32, valeur: i32, degre: Degre) -> Self {
        Self {
            jet,
            valeur,
            degre,
            force: false,
        }
    }

    pub fn reussi(&self) -> bool {
        self.degre.est_reussite()
    }

    /// Un jet forcé raté entraîne une conséquence grave.
    pub fn consequence_grave(&self) -> bool {
        self.force && !self.reussi()
    }
}

/// Lance un d100 contre une compétence ou une caractéristique, avec sa difficulté.
///
/// `modificateur` regroupe les autres bonus et malus imposés par les règles (couvert, blessure grave, armure,
/// défenses multiples…), jamais choisis par le MJ.
pub fn tester(
    des: &mut Des,
    valeur: i32,
    difficulte: Difficulte,
    combat: bool,
    modificateur: i32,
) -> Resultat {
    let valeur_finale = valeur + difficulte.modificateur() + modificateur;
    let jet = des.d100();
    Resultat::nouveau(jet, valeur_finale, degre_du_d100(jet, valeur_finale, combat))
}

/// Un jet qu'on ne peut pas forcer.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ForcerImpossible {
    #[error("On ne peut forcer qu'un jet raté.")]
    DejaReussi,
    #[error("Un jet ne peut être forcé qu'une seule fois.")]
    DejaForce,
}

/// Relance un test raté, une seule fois. Si ce nouveau jet échoue, la conséquence est grave.
pub fn forcer(
    des: &mut Des,
    valeur: i32,
    premier: &Resultat,
    difficulte: Difficulte,
    combat: bool,
    modificateur: i32,
) -> Result<Resultat, ForcerImpossible> {
    if premier.reussi() {
        return Err(ForcerImpossible::DejaReussi);
    }
    if premier.force {
        return Err(ForcerImpossible::DejaForce);
    }
    let resultat = tester(des, valeur, difficulte, combat, modificateur);
    Ok(Resultat {
        force: true,
        ..resultat
    })
}

/// Qui l'emporte dans un jet en opposition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Issue {
    Attaquant,
    Defenseur,
    Personne,
}

impl Issue {
    pub fn valeur(self) -> &'static str {
        match self {
            Issue::Attaquant => "attaquant",
            Issue::Defenseur => "défenseur",
            Issue::Personne => "personne",
        }
    }
}

/// Compare une attaque et une défense au corps à corps (REGLES.md 7.3).
///
/// Le meilleur degré de réussite l'emporte. En cas d'égalité, l'esquive gagne mais la riposte perd. Si personne ne
/// réussit, il ne se passe rien. Quand le défenseur l'emporte, c'est au combat de traduire l'issue : une esquive évite
/// le coup, une riposte touche l'attaquant.
pub fn opposer(attaque: &Resultat, defense: &Resultat, esquive: bool) -> Issue {
    match (attaque.reussi(), defense.reussi()) {
        (false, false) => Issue::Personne,
        (true, false) => Issue::Attaquant,
        (false, true) => Issue::Defenseur,
        (true, true) => match attaque.degre.cmp(&defense.degre) {
            std::cmp::Ordering::Greater => Issue::Attaquant,
            std::cmp::Ordering::Less => Issue::Defenseur,
            std::cmp::Ordering::Equal if esquive => Issue::Defenseur,
            std::cmp::Ordering::Equal => Issue::Attaquant,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Degre::*;

    fn degre(jet: u32, valeur: i32) -> Degre {
        calculer_degre(jet, valeur, false).unwrap()
    }

    #[test]
    fn exemple_de_la_competence_a_50() {
        // REGLES.md 2.2 : critique 01-10, majeure 11-25, réussite 26-40, complication 41-50, échec 51-99,
        // maladresse 100.
        for (jet, attendu) in [
            (1, Critique),
            (10, Critique),
            (11, Majeure),
            (25, Majeure),
            (26, Reussite),
            (40, Reussite),
            (41, Complication),
            (50, Complication),
            (51, Echec),
            (99, Echec),
            (100, Maladresse),
        ] {
            assert_eq!(degre(jet, 50), attendu, "jet {jet}");
        }
    }

    #[test]
    fn pas_de_complication_en_combat() {
        assert_eq!(calculer_degre(45, 50, true).unwrap(), Reussite);
        assert_eq!(calculer_degre(50, 50, true).unwrap(), Reussite);
        assert_eq!(calculer_degre(51, 50, true).unwrap(), Echec);
    }

    #[test]
    fn maladresse() {
        for (valeur, jet, attendu) in [
            (49, 96, Maladresse),
            (49, 95, Echec),
            (50, 96, Echec),
            (50, 100, Maladresse),
            (115, 99, Reussite),
            (115, 100, Maladresse),
        ] {
            assert_eq!(degre(jet, valeur), attendu, "valeur {valeur}, jet {jet}");
        }
    }

    #[test]
    fn un_01_est_toujours_au_moins_une_reussite_simple() {
        for valeur in [-25, 0, 1] {
            assert_eq!(degre(1, valeur), Reussite);
        }
        assert_eq!(degre(1, 4), Majeure);
        assert_eq!(degre(1, 5), Critique);
        assert_eq!(degre(2, -25), Echec);
    }

    #[test]
    fn un_jet_impossible_est_refuse() {
        assert!(calculer_degre(0, 50, false).is_err());
        assert!(calculer_degre(101, 50, false).is_err());
    }

    #[test]
    fn la_difficulte_s_applique_avant_les_degres() {
        let t = |jet| tester(&mut Des::truques(&[jet]), 60, Difficulte::Difficile, false, 0);
        assert_eq!(t(8).degre, Critique);
        assert_eq!(t(9).degre, Majeure);
        assert_eq!(t(20).degre, Majeure);
        assert_eq!(t(41).valeur, 40);
        assert_eq!(t(41).degre, Echec);
    }

    #[test]
    fn liste_des_difficultes() {
        for (difficulte, modificateur) in [
            (Difficulte::Facile, 20),
            (Difficulte::Normale, 0),
            (Difficulte::Difficile, -20),
            (Difficulte::Extreme, -40),
        ] {
            assert_eq!(difficulte.modificateur(), modificateur);
            let r = tester(&mut Des::truques(&[50]), 50, difficulte, false, 0);
            assert_eq!(r.valeur, 50 + modificateur);
            assert_eq!(Difficulte::depuis_nom(difficulte.nom()), Some(difficulte));
        }
    }

    fn normal(jet: u32) -> Resultat {
        tester(&mut Des::truques(&[jet]), 50, Difficulte::Normale, false, 0)
    }

    #[test]
    fn forcer_un_jet_rate() {
        let premier = normal(80);
        assert!(!premier.reussi());
        let second = forcer(
            &mut Des::truques(&[30]),
            50,
            &premier,
            Difficulte::Normale,
            false,
            0,
        )
        .unwrap();
        assert!(second.force && second.reussi() && !second.consequence_grave());
    }

    #[test]
    fn forcer_et_rater_donne_une_consequence_grave() {
        let second = forcer(
            &mut Des::truques(&[90]),
            50,
            &normal(80),
            Difficulte::Normale,
            false,
            0,
        )
        .unwrap();
        assert!(!second.reussi() && second.consequence_grave());
    }

    #[test]
    fn on_ne_force_ni_un_jet_reussi_ni_deux_fois() {
        let reussi = normal(20);
        assert_eq!(
            forcer(
                &mut Des::truques(&[30]),
                50,
                &reussi,
                Difficulte::Normale,
                false,
                0
            ),
            Err(ForcerImpossible::DejaReussi)
        );
        let second = forcer(
            &mut Des::truques(&[90]),
            50,
            &normal(80),
            Difficulte::Normale,
            false,
            0,
        )
        .unwrap();
        assert_eq!(
            forcer(
                &mut Des::truques(&[10]),
                50,
                &second,
                Difficulte::Normale,
                false,
                0
            ),
            Err(ForcerImpossible::DejaForce)
        );
    }

    #[test]
    fn opposition() {
        let r = |d| Resultat::nouveau(50, 50, d);
        for (attaque, defense, esquive, attendu) in [
            (Majeure, Reussite, true, Issue::Attaquant),
            (Reussite, Critique, true, Issue::Defenseur),
            (Reussite, Majeure, false, Issue::Defenseur),
            (Reussite, Reussite, true, Issue::Defenseur),
            (Reussite, Reussite, false, Issue::Attaquant),
            (Critique, Critique, false, Issue::Attaquant),
            (Reussite, Echec, true, Issue::Attaquant),
            (Echec, Reussite, true, Issue::Defenseur),
            (Maladresse, Reussite, false, Issue::Defenseur),
            (Echec, Echec, true, Issue::Personne),
            (Echec, Maladresse, false, Issue::Personne),
        ] {
            assert_eq!(opposer(&r(attaque), &r(defense), esquive), attendu);
        }
    }

    #[test]
    fn degres_comparables_et_libelles() {
        assert!(Critique > Majeure && Majeure > Reussite && Reussite > Complication);
        assert!(Complication > Echec && Echec > Maladresse);
        assert!(Complication.est_reussite() && !Echec.est_reussite());
        assert_eq!(Majeure.libelle(), "réussite majeure");
    }

    #[test]
    fn chance_de_reussite_compte_les_100_jets() {
        // Valeur 50 en combat : réussite de 01 à 50, sans maladresse avant 100.
        assert_eq!(chance_de_reussite(50, true), 50);
        assert_eq!(chance_de_reussite(-30, true), 1);
        assert_eq!(chance_de_reussite(150, true), 99);
    }
}
