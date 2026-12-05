//! La magie : puissance, effets, domaines, et le lancer d'un sort (REGLES.md 10).
//!
//! Un sort imite une mécanique que le moteur connaît déjà : une attaque, un soin, une armure, un bonus ou un malus.
//! Il ne peut donc jamais faire plus que ce que le moteur sait arbitrer. Le MJ choisit un sort parmi ceux que le
//! lanceur connaît ; le moteur lance le jet de Magie, fait payer les PM et applique l'effet.
//!

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::combat::{ActionImpossible, Combat, Combattant, Couvert, EffetEnCours, Fiche, RapportAttaque};
use crate::des::{Des, Formule};
use crate::personnage::{Etat, MAGIE};
use crate::resolution::{Degre, Difficulte, Resultat, tester};
use crate::sante_mentale::payer_sante_mentale;
use crate::temps::Moment;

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

// --- Le lancer --------------------------------------------------------------------------------

/// Le sort demandé n'est pas permis par les règles à ce moment-là.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct SortImpossible(pub String);

impl From<ActionImpossible> for SortImpossible {
    fn from(erreur: ActionImpossible) -> Self {
        SortImpossible(erreur.0)
    }
}

fn impossible(message: impl Into<String>) -> SortImpossible {
    SortImpossible(message.into())
}

/// Ce qu'un sort a fait à une cible.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RapportCible {
    pub qui: String,
    /// Une attaque.
    pub attaque: Option<RapportAttaque>,
    /// Un soin.
    pub gain: i32,
    /// Un renfort, une entrave, une protection.
    pub effet: String,
}

/// Ce qu'a donné un sort.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RapportSort {
    pub lanceur: String,
    pub sort: Sort,
    pub test: Resultat,
    pub pm_depenses: i32,
    pub pm_restants: i32,
    /// À court de PM, la vie paie le reste.
    pub pv_puises: i32,
    /// En Horreur, chaque sort coûte aussi de la Santé mentale.
    pub sm_perdue: i32,
    pub cibles: Vec<RapportCible>,
    /// La maladresse : le sort se retourne contre son lanceur.
    pub retour: String,
}

/// Une réussite coûte le prix du sort, un échec la moitié (arrondie au-dessus), une maladresse tout.
pub fn cout_paye(sort: &Sort, test: &Resultat) -> i32 {
    if test.degre == Degre::Echec {
        return (sort.cout() + 1).div_euclid(2);
    }
    sort.cout()
}

/// Où se lance le sort : dans un combat (qui possède les dés et les combattants), ou hors combat.
pub enum Scene<'a> {
    Combat(&'a mut Combat),
    Hors {
        des: &'a mut Des,
        combattants: &'a mut [Combattant],
    },
}

impl Scene<'_> {
    fn en_combat(&self) -> bool {
        matches!(self, Scene::Combat(_))
    }

    fn des(&mut self) -> &mut Des {
        match self {
            Scene::Combat(c) => &mut c.des,
            Scene::Hors { des, .. } => des,
        }
    }

    fn combattant(&self, i: usize) -> Result<&Combattant, SortImpossible> {
        let trouve = match self {
            Scene::Combat(c) => c.combattant(i),
            Scene::Hors { combattants, .. } => combattants.get(i),
        };
        trouve.ok_or_else(|| impossible("Ce combattant n'est pas dans la scène."))
    }

    fn combattant_mut(&mut self, i: usize) -> Result<&mut Combattant, SortImpossible> {
        let trouve = match self {
            Scene::Combat(c) => c.combattant_mut(i),
            Scene::Hors { combattants, .. } => combattants.get_mut(i),
        };
        trouve.ok_or_else(|| impossible("Ce combattant n'est pas dans la scène."))
    }

    fn valeur(&self, qui: usize, competence: &str) -> Result<i32, SortImpossible> {
        match self {
            Scene::Combat(c) => Ok(c.valeur(qui, competence)?),
            Scene::Hors { .. } => self
                .combattant(qui)?
                .valeur(competence)
                .map_err(|e| impossible(e.to_string())),
        }
    }
}

/// Les PM et le suivi des soins magiques d'une fiche, personnage ou PNJ.
struct Suivi<'a> {
    pm: &'a mut i32,
    dernier_soin_magique: &'a mut Option<Moment>,
    lanceurs_en_echec: &'a mut Vec<String>,
    moment_echecs_magie: &'a mut Option<Moment>,
}

fn avec_suivi<R>(fiche: &mut Fiche, f: impl FnOnce(Suivi<'_>) -> R) -> R {
    match fiche {
        Fiche::Personnage(p) => {
            let mut p = p.borrow_mut();
            let p = &mut *p;
            f(Suivi {
                pm: &mut p.pm,
                dernier_soin_magique: &mut p.dernier_soin_magique,
                lanceurs_en_echec: &mut p.lanceurs_en_echec,
                moment_echecs_magie: &mut p.moment_echecs_magie,
            })
        }
        Fiche::Pnj(p) => f(Suivi {
            pm: &mut p.pm,
            dernier_soin_magique: &mut p.dernier_soin_magique,
            lanceurs_en_echec: &mut p.lanceurs_en_echec,
            moment_echecs_magie: &mut p.moment_echecs_magie,
        }),
    }
}

fn perdre_pv(fiche: &mut Fiche, perte: i32) {
    fiche.set_pv((fiche.pv() - perte).max(0));
    if fiche.pv() == 0 && fiche.etat() == Etat::Actif {
        fiche.set_etat(Etat::Mourant);
    }
}

fn modifier_pv(fiche: &mut Fiche, gain: i32) {
    fiche.set_pv(fiche.pv_max().min(fiche.pv() + gain).max(0));
    if fiche.pv() > 0 && matches!(fiche.etat(), Etat::Inconscient | Etat::Stable | Etat::Mourant) {
        fiche.set_etat(Etat::Actif); // soigné, il reprend connaissance
    }
}

/// Les mêmes limites que la Médecine, mais séparées (REGLES.md 10.7).
fn verifier_soin(
    lanceur: &str,
    patient: &mut Combattant,
    moment: Option<Moment>,
) -> Result<(), SortImpossible> {
    let Some(moment) = moment else {
        return Ok(());
    };
    if !moment.periode.demi_journee() {
        return Err(impossible(
            "Pas de soin magique la nuit : la nuit est au repos long.",
        ));
    }
    let nom = patient.nom().to_string();
    avec_suivi(&mut patient.fiche, |s| {
        if *s.dernier_soin_magique == Some(moment) {
            return Err(impossible(format!(
                "{nom} a déjà reçu un soin magique cette demi-journée."
            )));
        }
        if *s.moment_echecs_magie == Some(moment) && s.lanceurs_en_echec.iter().any(|l| l == lanceur) {
            return Err(impossible(format!(
                "{lanceur} a déjà raté un soin sur {nom} cette demi-journée : un autre lanceur peut tenter."
            )));
        }
        Ok(())
    })
}

fn noter_soin(lanceur: &str, patient: &mut Combattant, moment: Option<Moment>, reussi: bool) {
    let Some(moment) = moment else {
        return;
    };
    avec_suivi(&mut patient.fiche, |s| {
        if reussi {
            *s.dernier_soin_magique = Some(moment);
            return;
        }
        if *s.moment_echecs_magie != Some(moment) {
            s.lanceurs_en_echec.clear();
            *s.moment_echecs_magie = Some(moment);
        }
        s.lanceurs_en_echec.push(lanceur.to_string());
    });
}

/// Critique : effet maximum. Réussite majeure : un dé de plus (REGLES.md 10.4).
fn jet_d_effet(des: &mut Des, formule: &str, degre: Degre) -> i32 {
    let (nombre, faces) = formule
        .split_once('d')
        .and_then(|(n, f)| Some((n.parse::<i32>().ok()?, f.parse::<u32>().ok()?)))
        .unwrap_or((1, 6));
    if degre == Degre::Critique {
        return nombre * i32::try_from(faces).unwrap_or(0);
    }
    let base = Formule::lire(formule).map(|f| des.jet(&f)).unwrap_or(0);
    let bonus = if degre == Degre::Majeure {
        i64::from(des.lancer(faces))
    } else {
        0
    };
    i32::try_from(base + bonus).unwrap_or(i32::MAX)
}

/// Lance un sort que le lanceur connaît : jet de Magie, coût, puis l'effet sur chaque cible.
///
/// `moment` : pour la limite des soins magiques ; `coute_sm` : vrai en Horreur.
pub fn lancer(
    mut scene: Scene<'_>,
    lanceur: usize,
    sort: &Sort,
    cibles: &[usize],
    couvert: Couvert,
    moment: Option<Moment>,
    coute_sm: bool,
) -> Result<RapportSort, SortImpossible> {
    let zone = sort.a(ProprieteSort::Zone);
    let maximum = if zone { 2 } else { 1 };
    if sort.effet != Effet::Utilitaire && !(1..=maximum).contains(&cibles.len()) {
        let vise = if zone { "une ou deux cibles" } else { "une cible" };
        return Err(impossible(format!("{} vise {vise}.", sort.nom)));
    }
    let distinctes: BTreeSet<usize> = cibles.iter().copied().collect();
    if distinctes.len() != cibles.len() {
        return Err(impossible("La même cible deux fois."));
    }
    let nom_lanceur = scene.combattant(lanceur)?.nom().to_string();
    if !scene.combattant(lanceur)?.conscient() {
        let etat = scene.combattant(lanceur)?.fiche.etat().valeur();
        return Err(impossible(format!(
            "{nom_lanceur} ne peut pas lancer de sort : il est {etat}."
        )));
    }
    if sort.effet == Effet::Attaque {
        if !scene.en_combat() {
            return Err(impossible(
                "Un sort d'attaque se lance en combat : commence d'abord le combat.",
            ));
        }
        for &cible in cibles {
            let c = scene.combattant(cible)?;
            if c.fiche.etat() == Etat::Mort {
                return Err(impossible(format!("{} est déjà mort.", c.nom())));
            }
        }
    }
    if sort.effet == Effet::Soin {
        for &cible in cibles {
            verifier_soin(&nom_lanceur, scene.combattant_mut(cible)?, moment)?;
        }
    }
    if let Scene::Combat(c) = &mut scene {
        c.action_simple(lanceur)?;
    }

    let modificateur = if sort.effet == Effet::Attaque {
        couvert.valeur()
    } else {
        0
    };
    let valeur = scene.valeur(lanceur, MAGIE)?;
    let en_combat = scene.en_combat();
    let test = tester(scene.des(), valeur, sort.difficulte(), en_combat, modificateur);
    scene.combattant(lanceur)?.cocher(MAGIE, &test);

    // Le prix : les PM d'abord, puis la vie ; en Horreur, la Santé mentale aussi.
    let cout = cout_paye(sort, &test);
    let (depenses, restants) = avec_suivi(&mut scene.combattant_mut(lanceur)?.fiche, |s| {
        let depenses = (*s.pm).min(cout);
        *s.pm -= depenses;
        (depenses, *s.pm)
    });
    let mut rapport = RapportSort {
        lanceur: nom_lanceur.clone(),
        sort: sort.clone(),
        test,
        pm_depenses: depenses,
        pm_restants: restants,
        pv_puises: cout - depenses,
        sm_perdue: 0,
        cibles: Vec::new(),
        retour: String::new(),
    };
    if rapport.pv_puises != 0 {
        perdre_pv(&mut scene.combattant_mut(lanceur)?.fiche, rapport.pv_puises);
    }
    if coute_sm && let Some(p) = scene.combattant(lanceur)?.fiche.personnage().cloned() {
        rapport.sm_perdue = payer_sante_mentale(&mut p.borrow_mut(), cout, moment);
    }

    if test.degre == Degre::Maladresse {
        rapport.retour = retourner(&mut scene, lanceur, sort)?;
    } else if test.reussi() {
        for &cible in cibles {
            let r = appliquer(&mut scene, lanceur, sort, cible, &test)?;
            rapport.cibles.push(r);
        }
    }
    if sort.effet == Effet::Soin {
        for &cible in cibles {
            noter_soin(&nom_lanceur, scene.combattant_mut(cible)?, moment, test.reussi());
        }
    }
    Ok(rapport)
}

fn effet_en_cours(sort: &Sort, valeur: i32, persistant: bool) -> EffetEnCours {
    // L'armure tient tout le combat.
    let mut duree = if sort.effet == Effet::Protection {
        None
    } else {
        sort.puissance.duree()
    };
    if sort.a(ProprieteSort::Persistant) && !persistant {
        // Un renfort persistant dure un round de plus, sans jet.
        duree = duree.map(|d| d + 1);
    }
    EffetEnCours {
        persistant,
        ..EffetEnCours::nouveau(
            &sort.nom,
            sort.effet.valeur(),
            valeur,
            if persistant { None } else { duree },
        )
    }
}

fn appliquer(
    scene: &mut Scene<'_>,
    lanceur: usize,
    sort: &Sort,
    cible: usize,
    test: &Resultat,
) -> Result<RapportCible, SortImpossible> {
    let mut rapport = RapportCible {
        qui: scene.combattant(cible)?.nom().to_string(),
        ..RapportCible::default()
    };
    let p = sort.puissance;
    match sort.effet {
        Effet::Attaque => {
            if let Scene::Combat(c) = scene {
                rapport.attaque =
                    Some(c.toucher_par_sort(lanceur, cible, &sort.nom, p.des_attaque(), *test)?);
            }
            let victime = scene.combattant_mut(cible)?;
            if sort.a(ProprieteSort::Persistant) && victime.fiche.etat() != Etat::Mort {
                victime.effets.push(EffetEnCours {
                    persistant: true,
                    ..EffetEnCours::nouveau(&sort.nom, sort.effet.valeur(), 0, None)
                });
                rapport.effet =
                    "persistant : jet de Constitution au début de chacun de ses tours".to_string();
            }
        }
        Effet::Soin => {
            let gain = jet_d_effet(scene.des(), p.des_soin(), test.degre);
            let victime = scene.combattant_mut(cible)?;
            let avant = victime.fiche.pv();
            modifier_pv(&mut victime.fiche, gain);
            rapport.gain = victime.fiche.pv() - avant;
        }
        Effet::Protection => {
            scene
                .combattant_mut(cible)?
                .effets
                .push(effet_en_cours(sort, p.protection(), false));
            rapport.effet = format!("armure +{} jusqu'à la fin du combat", p.protection());
        }
        Effet::Renfort | Effet::Entrave => {
            let valeur = if sort.effet == Effet::Renfort {
                p.modificateur()
            } else {
                -p.modificateur()
            };
            let persistant = sort.effet == Effet::Entrave && sort.a(ProprieteSort::Persistant);
            let effet = effet_en_cours(sort, valeur, persistant);
            let duree = if persistant {
                "jusqu'à ce qu'il réussisse un jet de Volonté".to_string()
            } else {
                match effet.rounds {
                    None => "tout le combat".to_string(),
                    Some(r) => format!("{r} round{}", if r > 1 { "s" } else { "" }),
                }
            };
            scene.combattant_mut(cible)?.effets.push(effet);
            rapport.effet = format!("{valeur:+} à ses jets, {duree}");
        }
        Effet::Utilitaire => {}
    }
    Ok(rapport)
}

/// La maladresse : le lanceur subit l'effet en mineur s'il était nocif, 1d6 dégâts sinon (REGLES.md 10.4).
fn retourner(scene: &mut Scene<'_>, lanceur: usize, sort: &Sort) -> Result<String, SortImpossible> {
    let malus = -Puissance::Mineur.modificateur();
    if sort.effet == Effet::Entrave {
        let c = scene.combattant_mut(lanceur)?;
        c.effets.push(EffetEnCours::nouveau(
            &sort.nom,
            Effet::Entrave.valeur(),
            malus,
            Some(1),
        ));
        return Ok(format!(
            "{} subit son propre sort : {malus} à ses jets pendant 1 round.",
            c.nom()
        ));
    }
    let formule = if sort.effet == Effet::Attaque {
        Puissance::Mineur.des_attaque()
    } else {
        DEGATS_RETOURNES
    };
    let degats = Formule::lire(formule).map(|f| scene.des().jet(&f)).unwrap_or(0);
    let degats = i32::try_from(degats).unwrap_or(0);
    let c = scene.combattant_mut(lanceur)?;
    perdre_pv(&mut c.fiche, degats);
    Ok(format!(
        "Le sort se retourne contre {} : {degats} dégâts ({} PV).",
        c.nom(),
        c.fiche.pv()
    ))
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

    // --- Le lancer (tests de la 0.3, avec Elara : Magie 50, 14 PM, 23 PV ; Pyromancie et Guérison) ---

    use crate::combat::{Combat, Combattant, Decor, FichePnj, OptionsCombat, partager};
    use crate::des::Des;
    use crate::personnage::{Caracteristique, Personnage};
    use crate::reglages::Curseur;
    use crate::resolution::Degre;
    use crate::temps::{Moment, Periode};

    const MATIN: Moment = Moment {
        jour: 1,
        periode: Periode::Matin,
    };
    const APRES_MIDI: Moment = Moment {
        jour: 1,
        periode: Periode::ApresMidi,
    };
    const NUIT: Moment = Moment {
        jour: 1,
        periode: Periode::Nuit,
    };

    fn fiche_elara() -> Personnage {
        use Caracteristique::*;
        let caracs = [
            (Force, 35),
            (Constitution, 45),
            (Dexterite, 50),
            (Intelligence, 60),
            (Volonte, 70),
            (Presence, 40),
        ];
        let competences = [
            ("Magie", 50),
            ("Esquive", 55),
            ("Survie", 30),
            ("Médecine", 50),
            ("Perception", 55),
        ];
        let mut p = Personnage::nouveau(
            "Elara",
            "Mage",
            caracs.into_iter().collect(),
            competences.iter().map(|(n, v)| (n.to_string(), *v)).collect(),
            "m",
            "l",
            "d",
        );
        p.bonus_pv = 15;
        p.domaines = vec!["Pyromancie".into(), "Guérison".into()];
        p.pv = p.pv_max();
        p.pm = p.pm_max();
        p
    }

    fn elara() -> Combattant {
        Combattant::nouveau(partager(fiche_elara()), "joueur", None, None)
    }

    fn brigand(pv: i32) -> Combattant {
        let mut f = FichePnj::nouvelle("Brigand", 45, pv);
        f.dexterite = 40;
        Combattant::nouveau(f, "ennemis", None, None)
    }

    fn combat(combattants: Vec<Combattant>, des: &[u32]) -> Combat {
        let options = OptionsCombat {
            curseur: Curseur::Standard,
            surpris: Vec::new(),
            tour_par_tour: true,
            decor: Decor::default(),
            carte: None,
        };
        Combat::nouveau(Des::truques(des), combattants, options)
    }

    fn sort(nom: &str, effet: Effet, puissance: Puissance, propriete: Option<ProprieteSort>) -> Sort {
        Sort {
            propriete,
            ..Sort::new(nom, effet, puissance)
        }
    }

    fn trait_de_feu() -> Sort {
        sort("Trait de feu", Effet::Attaque, Puissance::Modere, None)
    }

    fn apaiser() -> Sort {
        sort("Apaiser", Effet::Soin, Puissance::Mineur, None)
    }

    fn en_combat(
        c: &mut Combat,
        s: &Sort,
        cibles: &[usize],
        couvert: Couvert,
    ) -> Result<RapportSort, SortImpossible> {
        lancer(Scene::Combat(c), 0, s, cibles, couvert, None, false)
    }

    fn hors(
        des: &[u32],
        cs: &mut [Combattant],
        lanceur: usize,
        s: &Sort,
        cibles: &[usize],
        moment: Option<Moment>,
    ) -> Result<RapportSort, SortImpossible> {
        let mut des = Des::truques(des);
        lancer(
            Scene::Hors {
                des: &mut des,
                combattants: cs,
            },
            lanceur,
            s,
            cibles,
            Couvert::Aucun,
            moment,
            false,
        )
    }

    #[test]
    fn trait_de_feu_en_combat() {
        let mut c = combat(vec![elara(), brigand(20)], &[30, 3, 4]);
        let r = en_combat(&mut c, &trait_de_feu(), &[1], Couvert::Aucun).unwrap();
        assert_eq!((r.test.degre, r.pm_depenses), (Degre::Reussite, 3));
        assert_eq!(c.combattants[0].fiche.personnage().unwrap().borrow().pm, 11);
        let blessure = r.cibles[0].attaque.as_ref().unwrap().blessure.as_ref().unwrap();
        assert_eq!(blessure.degats, 7);
        assert_eq!(c.combattants[1].fiche.pv(), 13);
    }

    #[test]
    fn le_couvert_gene_et_l_echec_coute_la_moitie() {
        let mut c = combat(vec![elara(), brigand(20)], &[45]);
        let r = en_combat(&mut c, &trait_de_feu(), &[1], Couvert::Partiel).unwrap();
        assert_eq!(r.test.valeur, 30);
        assert!(!r.test.reussi());
        let mut c = combat(vec![elara(), brigand(20)], &[80]);
        let r = en_combat(&mut c, &trait_de_feu(), &[1], Couvert::Aucun).unwrap();
        assert!(!r.test.reussi() && r.pm_depenses == 2 && c.combattants[1].fiche.pv() == 20);
    }

    #[test]
    fn la_maladresse_se_retourne() {
        let mut c = combat(vec![elara(), brigand(20)], &[100, 4]);
        let r = en_combat(&mut c, &trait_de_feu(), &[1], Couvert::Aucun).unwrap();
        assert_eq!((r.test.degre, r.pm_depenses), (Degre::Maladresse, 3));
        assert_eq!(c.combattants[0].fiche.pv(), 19);
        assert!(r.retour.contains("se retourne") && c.combattants[1].fiche.pv() == 20);
    }

    #[test]
    fn a_court_de_pm_on_puise_dans_sa_vie() {
        let e = elara();
        if let Some(p) = e.fiche.personnage() {
            p.borrow_mut().pm = 1;
        }
        let mut c = combat(vec![e, brigand(20)], &[30, 1, 1]);
        let r = en_combat(&mut c, &trait_de_feu(), &[1], Couvert::Aucun).unwrap();
        let pm = c.combattants[0].fiche.personnage().unwrap().borrow().pm;
        assert_eq!(
            (r.pm_depenses, r.pv_puises, pm, c.combattants[0].fiche.pv()),
            (1, 2, 0, 21)
        );
    }

    #[test]
    fn un_sort_d_attaque_se_lance_en_combat_et_vise_ses_cibles() {
        let mut cs = [elara(), brigand(20)];
        let e = hors(&[30], &mut cs, 0, &trait_de_feu(), &[1], None).unwrap_err();
        assert!(e.0.contains("en combat"));
        let gerbe = sort(
            "Gerbe de flammes",
            Effet::Attaque,
            Puissance::Modere,
            Some(ProprieteSort::Zone),
        );
        let mut c = combat(vec![elara(), brigand(20), brigand(20)], &[30, 1, 2, 3, 4]);
        let r = en_combat(&mut c, &gerbe, &[1, 2], Couvert::Aucun).unwrap();
        let degats: Vec<i32> = r
            .cibles
            .iter()
            .map(|x| x.attaque.as_ref().unwrap().blessure.as_ref().unwrap().degats)
            .collect();
        assert_eq!((degats, r.pm_depenses), (vec![3, 7], 4));
        let e = en_combat(&mut c, &trait_de_feu(), &[1, 2], Couvert::Aucun).unwrap_err();
        assert!(e.0.contains("une cible"));
    }

    #[test]
    fn protection_et_renfort() {
        let mut c = combat(vec![elara(), brigand(20)], &[30, 30]);
        let peau = sort("Peau de braise", Effet::Protection, Puissance::Modere, None);
        en_combat(&mut c, &peau, &[0], Couvert::Aucun).unwrap();
        assert_eq!(c.combattants[0].protection(), 2);
        c.fin_de_tour();
        c.fin_de_tour();
        assert_eq!(c.combattants[0].protection(), 2);
        let benediction = sort("Bénédiction", Effet::Renfort, Puissance::Modere, None);
        en_combat(&mut c, &benediction, &[0], Couvert::Aucun).unwrap();
        assert_eq!(c.combattants[0].valeur("Esquive").unwrap(), 75);
        c.fin_de_tour();
        c.fin_de_tour();
        assert_eq!(c.combattants[0].valeur("Esquive").unwrap(), 55);
    }

    #[test]
    fn hors_combat_un_renfort_vaut_pour_le_prochain_jet() {
        let mut cs = [elara()];
        let rechauffer = Sort {
            improvisation: true,
            ..sort(
                "Réchauffer un allié transi",
                Effet::Renfort,
                Puissance::Mineur,
                None,
            )
        };
        hors(&[30], &mut cs, 0, &rechauffer, &[0], None).unwrap();
        assert_eq!(cs[0].valeur("Survie").unwrap(), 40);
        cs[0].consommer_effets_du_jet();
        assert_eq!(cs[0].valeur("Survie").unwrap(), 30);
    }

    #[test]
    fn brasier_persistant_et_ses_sauvegardes() {
        let brasier = sort(
            "Brasier",
            Effet::Attaque,
            Puissance::Majeur,
            Some(ProprieteSort::Persistant),
        );
        let mut c = combat(vec![elara(), brigand(20)], &[20, 2, 2, 2, 80, 2, 10]);
        en_combat(&mut c, &brasier, &[1], Couvert::Aucun).unwrap();
        assert_eq!(c.combattants[1].fiche.pv(), 14);
        assert!(c.combattants[1].effets[0].persistant);
        c.fin_de_tour();
        assert_eq!(c.combattants[1].fiche.pv(), 12);
        let derniere = c.sauvegardes.last().unwrap();
        assert!(derniere.degats == 2 && !derniere.fini);
        c.fin_de_tour();
        c.fin_de_tour();
        assert!(c.sauvegardes.last().unwrap().fini);
        assert!(c.combattants[1].effets.is_empty() && c.combattants[1].fiche.pv() == 12);
    }

    #[test]
    fn le_soin_magique_a_sa_propre_limite() {
        let mut cs = [elara()];
        cs[0].fiche.set_pv(10);
        let plaies = sort("Refermer les plaies", Effet::Soin, Puissance::Modere, None);
        hors(&[30, 4], &mut cs, 0, &plaies, &[0], Some(MATIN)).unwrap();
        assert_eq!(cs[0].fiche.pv(), 14);
        let e = hors(&[30], &mut cs, 0, &apaiser(), &[0], Some(MATIN)).unwrap_err();
        assert!(e.0.contains("déjà reçu un soin magique"));
        let e = hors(&[30], &mut cs, 0, &apaiser(), &[0], Some(NUIT)).unwrap_err();
        assert!(e.0.contains("la nuit"));
    }

    #[test]
    fn apres_un_soin_rate_un_autre_lanceur_peut_tenter() {
        let mut soeur = FichePnj::nouvelle("Sœur Agnès", 20, 10);
        soeur.competences.insert("Magie".into(), 60);
        soeur.pm = 10;
        let mut cs = [elara(), Combattant::nouveau(soeur, "allies", None, None)];
        cs[0].fiche.set_pv(10);
        hors(&[80], &mut cs, 0, &apaiser(), &[0], Some(MATIN)).unwrap();
        let e = hors(&[30], &mut cs, 0, &apaiser(), &[0], Some(MATIN)).unwrap_err();
        assert!(e.0.contains("un autre lanceur"));
        let r = hors(&[50, 2], &mut cs, 1, &apaiser(), &[0], Some(MATIN)).unwrap();
        assert_eq!(r.cibles[0].gain, 2);
        assert_eq!(cs[1].fiche.pnj().unwrap().pm, 9);
    }

    #[test]
    fn un_soin_critique_rend_le_maximum() {
        let mut cs = [elara()];
        cs[0].fiche.set_pv(5);
        let grace = sort("Grâce de vie", Effet::Soin, Puissance::Majeur, None);
        let r = hors(&[5], &mut cs, 0, &grace, &[0], Some(APRES_MIDI)).unwrap();
        assert_eq!((r.test.degre, r.cibles[0].gain), (Degre::Critique, 12));
    }

    #[test]
    fn en_horreur_un_sort_coute_aussi_de_la_sante_mentale() {
        let mut cs = [elara()];
        let flamme = Sort {
            improvisation: true,
            ..sort(
                "Allumer ou souffler une flamme",
                Effet::Utilitaire,
                Puissance::Mineur,
                None,
            )
        };
        let mut des = Des::truques(&[30]);
        let scene = Scene::Hors {
            des: &mut des,
            combattants: &mut cs,
        };
        let r = lancer(scene, 0, &flamme, &[], Couvert::Aucun, Some(MATIN), true).unwrap();
        assert_eq!(r.sm_perdue, 1);
        assert_eq!(cs[0].fiche.personnage().unwrap().borrow().sm, 69);
    }
}
