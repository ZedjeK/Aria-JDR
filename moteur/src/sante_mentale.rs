//! La Santé mentale : chocs, crises, troubles durables, folie et récupération (REGLES.md section 9).
//!
//! Le MJ choisit un choc dans la liste fermée [`Choc`] ; le code calcule la gravité finale, lance les dés et applique
//! les conséquences.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::des::{Des, Formule};
use crate::personnage::Personnage;
use crate::reglages::{Curseur, Jalon};
use crate::resolution::{Difficulte, Resultat, tester};
use crate::soins::{Soigneur, SoinImpossible, gain_selon_degre};
use crate::temps::{Moment, Periode};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Gravite {
    Leger = 1,
    Serieux = 2,
    Grave = 3,
    Absolue = 4,
}

impl Gravite {
    fn depuis_niveau(niveau: i32) -> Option<Self> {
        match niveau {
            1 => Some(Gravite::Leger),
            2 => Some(Gravite::Serieux),
            3 => Some(Gravite::Grave),
            4 => Some(Gravite::Absolue),
            _ => None,
        }
    }

    /// Les pertes de SM (si le test est réussi, s'il est raté) (REGLES.md 9.2).
    pub fn pertes(self) -> (&'static str, &'static str) {
        match self {
            Gravite::Leger => ("0", "1d3"),
            Gravite::Serieux => ("1", "1d6"),
            Gravite::Grave => ("1d3", "1d10"),
            Gravite::Absolue => ("1d6", "1d20"),
        }
    }

    /// Le nom de la gravité en majuscules, comme dans la 0.3 (`LEGER`).
    pub fn nom(self) -> &'static str {
        match self {
            Gravite::Leger => "LEGER",
            Gravite::Serieux => "SERIEUX",
            Gravite::Grave => "GRAVE",
            Gravite::Absolue => "ABSOLUE",
        }
    }
}

macro_rules! chocs {
    ($($variante:ident = $nom:literal, $description:literal, $gravite:ident;)*) => {
        /// La liste fermée des chocs (REGLES.md 9.3).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Choc {
            $($variante),*
        }

        impl Choc {
            pub const TOUS: &'static [Choc] = &[$(Choc::$variante),*];

            /// Le nom du choc dans la liste fermée des outils du MJ et dans `chocs_vecus` (`CADAVRE_INCONNU`).
            pub fn nom(self) -> &'static str {
                match self {
                    $(Choc::$variante => $nom),*
                }
            }

            pub fn description(self) -> &'static str {
                match self {
                    $(Choc::$variante => $description),*
                }
            }

            /// La gravité de base.
            pub fn gravite(self) -> Gravite {
                match self {
                    $(Choc::$variante => Gravite::$gravite),*
                }
            }
        }
    };
}

chocs! {
    CadavreInconnu = "CADAVRE_INCONNU", "Découvrir le cadavre d'un inconnu", Leger;
    ViolenceBrutale = "VIOLENCE_BRUTALE", "Assister à une violence brutale", Leger;
    BlessureAtroce = "BLESSURE_ATROCE", "Voir une blessure atroce ou une mutilation", Leger;
    PiegeDansLeNoir = "PIEGE_DANS_LE_NOIR", "Rester piégé dans le noir ou dans un espace confiné", Leger;
    PhenomeneEtrange = "PHENOMENE_ETRANGE", "Vivre un phénomène étrange et inexpliqué", Leger;
    PremierMeurtre = "PREMIER_MEURTRE", "Tuer un humain pour la première fois", Serieux;
    MortDUnAllie = "MORT_D_UN_ALLIE", "Voir mourir un allié", Serieux;
    Torture = "TORTURE", "Subir la torture ou une humiliation extrême", Serieux;
    FrolerLaMort = "FROLER_LA_MORT", "Frôler la mort (tomber à 0 PV)", Serieux;
    Charnier = "CHARNIER", "Découvrir un charnier ou plusieurs corps mutilés", Serieux;
    SurnaturelIndeniable = "SURNATUREL_INDENIABLE", "Voir un phénomène surnaturel indéniable", Serieux;
    TrahirSaParole = "TRAHIR_SA_PAROLE", "Trahir sa parole ou ses propres principes", Serieux;
    PerteDuLien = "PERTE_DU_LIEN", "Perdre son lien (mort ou trahison)", Grave;
    Massacre = "MASSACRE", "Assister à un massacre ou à une atrocité de masse", Grave;
    Possession = "POSSESSION", "Être possédé ou contrôlé mentalement", Grave;
    Transformation = "TRANSFORMATION", "Voir son propre corps se transformer", Grave;
    EntiteCosmique = "ENTITE_COSMIQUE", "Contempler une entité cosmique ou divine", Absolue;
    VeriteBrisee = "VERITE_BRISEE", "Découvrir une vérité qui brise la réalité", Absolue;
    Double = "DOUBLE", "Se retrouver face à son propre double ou à son propre cadavre", Absolue;
}

impl Choc {
    pub fn depuis_nom(nom: &str) -> Option<Self> {
        Self::TOUS.iter().copied().find(|c| c.nom() == nom)
    }
}

/// En plein combat, ces chocs ne comptent qu'en Réaliste (REGLES.md 9.3).
pub const CHOCS_DE_COMBAT: [Choc; 2] = [Choc::PremierMeurtre, Choc::MortDUnAllie];
/// Après trois chocs du même type, ce type descend d'un cran.
pub const ACCOUTUMANCE: i32 = 3;
pub const SEUIL_CRISE: i64 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Crise {
    Panique,
    Paralysie,
    Fuite,
    Rage,
    Hallucination,
}

impl Crise {
    pub const TOUTES: [Crise; 5] = [
        Crise::Panique,
        Crise::Paralysie,
        Crise::Fuite,
        Crise::Rage,
        Crise::Hallucination,
    ];

    pub fn valeur(self) -> &'static str {
        match self {
            Crise::Panique => "panique",
            Crise::Paralysie => "paralysie",
            Crise::Fuite => "fuite",
            Crise::Rage => "rage",
            Crise::Hallucination => "hallucination",
        }
    }
}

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

/// Ce que l'univers change aux chocs (REGLES.md 1.2 et 9.3).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReglagesMentaux {
    pub curseur: Curseur,
    pub monde_impitoyable: bool,
    /// Descendent d'un cran.
    pub chocs_banals: BTreeSet<Choc>,
    /// Ne déclenchent plus de test.
    pub chocs_normaux: BTreeSet<Choc>,
}

/// Ce qu'a donné un choc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RapportChoc {
    pub perso: String,
    pub choc: Choc,
    /// `None` : pas de test.
    pub gravite: Option<Gravite>,
    pub test: Option<Resultat>,
    pub perte: i64,
    pub sm_apres: i32,
    pub crise: Option<Crise>,
    /// En rounds.
    pub duree_crise: u32,
    pub trouble: Option<Trouble>,
    pub folie: bool,
}

fn vecus(perso: &Personnage, choc: Choc) -> i32 {
    perso.chocs_vecus.get(choc.nom()).copied().unwrap_or(0)
}

/// La gravité après les modificateurs et les réglages, ou `None` si le choc ne déclenche pas de test.
pub fn gravite_finale(
    perso: &Personnage,
    choc: Choc,
    reglages: &ReglagesMentaux,
    concerne_lien: bool,
    en_combat: bool,
) -> Option<Gravite> {
    if choc == Choc::PremierMeurtre && vecus(perso, choc) > 0 {
        return None; // ce n'est plus la première fois
    }
    if en_combat && CHOCS_DE_COMBAT.contains(&choc) && reglages.curseur != Curseur::Realiste {
        return None;
    }
    if reglages.chocs_normaux.contains(&choc) {
        return None;
    }
    let mut niveau = choc.gravite() as i32;
    // Perdre son lien le concerne déjà : pas deux fois.
    if concerne_lien && choc != Choc::PerteDuLien {
        niveau += 1;
    }
    if vecus(perso, choc) >= ACCOUTUMANCE {
        niveau -= 1;
    }
    if reglages.chocs_banals.contains(&choc) {
        niveau -= 1;
    }
    let gravite = Gravite::depuis_niveau(niveau.min(Gravite::Absolue as i32))?;
    if gravite == Gravite::Leger && reglages.monde_impitoyable {
        return None;
    }
    if reglages.curseur == Curseur::Heroique && gravite < Gravite::Grave {
        return None;
    }
    Some(gravite)
}

fn jet(des: &mut Des, formule: &str) -> i64 {
    Formule::lire(formule).map(|f| des.jet(&f)).unwrap_or(0)
}

/// Applique un choc : test de SM, perte, puis crise, trouble ou folie (REGLES.md 9.2 à 9.4).
pub fn subir_choc(
    des: &mut Des,
    perso: &mut Personnage,
    choc: Choc,
    moment: Moment,
    reglages: &ReglagesMentaux,
    concerne_lien: bool,
    en_combat: bool,
) -> RapportChoc {
    let gravite = gravite_finale(perso, choc, reglages, concerne_lien, en_combat);
    *perso.chocs_vecus.entry(choc.nom().to_string()).or_insert(0) += 1;
    let mut rapport = RapportChoc {
        perso: perso.nom.clone(),
        choc,
        gravite,
        test: None,
        perte: 0,
        sm_apres: perso.sm,
        crise: None,
        duree_crise: 0,
        trouble: None,
        folie: false,
    };
    let Some(gravite) = gravite else {
        return rapport;
    };
    if perso.folie {
        return rapport;
    }

    nouveau_jour(perso, moment);
    let test = tester(des, perso.sm, Difficulte::Normale, false, 0);
    let (perte_reussie, perte_ratee) = gravite.pertes();
    let perte = jet(des, if test.reussi() { perte_reussie } else { perte_ratee });
    let perte_i32 = i32::try_from(perte).unwrap_or(i32::MAX);
    perso.sm = (perso.sm - perte_i32).max(0);
    perso.perte_sm_jour += perte_i32;
    rapport.test = Some(test);
    rapport.perte = perte;
    rapport.sm_apres = perso.sm;

    if perso.sm == 0 {
        perso.folie = true;
        rapport.folie = true;
        return rapport;
    }
    if perte >= SEUIL_CRISE {
        let i = des.lancer(Crise::TOUTES.len() as u32) as usize;
        rapport.crise = Crise::TOUTES.get(i.saturating_sub(1)).copied();
        rapport.duree_crise = des.lancer(6);
    }
    if !perso.trouble_aujourd_hui && perso.perte_sm_jour * 5 >= perso.sm_debut_jour {
        let i = des.lancer(TypeTrouble::TOUS.len() as u32) as usize;
        if let Some(type_trouble) = TypeTrouble::TOUS.get(i.saturating_sub(1)).copied() {
            let trouble = Trouble {
                type_trouble,
                seuil: perso.sm_debut_jour,
                origine: choc.description().to_string(),
            };
            perso.troubles.push(trouble.clone());
            perso.trouble_aujourd_hui = true;
            rapport.trouble = Some(trouble);
        }
    }
    rapport
}

/// Le prix d'un sort en Horreur (REGLES.md 10.8) : la SM baisse, et la folie guette à 0. Ce n'est pas un choc : ni
/// test, ni crise ; la perte compte quand même dans celles du jour.
pub fn payer_sante_mentale(perso: &mut Personnage, perte: i32, moment: Option<Moment>) -> i32 {
    if let Some(moment) = moment {
        nouveau_jour(perso, moment);
    }
    let perte = perte.min(perso.sm);
    perso.sm -= perte;
    perso.perte_sm_jour += perte;
    if perso.sm == 0 {
        perso.folie = true;
    }
    perte
}

/// Remet à zéro le compte des pertes du jour quand la journée change.
fn nouveau_jour(perso: &mut Personnage, moment: Moment) {
    if perso.jour_sm != Some(moment.jour) {
        perso.jour_sm = Some(moment.jour);
        perso.sm_debut_jour = perso.sm;
        perso.perte_sm_jour = 0;
        perso.trouble_aujourd_hui = false;
    }
}

/// On ne peut pas sauver ce personnage de la folie.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct SauvetageImpossible(pub String);

/// Dépense un point de destin pour arracher le perso à la folie : il reste à 1 en SM.
pub fn sauver_de_la_folie(perso: &mut Personnage) -> Result<(), SauvetageImpossible> {
    if !perso.folie {
        return Err(SauvetageImpossible(format!(
            "{} n'a pas sombré dans la folie.",
            perso.nom
        )));
    }
    if perso.points_destin <= 0 {
        return Err(SauvetageImpossible(format!(
            "{} n'a plus de point de destin.",
            perso.nom
        )));
    }
    perso.points_destin -= 1;
    perso.folie = false;
    perso.sm = 1;
    Ok(())
}

// --- Récupération (REGLES.md 9.5) ---------------------------------------------------------

/// Ce qu'a donné une récupération.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RapportRecuperation {
    pub perso: String,
    pub gain: i32,
    pub sm_apres: i32,
    pub test: Option<Resultat>,
    pub troubles_gueris: Vec<Trouble>,
}

fn recuperer(perso: &mut Personnage, gain: i32, test: Option<Resultat>) -> RapportRecuperation {
    let sm_max = perso.sm_max();
    perso.sm = sm_max.min(perso.sm + gain).max(0);
    // Le seuil ne peut pas dépasser la SM max (si le Mythe l'a fait baisser entre-temps).
    let (gueris, restants): (Vec<Trouble>, Vec<Trouble>) = perso
        .troubles
        .drain(..)
        .partition(|t| perso.sm >= t.seuil.min(sm_max));
    perso.troubles = restants;
    RapportRecuperation {
        perso: perso.nom.clone(),
        gain,
        sm_apres: perso.sm,
        test,
        troubles_gueris: gueris,
    }
}

fn verifier_pas_fou(perso: &Personnage) -> Result<(), SoinImpossible> {
    if perso.folie {
        return Err(SoinImpossible(format!("{} a sombré dans la folie.", perso.nom)));
    }
    Ok(())
}

/// Pendant le repos long, un jet de Perspicacité ou de Médecine, une fois par nuit. Le soignant peut être un
/// personnage ou un PNJ. `modificateur` : +10 avec un niveau de vie confortable.
pub fn therapie(
    des: &mut Des,
    soignant: &mut dyn Soigneur,
    patient: &mut Personnage,
    moment: Moment,
    competence: &str,
    modificateur: i32,
) -> Result<RapportRecuperation, SoinImpossible> {
    verifier_pas_fou(patient)?;
    if competence != "Perspicacité" && competence != "Médecine" {
        return Err(SoinImpossible(
            "La thérapie se fait en Perspicacité ou en Médecine.".into(),
        ));
    }
    if moment.periode != Periode::Nuit {
        return Err(SoinImpossible(
            "La thérapie accompagne le repos long, la nuit.".into(),
        ));
    }
    if patient.derniere_therapie == Some(moment) {
        return Err(SoinImpossible(format!(
            "{} a déjà eu sa thérapie cette nuit.",
            patient.nom
        )));
    }
    let valeur = soignant.valeur(competence)?;
    patient.derniere_therapie = Some(moment);
    let test = tester(des, valeur, Difficulte::Normale, false, modificateur);
    soignant.cocher(competence, &test);
    let gain = gain_selon_degre(des, test.degre);
    Ok(recuperer(patient, gain, Some(test)))
}

/// Du temps avec son lien, ou une longue discussion avec quelqu'un : +1d3, une fois par jour. Un lien à charge
/// (REGLES.md 13.7) rend 1d6 ; si sa semaine n'a pas été payée, le temps passé avec lui ne rend rien.
pub fn discussion(
    des: &mut Des,
    perso: &mut Personnage,
    moment: Moment,
    avec_son_lien: bool,
) -> Result<RapportRecuperation, SoinImpossible> {
    verifier_pas_fou(perso)?;
    if avec_son_lien && perso.lien_a_charge && !perso.charge_payee {
        return Err(SoinImpossible(format!(
            "{} n'a pas pu subvenir aux besoins de son lien cette semaine : le temps passé avec lui ne le réconforte \
             pas.",
            perso.nom
        )));
    }
    if perso.derniere_discussion == Some(moment.jour) {
        return Err(SoinImpossible(format!(
            "{} a déjà eu sa discussion aujourd'hui.",
            perso.nom
        )));
    }
    perso.derniere_discussion = Some(moment.jour);
    let formule = if avec_son_lien && perso.lien_a_charge {
        "1d6"
    } else {
        "1d3"
    };
    let gain = i32::try_from(jet(des, formule)).unwrap_or(0);
    Ok(recuperer(perso, gain, None))
}

/// Le gain de SM d'un jalon, ou `None` s'il n'en donne pas.
pub fn gain_jalon(jalon: Jalon) -> Option<&'static str> {
    match jalon {
        Jalon::Objectif => Some("1d6"),
        Jalon::Arc | Jalon::Motivation => Some("1d10"),
        Jalon::Session => None,
    }
}

/// Un objectif, une quête, un arc ou une motivation accomplis remontent le moral.
pub fn jalon_atteint(
    des: &mut Des,
    perso: &mut Personnage,
    jalon: Jalon,
) -> Result<RapportRecuperation, SoinImpossible> {
    verifier_pas_fou(perso)?;
    let gain = gain_jalon(jalon)
        .map(|f| i32::try_from(jet(des, f)).unwrap_or(0))
        .unwrap_or(0);
    Ok(recuperer(perso, gain, None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::personnage::creer_personnage;
    use crate::progression::tests::netrunner;

    const JOUR_1: Moment = Moment {
        jour: 1,
        periode: Periode::Matin,
    };
    const NUIT_1: Moment = Moment {
        jour: 1,
        periode: Periode::Nuit,
    };

    /// Kaito : Volonté 50, donc 50 en SM ; Perspicacité 40.
    fn kaito(sm: Option<i32>) -> Personnage {
        let mut p = creer_personnage(&netrunner()).unwrap();
        if let Some(sm) = sm {
            p.sm = sm;
        }
        p
    }

    fn defaut() -> ReglagesMentaux {
        ReglagesMentaux::default()
    }

    fn choc(des: &[u32], perso: &mut Personnage, c: Choc, moment: Moment) -> RapportChoc {
        subir_choc(&mut Des::truques(des), perso, c, moment, &defaut(), false, false)
    }

    fn gravite(perso: &Personnage, c: Choc, r: &ReglagesMentaux) -> Option<Gravite> {
        gravite_finale(perso, c, r, false, false)
    }

    #[test]
    fn gravite_de_base_et_lien() {
        assert_eq!(
            gravite(&kaito(None), Choc::CadavreInconnu, &defaut()),
            Some(Gravite::Leger)
        );
        assert_eq!(
            gravite(&kaito(None), Choc::Massacre, &defaut()),
            Some(Gravite::Grave)
        );
        let k = kaito(None);
        assert_eq!(
            gravite_finale(&k, Choc::MortDUnAllie, &defaut(), true, false),
            Some(Gravite::Grave)
        );
        assert_eq!(
            gravite_finale(&k, Choc::PerteDuLien, &defaut(), true, false),
            Some(Gravite::Grave)
        );
        assert_eq!(
            gravite_finale(&k, Choc::Double, &defaut(), true, false),
            Some(Gravite::Absolue)
        );
    }

    #[test]
    fn accoutumance_apres_trois_chocs() {
        let mut p = kaito(None);
        p.chocs_vecus.insert("CHARNIER".into(), 3);
        assert_eq!(gravite(&p, Choc::Charnier, &defaut()), Some(Gravite::Leger));
        p.chocs_vecus.insert("CADAVRE_INCONNU".into(), 3);
        assert_eq!(gravite(&p, Choc::CadavreInconnu, &defaut()), None);
    }

    #[test]
    fn normalite_impitoyable_et_heroique() {
        let r = ReglagesMentaux {
            chocs_banals: [Choc::SurnaturelIndeniable].into(),
            chocs_normaux: [Choc::Massacre].into(),
            ..defaut()
        };
        assert_eq!(
            gravite(&kaito(None), Choc::SurnaturelIndeniable, &r),
            Some(Gravite::Leger)
        );
        assert_eq!(gravite(&kaito(None), Choc::Massacre, &r), None);
        let r = ReglagesMentaux {
            monde_impitoyable: true,
            ..defaut()
        };
        assert_eq!(gravite(&kaito(None), Choc::CadavreInconnu, &r), None);
        assert_eq!(gravite(&kaito(None), Choc::Charnier, &r), Some(Gravite::Serieux));
        let r = ReglagesMentaux {
            curseur: Curseur::Heroique,
            ..defaut()
        };
        assert_eq!(gravite(&kaito(None), Choc::Torture, &r), None);
        assert_eq!(gravite(&kaito(None), Choc::Massacre, &r), Some(Gravite::Grave));
    }

    #[test]
    fn chocs_de_combat_seulement_en_realiste() {
        let k = kaito(None);
        assert_eq!(
            gravite_finale(&k, Choc::MortDUnAllie, &defaut(), false, true),
            None
        );
        let realiste = ReglagesMentaux {
            curseur: Curseur::Realiste,
            ..defaut()
        };
        assert_eq!(
            gravite_finale(&k, Choc::MortDUnAllie, &realiste, false, true),
            Some(Gravite::Serieux)
        );
        assert_eq!(gravite(&k, Choc::MortDUnAllie, &defaut()), Some(Gravite::Serieux));
    }

    #[test]
    fn premier_meurtre_une_seule_fois() {
        let mut p = kaito(None);
        choc(&[30, 1], &mut p, Choc::PremierMeurtre, JOUR_1);
        assert_eq!(gravite(&p, Choc::PremierMeurtre, &defaut()), None);
    }

    #[test]
    fn choc_leger_reussi_ne_coute_rien() {
        let mut p = kaito(None);
        let r = choc(&[30], &mut p, Choc::CadavreInconnu, JOUR_1);
        assert!(r.test.unwrap().reussi());
        assert_eq!((r.perte, p.sm), (0, 50));
    }

    #[test]
    fn choc_sans_test_compte_quand_meme_pour_l_accoutumance() {
        let mut p = kaito(None);
        let r = ReglagesMentaux {
            monde_impitoyable: true,
            ..defaut()
        };
        let rapport = subir_choc(
            &mut Des::truques(&[]),
            &mut p,
            Choc::CadavreInconnu,
            JOUR_1,
            &r,
            false,
            false,
        );
        assert!(rapport.gravite.is_none() && rapport.test.is_none());
        assert_eq!(p.chocs_vecus["CADAVRE_INCONNU"], 1);
    }

    #[test]
    fn perte_de_5_declenche_une_crise() {
        let mut p = kaito(None);
        let r = choc(&[70, 6, 2, 4], &mut p, Choc::Torture, JOUR_1);
        assert_eq!((r.perte, p.sm), (6, 44));
        assert_eq!((r.crise, r.duree_crise), (Some(Crise::Paralysie), 4));
        assert!(r.trouble.is_none());
    }

    #[test]
    fn un_cinquieme_de_la_sm_en_un_jour_donne_un_trouble() {
        let mut p = kaito(None);
        let r = choc(&[70, 10, 1, 3, 3], &mut p, Choc::Massacre, JOUR_1);
        assert_eq!(r.crise, Some(Crise::Panique));
        let attendu = Trouble {
            type_trouble: TypeTrouble::Paranoia,
            seuil: 50,
            origine: Choc::Massacre.description().into(),
        };
        assert_eq!(r.trouble, Some(attendu.clone()));
        assert_eq!(p.troubles, [attendu]);
    }

    #[test]
    fn le_trouble_guerit_quand_la_sm_retrouve_son_niveau_du_matin() {
        let mut p = kaito(None);
        choc(&[70, 10, 1, 3, 3], &mut p, Choc::Massacre, JOUR_1);
        let r = jalon_atteint(&mut Des::truques(&[6]), &mut p, Jalon::Objectif).unwrap();
        assert!(r.troubles_gueris.is_empty() && !p.troubles.is_empty());
        let r = jalon_atteint(&mut Des::truques(&[4]), &mut p, Jalon::Objectif).unwrap();
        let types: Vec<TypeTrouble> = r.troubles_gueris.iter().map(|t| t.type_trouble).collect();
        assert_eq!(types, [TypeTrouble::Paranoia]);
        assert!(p.troubles.is_empty());
    }

    #[test]
    fn seuil_plafonne_par_la_sm_max() {
        let mut p = kaito(Some(40));
        p.troubles = vec![Trouble {
            type_trouble: TypeTrouble::Phobie,
            seuil: 50,
            origine: "test".into(),
        }];
        p.competences.insert("Mythe".into(), 55);
        let r = jalon_atteint(&mut Des::truques(&[4]), &mut p, Jalon::Objectif).unwrap();
        assert!(!r.troubles_gueris.is_empty());
    }

    #[test]
    fn les_pertes_s_additionnent_sur_la_journee() {
        let mut p = kaito(None);
        choc(&[70, 4], &mut p, Choc::Torture, JOUR_1);
        let r = choc(
            &[70, 4, 1],
            &mut p,
            Choc::Charnier,
            Moment::new(1, Periode::ApresMidi),
        );
        assert!(r.trouble.is_none());
        let r = choc(&[70, 2, 4], &mut p, Choc::Charnier, Moment::new(1, Periode::Nuit));
        assert_eq!(r.trouble.unwrap().type_trouble, TypeTrouble::Tremblements);
    }

    #[test]
    fn un_seul_trouble_par_jour_puis_remise_a_zero() {
        let mut p = kaito(None);
        choc(&[70, 10, 1, 1, 1], &mut p, Choc::Massacre, JOUR_1);
        let r = choc(&[70, 4], &mut p, Choc::Torture, JOUR_1);
        assert!(r.trouble.is_none());
        let r = choc(
            &[70, 10, 1, 1, 2],
            &mut p,
            Choc::Massacre,
            Moment::new(2, Periode::Matin),
        );
        assert!(r.trouble.is_some());
    }

    #[test]
    fn folie_puis_point_de_destin() {
        let mut p = kaito(Some(3));
        p.points_destin = 1;
        let r = choc(&[70, 15], &mut p, Choc::EntiteCosmique, JOUR_1);
        assert!(r.folie && p.folie);
        assert_eq!(p.sm, 0);
        sauver_de_la_folie(&mut p).unwrap();
        assert_eq!((p.folie, p.sm, p.points_destin), (false, 1, 0));
        p.folie = true;
        assert!(sauver_de_la_folie(&mut p).is_err());
    }

    #[test]
    fn therapie_la_nuit_et_guerison_du_trouble() {
        let mut patient = kaito(Some(40));
        patient.troubles = vec![Trouble {
            type_trouble: TypeTrouble::Phobie,
            seuil: 40,
            origine: "test".into(),
        }];
        let r = therapie(
            &mut Des::truques(&[5, 3, 3]),
            &mut kaito(None),
            &mut patient,
            NUIT_1,
            "Perspicacité",
            0,
        )
        .unwrap();
        assert_eq!(r.gain, 6);
        assert_eq!(patient.sm, 46);
        assert_eq!(r.troubles_gueris.len(), 1);
        assert!(patient.troubles.is_empty());
    }

    #[test]
    fn therapie_par_un_pnj_et_malus_du_soignant_blesse() {
        let mut psy = crate::combat::FichePnj {
            competences: [("Perspicacité".to_string(), 60)].into_iter().collect(),
            ..crate::combat::FichePnj::nouvelle("Psy", 20, 10)
        };
        let r = therapie(
            &mut Des::truques(&[80]),
            &mut psy,
            &mut kaito(Some(30)),
            NUIT_1,
            "Perspicacité",
            0,
        )
        .unwrap();
        assert_eq!(r.test.unwrap().valeur, 60);
        let mut blesse = kaito(None);
        blesse.blessure_grave = true;
        let r = therapie(
            &mut Des::truques(&[80]),
            &mut blesse,
            &mut kaito(Some(30)),
            NUIT_1,
            "Perspicacité",
            0,
        )
        .unwrap();
        assert_eq!(r.test.unwrap().valeur, 20);
    }

    #[test]
    fn therapie_une_fois_par_nuit() {
        let mut patient = kaito(Some(30));
        let mut soignant = kaito(None);
        assert!(
            therapie(
                &mut Des::truques(&[5]),
                &mut soignant,
                &mut patient,
                JOUR_1,
                "Perspicacité",
                0
            )
            .is_err()
        );
        therapie(
            &mut Des::truques(&[80]),
            &mut soignant,
            &mut patient,
            NUIT_1,
            "Perspicacité",
            0,
        )
        .unwrap();
        assert!(
            therapie(
                &mut Des::truques(&[5]),
                &mut soignant,
                &mut patient,
                NUIT_1,
                "Perspicacité",
                0
            )
            .is_err()
        );
        let nuit_2 = Moment::new(2, Periode::Nuit);
        assert!(
            therapie(
                &mut Des::truques(&[5]),
                &mut soignant,
                &mut patient,
                nuit_2,
                "Persuasion",
                0
            )
            .is_err()
        );
    }

    #[test]
    fn discussion_une_fois_par_jour() {
        let mut p = kaito(Some(30));
        assert_eq!(
            discussion(&mut Des::truques(&[2]), &mut p, JOUR_1, false)
                .unwrap()
                .gain,
            2
        );
        assert!(discussion(&mut Des::truques(&[2]), &mut p, NUIT_1, false).is_err());
        discussion(
            &mut Des::truques(&[2]),
            &mut p,
            Moment::new(2, Periode::Matin),
            false,
        )
        .unwrap();
        assert_eq!(p.sm, 34);
    }

    #[test]
    fn jalons_et_plafond() {
        let mut p = kaito(Some(30));
        assert_eq!(
            jalon_atteint(&mut Des::truques(&[4]), &mut p, Jalon::Objectif)
                .unwrap()
                .gain,
            4
        );
        assert_eq!(
            jalon_atteint(&mut Des::truques(&[9]), &mut p, Jalon::Arc)
                .unwrap()
                .gain,
            9
        );
        assert_eq!(
            jalon_atteint(&mut Des::truques(&[]), &mut p, Jalon::Session)
                .unwrap()
                .gain,
            0
        );
        let mut p = kaito(Some(49));
        jalon_atteint(&mut Des::truques(&[10]), &mut p, Jalon::Arc).unwrap();
        assert_eq!(p.sm, 50);
    }

    #[test]
    fn pas_de_recuperation_pour_un_fou() {
        let mut p = kaito(Some(0));
        p.folie = true;
        assert!(discussion(&mut Des::truques(&[2]), &mut p, JOUR_1, false).is_err());
    }
}
