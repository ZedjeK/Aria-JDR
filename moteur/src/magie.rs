//! La magie : puissance, effets, domaines, et le lancer d'un sort (REGLES.md 10).
//!
//! Un sort imite une mécanique que le moteur connaît déjà : une attaque, un soin, une armure, un bonus ou un malus.
//! Il ne peut donc jamais faire plus que ce que le moteur sait arbitrer. Le MJ choisit un sort parmi ceux que le
//! lanceur connaît ; le moteur lance le jet de Magie, fait payer les PM et applique l'effet.
//!
//! Ce fichier porte d'abord les fiches de sort et de domaine et leur vérification ; le lancer d'un sort, qui passe
//! par le combat, vient avec lui.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::resolution::Difficulte;

/// La puissance fixe le coût et la difficulté (REGLES.md 10.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Puissance {
    #[serde(rename = "mineur")]
    Mineur,
    #[serde(rename = "modéré")]
    Modere,
    #[serde(rename = "majeur")]
    Majeur,
}

impl Puissance {
    pub const TOUTES: [Puissance; 3] = [Puissance::Mineur, Puissance::Modere, Puissance::Majeur];

    pub fn cout(self) -> i32 {
        match self {
            Puissance::Mineur => 1,
            Puissance::Modere => 3,
            Puissance::Majeur => 6,
        }
    }

    pub fn difficulte(self) -> Difficulte {
        match self {
            Puissance::Mineur => Difficulte::Facile,
            Puissance::Modere => Difficulte::Normale,
            Puissance::Majeur => Difficulte::Difficile,
        }
    }

    pub fn valeur(self) -> &'static str {
        match self {
            Puissance::Mineur => "mineur",
            Puissance::Modere => "modéré",
            Puissance::Majeur => "majeur",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUTES.into_iter().find(|p| p.valeur() == valeur)
    }

    /// Les dés d'un sort d'attaque (REGLES.md 10.3).
    pub fn des_attaque(self) -> &'static str {
        match self {
            Puissance::Mineur => "1d6",
            Puissance::Modere => "2d6",
            Puissance::Majeur => "3d6",
        }
    }

    /// Les dés d'un sort de soin.
    pub fn des_soin(self) -> &'static str {
        match self {
            Puissance::Mineur => "1d3",
            Puissance::Modere => "1d6",
            Puissance::Majeur => "2d6",
        }
    }

    /// L'armure d'un sort de protection.
    pub fn protection(self) -> i32 {
        match self {
            Puissance::Mineur => 1,
            Puissance::Modere => 2,
            Puissance::Majeur => 3,
        }
    }

    /// Le bonus d'un renfort, ou le malus d'une entrave.
    pub fn modificateur(self) -> i32 {
        match self {
            Puissance::Mineur => 10,
            Puissance::Modere | Puissance::Majeur => 20,
        }
    }

    /// La durée en rounds ; `None` : tout le combat.
    pub fn duree(self) -> Option<i32> {
        match self {
            Puissance::Mineur | Puissance::Modere => Some(1),
            Puissance::Majeur => None,
        }
    }

    pub fn ampleur(self) -> &'static str {
        match self {
            Puissance::Mineur => "un petit effet",
            Puissance::Modere => "un effet notable",
            Puissance::Majeur => "un effet spectaculaire",
        }
    }
}

/// Un sort a un seul effet (REGLES.md 10.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effet {
    Attaque,
    Soin,
    Protection,
    Renfort,
    Entrave,
    Utilitaire,
}

impl Effet {
    pub const TOUS: [Effet; 6] = [
        Effet::Attaque,
        Effet::Soin,
        Effet::Protection,
        Effet::Renfort,
        Effet::Entrave,
        Effet::Utilitaire,
    ];

    pub fn nocif(self) -> bool {
        matches!(self, Effet::Attaque | Effet::Entrave)
    }

    pub fn valeur(self) -> &'static str {
        match self {
            Effet::Attaque => "attaque",
            Effet::Soin => "soin",
            Effet::Protection => "protection",
            Effet::Renfort => "renfort",
            Effet::Entrave => "entrave",
            Effet::Utilitaire => "utilitaire",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUS.into_iter().find(|e| e.valeur() == valeur)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProprieteSort {
    /// 2 cibles proches, un seul jet.
    Zone,
    /// L'effet continue après le round du lancer.
    Persistant,
    /// Ni bruit ni geste visible.
    Silencieux,
}

impl ProprieteSort {
    pub const TOUTES: [ProprieteSort; 3] = [
        ProprieteSort::Zone,
        ProprieteSort::Persistant,
        ProprieteSort::Silencieux,
    ];

    pub fn valeur(self) -> &'static str {
        match self {
            ProprieteSort::Zone => "zone",
            ProprieteSort::Persistant => "persistant",
            ProprieteSort::Silencieux => "silencieux",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUTES.into_iter().find(|p| p.valeur() == valeur)
    }

    /// Une propriété n'a de sens que pour certains effets.
    pub fn permise_pour(self, effet: Effet) -> bool {
        match self {
            ProprieteSort::Zone => effet != Effet::Utilitaire,
            ProprieteSort::Persistant => matches!(effet, Effet::Attaque | Effet::Renfort | Effet::Entrave),
            ProprieteSort::Silencieux => true,
        }
    }
}

pub const COUT_PROPRIETE: i32 = 1;
pub const DOMAINES_MIN: usize = 3;
pub const DOMAINES_MAX: usize = 6;
pub const SORTS_MIN: usize = 4;
pub const SORTS_MAX: usize = 6;
pub const IMPROVISATIONS_MIN: usize = 3;
pub const IMPROVISATIONS_MAX: usize = 5;
pub const DOMAINES_PAR_PERSO: usize = 2;
/// La maladresse d'un sort qui n'était pas nocif.
pub const DEGATS_RETOURNES: &str = "1d6";

/// Une fiche de sort.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Sort {
    pub nom: String,
    pub effet: Effet,
    pub puissance: Puissance,
    pub propriete: Option<ProprieteSort>,
    pub description: String,
    /// Un usage libre du domaine : un cran plus difficile, modéré au plus.
    pub improvisation: bool,
    pub domaine: String,
}

impl Sort {
    pub fn new(nom: &str, effet: Effet, puissance: Puissance) -> Self {
        Self {
            nom: nom.to_string(),
            effet,
            puissance,
            propriete: None,
            description: String::new(),
            improvisation: false,
            domaine: String::new(),
        }
    }

    pub fn cout(&self) -> i32 {
        self.puissance.cout()
            + if self.propriete.is_some() {
                COUT_PROPRIETE
            } else {
                0
            }
    }

    pub fn difficulte(&self) -> Difficulte {
        let difficulte = self.puissance.difficulte();
        if !self.improvisation {
            return difficulte;
        }
        let crans = Difficulte::TOUTES;
        crans
            .iter()
            .position(|d| *d == difficulte)
            .and_then(|i| crans.get(i + 1))
            .copied()
            .unwrap_or(difficulte)
    }

    pub fn a(&self, propriete: ProprieteSort) -> bool {
        self.propriete == Some(propriete)
    }
}

/// Un domaine de magie : ce qu'il permet, ses sorts appris et ses improvisations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Domaine {
    pub nom: String,
    /// Les effets que ce domaine autorise (la Guérison n'attaque pas).
    pub effets: BTreeSet<Effet>,
    pub sorts: Vec<Sort>,
    pub improvisations: Vec<Sort>,
    pub description: String,
}

impl Domaine {
    /// Les sorts appris, puis les improvisations.
    pub fn tous(&self) -> impl Iterator<Item = &Sort> {
        self.sorts.iter().chain(self.improvisations.iter())
    }
}

// --- Vérifications ---------------------------------------------------------------------------

fn verifier_sort(sort: &Sort, domaine: &Domaine) -> Vec<String> {
    let mut erreurs = Vec::new();
    if sort.nom.trim().is_empty() {
        erreurs.push(format!("{} : un sort n'a pas de nom.", domaine.nom));
    }
    if !domaine.effets.contains(&sort.effet) {
        erreurs.push(format!(
            "{} : l'effet « {} » n'est pas permis dans le domaine {}.",
            sort.nom,
            sort.effet.valeur(),
            domaine.nom
        ));
    }
    if sort.improvisation {
        if sort.puissance == Puissance::Majeur {
            erreurs.push(format!("{} : une improvisation est modérée au plus.", sort.nom));
        }
        if sort.propriete.is_some() {
            erreurs.push(format!(
                "{} : une improvisation n'a jamais de propriété.",
                sort.nom
            ));
        }
    } else if let Some(propriete) = sort.propriete.filter(|p| !p.permise_pour(sort.effet)) {
        erreurs.push(format!(
            "{} : la propriété « {} » ne va pas avec un effet « {} ».",
            sort.nom,
            propriete.valeur(),
            sort.effet.valeur()
        ));
    } else if sort.a(ProprieteSort::Persistant)
        && sort.effet != Effet::Attaque
        && sort.puissance.duree().is_none()
    {
        erreurs.push(format!(
            "{} : un effet qui dure tout le combat ne peut pas être persistant.",
            sort.nom
        ));
    }
    erreurs
}

/// Les erreurs d'un domaine (vide s'il est valide).
pub fn verifier_domaine(domaine: &Domaine) -> Vec<String> {
    let mut erreurs = Vec::new();
    if domaine.nom.trim().is_empty() {
        erreurs.push("Un domaine de magie n'a pas de nom.".to_string());
    }
    if domaine.effets.is_empty() {
        erreurs.push(format!("Le domaine {} n'autorise aucun effet.", domaine.nom));
    }
    if !(SORTS_MIN..=SORTS_MAX).contains(&domaine.sorts.len()) {
        erreurs.push(format!(
            "Le domaine {} a {} sorts appris, de {SORTS_MIN} à {SORTS_MAX} attendus.",
            domaine.nom,
            domaine.sorts.len()
        ));
    }
    if !(IMPROVISATIONS_MIN..=IMPROVISATIONS_MAX).contains(&domaine.improvisations.len()) {
        erreurs.push(format!(
            "Le domaine {} a {} improvisations, de {IMPROVISATIONS_MIN} à {IMPROVISATIONS_MAX} attendues.",
            domaine.nom,
            domaine.improvisations.len()
        ));
    }
    for sort in domaine.tous() {
        erreurs.extend(verifier_sort(sort, domaine));
    }
    erreurs
}

/// Les domaines d'un univers : de 3 à 6, et des noms de sorts uniques (le MJ les désigne par leur nom).
pub fn verifier_domaines(domaines: &[Domaine]) -> Vec<String> {
    let mut erreurs = Vec::new();
    if !(DOMAINES_MIN..=DOMAINES_MAX).contains(&domaines.len()) {
        erreurs.push(format!(
            "Un univers a de {DOMAINES_MIN} à {DOMAINES_MAX} domaines de magie, pas {}.",
            domaines.len()
        ));
    }
    let mut vus: BTreeSet<&str> = BTreeSet::new();
    for domaine in domaines {
        erreurs.extend(verifier_domaine(domaine));
        for sort in domaine.tous() {
            if !vus.insert(&sort.nom) {
                erreurs.push(format!("Le sort « {} » existe deux fois.", sort.nom));
            }
        }
    }
    let noms: BTreeSet<&str> = domaines.iter().map(|d| d.nom.as_str()).collect();
    if noms.len() != domaines.len() {
        erreurs.push("Deux domaines de magie portent le même nom.".to_string());
    }
    erreurs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn domaine(sorts: Vec<Sort>, improvisations: Vec<Sort>, effets: &[Effet]) -> Domaine {
        let mut base: Vec<Sort> = (0..4)
            .map(|i| Sort::new(&format!("Sort {i}"), Effet::Utilitaire, Puissance::Mineur))
            .collect();
        let mut impro: Vec<Sort> = (0..3)
            .map(|i| Sort {
                improvisation: true,
                ..Sort::new(&format!("Impro {i}"), Effet::Utilitaire, Puissance::Mineur)
            })
            .collect();
        base.extend(sorts);
        impro.extend(improvisations);
        Domaine {
            nom: "Test".into(),
            effets: effets.iter().copied().collect(),
            sorts: base,
            improvisations: impro,
            description: String::new(),
        }
    }

    fn avec(
        nom: &str,
        effet: Effet,
        puissance: Puissance,
        propriete: Option<ProprieteSort>,
        impro: bool,
    ) -> Sort {
        Sort {
            propriete,
            improvisation: impro,
            ..Sort::new(nom, effet, puissance)
        }
    }

    #[test]
    fn puissance_cout_et_difficulte() {
        let toutes: Vec<(i32, Difficulte)> = Puissance::TOUTES
            .iter()
            .map(|p| (p.cout(), p.difficulte()))
            .collect();
        assert_eq!(
            toutes,
            [
                (1, Difficulte::Facile),
                (3, Difficulte::Normale),
                (6, Difficulte::Difficile)
            ]
        );
        let brasier = avec(
            "Brasier",
            Effet::Attaque,
            Puissance::Majeur,
            Some(ProprieteSort::Persistant),
            false,
        );
        assert_eq!(brasier.cout(), 7);
        let fumee = avec("Écran de fumée", Effet::Entrave, Puissance::Modere, None, true);
        assert_eq!(fumee.difficulte(), Difficulte::Difficile);
        let flamme = avec(
            "Allumer ou souffler une flamme",
            Effet::Utilitaire,
            Puissance::Mineur,
            None,
            true,
        );
        assert_eq!(flamme.difficulte(), Difficulte::Normale);
    }

    #[test]
    fn verifier_un_domaine() {
        use Effet::*;
        use Puissance::*;
        let tous = Effet::TOUS;
        for (d, erreur) in [
            (
                domaine(
                    vec![Sort::new("Feu", Attaque, Mineur)],
                    vec![],
                    &[Utilitaire, Soin],
                ),
                "n'est pas permis",
            ),
            (
                domaine(
                    vec![],
                    vec![avec("Grosse impro", Utilitaire, Majeur, None, true)],
                    &tous,
                ),
                "modérée au plus",
            ),
            (
                domaine(
                    vec![],
                    vec![avec("Impro zone", Soin, Mineur, Some(ProprieteSort::Zone), true)],
                    &tous,
                ),
                "jamais de propriété",
            ),
            (
                domaine(
                    vec![avec(
                        "Bouclier tenace",
                        Protection,
                        Mineur,
                        Some(ProprieteSort::Persistant),
                        false,
                    )],
                    vec![],
                    &tous,
                ),
                "ne va pas avec",
            ),
            (
                domaine(
                    vec![avec(
                        "Lumière en zone",
                        Utilitaire,
                        Mineur,
                        Some(ProprieteSort::Zone),
                        false,
                    )],
                    vec![],
                    &tous,
                ),
                "ne va pas avec",
            ),
            (
                domaine(
                    vec![avec(
                        "Effroi tenace",
                        Entrave,
                        Majeur,
                        Some(ProprieteSort::Persistant),
                        false,
                    )],
                    vec![],
                    &tous,
                ),
                "tout le combat",
            ),
            (
                domaine(
                    (0..3)
                        .map(|i| Sort::new(&format!("En trop {i}"), Utilitaire, Mineur))
                        .collect(),
                    vec![],
                    &tous,
                ),
                "sorts appris",
            ),
        ] {
            let erreurs = verifier_domaine(&d);
            assert!(
                erreurs.iter().any(|e| e.contains(erreur)),
                "{erreur} : {erreurs:?}"
            );
        }
    }

    #[test]
    fn verifier_les_domaines_d_un_univers() {
        let un = |nom: &str| Domaine {
            nom: nom.into(),
            ..domaine(vec![], vec![], &Effet::TOUS)
        };
        let deux = [un("A"), un("B")];
        assert!(
            verifier_domaines(&deux)
                .iter()
                .any(|e| e.contains("de 3 à 6 domaines"))
        );
        let trois = [un("A"), un("B"), un("A")];
        let erreurs = verifier_domaines(&trois);
        assert!(erreurs.iter().any(|e| e.contains("existe deux fois")));
        assert!(erreurs.iter().any(|e| e.contains("même nom")));
    }
}
