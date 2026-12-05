//! Les implants : le corps amélioré, au prix d'un peu d'humanité (REGLES.md 11).
//!
//! Le corps est découpé en systèmes, chacun avec ses emplacements. Certains implants sont des fondations (un bras
//! cybernétique, des yeux cybernétiques…) qui ouvrent des options. Un implant imite une mécanique que le moteur
//! connaît déjà : une arme, une armure, un bonus de compétence, ou un effet raconté. Son prix : la Santé mentale
//! maximum, selon sa gamme.
//!
//! Le catalogue (systèmes et implants) vient de l'univers ; les implants posés vivent sur la fiche du personnage
//! (`Personnage::implants`), sous forme d'objets JSON simples, pour que la sauvegarde les garde tels quels.

use std::collections::BTreeSet;

use indexmap::IndexMap;
use serde::Deserialize;
use serde::de::Error as _;
use serde_json::Value;
use thiserror::Error;

use crate::des::Des;
use crate::equipement::{Arme, Armure, verifier_arme, verifier_armure};
use crate::personnage::{Dict, Personnage, entier};
use crate::progression::cocher;
use crate::resolution::{Difficulte, Resultat, tester};
use crate::soins::Soigneur;

pub const ARME: &str = "arme";
pub const ARMURE: &str = "armure";
pub const BONUS: &str = "bonus";
pub const UTILITAIRE: &str = "utilitaire";
pub const ESTHETIQUE: &str = "esthétique";
pub const MEDICAL: &str = "médical";
/// Tous les effets qu'un implant peut avoir.
pub const EFFETS: [&str; 6] = [ARME, ARMURE, BONUS, UTILITAIRE, ESTHETIQUE, MEDICAL];
/// Le bonus de compétence de chaque gamme.
pub const GAMMES: [(&str, i32); 3] = [("standard", 0), ("avancée", 5), ("militaire", 10)];
/// La Santé mentale maximum perdue selon la gamme (REGLES.md 11.4).
pub const COUT_GAMME: [(&str, i32); 3] = [("standard", 2), ("avancée", 4), ("militaire", 6)];
pub const COUT_USE: i32 = 2;
pub const COUT_MODIFICATION: i32 = 1;
pub const PLAFOND_BONUS: i32 = 10;
pub const SYSTEME_EXPLOITATION: &str = "Système d'exploitation";
pub const COTES: [&str; 2] = ["gauche", "droit"];
const MEDECINE: &str = "Médecine";
const CYBERNETIQUE: &str = "Cybernétique";

/// Le bonus de compétence d'une gamme ; `None` pour une gamme inconnue.
pub fn bonus_de_gamme(gamme: &str) -> Option<i32> {
    GAMMES
        .iter()
        .find(|(nom, _)| *nom == gamme)
        .map(|(_, bonus)| *bonus)
}

/// La Santé mentale maximum que coûte une gamme ; `None` pour une gamme inconnue.
pub fn cout_de_gamme(gamme: &str) -> Option<i32> {
    COUT_GAMME
        .iter()
        .find(|(nom, _)| *nom == gamme)
        .map(|(_, cout)| *cout)
}

/// Un texte présent et non vide (la vérité d'une chaîne en Python).
fn rempli(texte: &Option<String>) -> Option<&str> {
    texte.as_deref().filter(|t| !t.is_empty())
}

/// Le nom d'un implant posé.
fn nom_de(pose: &Dict) -> &str {
    pose.get("nom").and_then(Value::as_str).unwrap_or("")
}

/// La pose demandée enfreint les règles des implants.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct ImplantImpossible(pub String);

/// Un système du corps et ses emplacements.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Systeme {
    pub nom: String,
    /// `None` : sans limite (le médical).
    #[serde(default)]
    pub emplacements: Option<usize>,
    /// Pour un système à fondation : le nombre d'options qu'elle ouvre.
    #[serde(default)]
    pub options: Option<usize>,
    #[serde(default)]
    pub fondation: Option<String>,
    /// Le cortex frontal demande un neuroport.
    #[serde(default)]
    pub requiert: Option<String>,
    /// « bras » ou « main » : les emplacements se comptent de chaque côté.
    #[serde(default)]
    pub par: Option<String>,
}

impl Systeme {
    /// Relit un système écrit par un univers ou la bibliothèque (`systeme_depuis_dict`).
    pub fn depuis_json(valeur: &Value) -> Result<Self, serde_json::Error> {
        Self::deserialize(valeur)
    }
}

/// Un implant du catalogue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Implant {
    pub nom: String,
    pub systeme: String,
    /// Un des [`EFFETS`].
    pub effet: String,
    /// « standard », « avancée » ou « militaire » ; aucune pour l'esthétique et le médical.
    pub gamme: Option<String>,
    pub fondation: bool,
    pub competence: Option<String>,
    pub bonus: i32,
    pub arme: Option<Arme>,
    pub armure: Option<Armure>,
    pub description: String,
    pub electronique: bool,
}

/// Un implant tel que l'écrivent un univers ou la bibliothèque.
#[derive(Deserialize)]
struct ImplantLu {
    nom: String,
    systeme: String,
    effet: String,
    #[serde(default)]
    gamme: Option<String>,
    #[serde(default)]
    fondation: bool,
    #[serde(default)]
    competence: Option<String>,
    #[serde(default)]
    bonus: i32,
    #[serde(default)]
    arme: Option<Value>,
    #[serde(default)]
    armure: Option<Value>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default = "vrai")]
    electronique: bool,
}

fn vrai() -> bool {
    true
}

/// La vérité d'une valeur JSON en Python : `null`, `false`, `0`, `""`, `[]` et `{}` sont faux.
fn est_vrai(valeur: &Value) -> bool {
    match valeur {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// L'arme ou l'armure d'un implant : la fiche de l'objet, sous le nom de l'implant (`dict(d["arme"], nom=…)`).
fn sous_fiche<T: for<'de> Deserialize<'de>>(
    valeur: Option<Value>,
    nom: &str,
) -> Result<Option<T>, serde_json::Error> {
    match valeur {
        Some(valeur) if est_vrai(&valeur) => {
            let Value::Object(mut champs) = valeur else {
                return Err(serde_json::Error::custom(format!(
                    "{nom} : l'arme ou l'armure d'un implant s'écrit en objet"
                )));
            };
            champs.insert("nom".to_string(), Value::String(nom.to_string()));
            T::deserialize(Value::Object(champs)).map(Some)
        }
        _ => Ok(None),
    }
}

impl Implant {
    /// Relit un implant écrit par un univers ou la bibliothèque (`implant_depuis_dict`) : son arme ou son armure
    /// prennent le nom de l'implant.
    pub fn depuis_json(valeur: &Value) -> Result<Self, serde_json::Error> {
        let lu = ImplantLu::deserialize(valeur)?;
        let arme = sous_fiche::<Arme>(lu.arme, &lu.nom)?;
        let armure = sous_fiche::<Armure>(lu.armure, &lu.nom)?;
        Ok(Self {
            nom: lu.nom,
            systeme: lu.systeme,
            effet: lu.effet,
            gamme: lu.gamme,
            fondation: lu.fondation,
            competence: lu.competence,
            bonus: lu.bonus,
            arme,
            armure,
            description: lu.description.unwrap_or_default(),
            electronique: lu.electronique,
        })
    }

    /// Vrai pour l'esthétique et le médical, qui ne coûtent rien.
    fn gratuit(&self) -> bool {
        self.effet == ESTHETIQUE || self.effet == MEDICAL
    }

    /// La Santé mentale maximum que coûte cet implant, d'origine et sans modification (0 pour une gamme
    /// inconnue).
    pub fn cout(&self) -> i32 {
        if self.gratuit() {
            0
        } else {
            self.gamme.as_deref().and_then(cout_de_gamme).unwrap_or(0)
        }
    }
}

/// Le prix complet en Santé mentale maximum : la gamme, +2 s'il est usé, +1 par modification.
pub fn cout_de_pose(implant: &Implant, usee: bool, modifications: i32) -> i32 {
    if implant.gratuit() {
        return 0;
    }
    implant.cout() + if usee { COUT_USE } else { 0 } + COUT_MODIFICATION * modifications
}

// --- Le catalogue ---------------------------------------------------------------------------

/// Les règles de 11.1 et 11.2 sur un catalogue d'implants.
pub fn verifier_catalogue(
    systemes: &[Systeme],
    implants: &[Implant],
    competences: &BTreeSet<String>,
) -> Vec<String> {
    let mut erreurs = Vec::new();
    let fondations: BTreeSet<&str> = systemes.iter().filter_map(|s| rempli(&s.fondation)).collect();
    for i in implants {
        if !systemes.iter().any(|s| s.nom == i.systeme) {
            erreurs.push(format!("{} : système inconnu « {} ».", i.nom, i.systeme));
        }
        if !EFFETS.contains(&i.effet.as_str()) {
            erreurs.push(format!("{} : effet inconnu « {} ».", i.nom, i.effet));
            continue;
        }
        if i.gratuit() {
            if i.gamme.is_some() {
                erreurs.push(format!(
                    "{} : l'esthétique et le médical n'ont pas de gamme.",
                    i.nom
                ));
            }
            continue;
        }
        let gamme = i.gamme.as_deref().unwrap_or("");
        let Some(bonus) = i.gamme.as_deref().and_then(bonus_de_gamme) else {
            let gamme = i.gamme.as_deref().map_or("None".to_string(), str::to_string);
            erreurs.push(format!("{} : gamme inconnue « {gamme} ».", i.nom));
            continue;
        };
        if i.effet == BONUS {
            if gamme == "standard" || i.bonus != bonus {
                erreurs.push(format!("{} : en gamme {gamme}, le bonus vaut +{bonus}.", i.nom));
            }
            if let Some(competence) = &i.competence
                && !competences.contains(competence)
            {
                erreurs.push(format!("{} : compétence inconnue « {competence} ».", i.nom));
            }
        } else if gamme != "standard" {
            erreurs.push(format!(
                "{} : une arme, une armure ou un utilitaire est de gamme standard.",
                i.nom
            ));
        }
        if i.effet == ARME {
            match &i.arme {
                Some(arme) => erreurs.extend(
                    verifier_arme(arme, false)
                        .into_iter()
                        .map(|e| format!("{} : {e}", i.nom)),
                ),
                None => erreurs.push(format!("{} : quelle arme ?", i.nom)),
            }
        }
        if i.effet == ARMURE {
            match &i.armure {
                Some(armure) => erreurs.extend(
                    verifier_armure(armure, false)
                        .into_iter()
                        .map(|e| format!("{} : {e}", i.nom)),
                ),
                None => erreurs.push(format!("{} : quelle armure ?", i.nom)),
            }
        }
        if i.fondation
            && !fondations.contains(i.nom.as_str())
            && !systemes
                .iter()
                .any(|s| s.requiert.as_deref() == Some(i.nom.as_str()))
        {
            erreurs.push(format!("{} : fondation d'aucun système.", i.nom));
        }
    }
    erreurs
}

/// Le catalogue d'un univers : ses systèmes et ses implants, par nom (le dernier d'un nom en double l'emporte,
/// comme `{i.nom: i for i in …}` en Python).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Catalogue {
    pub systemes: IndexMap<String, Systeme>,
    pub implants: IndexMap<String, Implant>,
}

impl Catalogue {
    /// Le catalogue de ces systèmes et de ces implants.
    pub fn nouveau(
        systemes: impl IntoIterator<Item = Systeme>,
        implants: impl IntoIterator<Item = Implant>,
    ) -> Self {
        Self {
            systemes: systemes.into_iter().map(|s| (s.nom.clone(), s)).collect(),
            implants: implants.into_iter().map(|i| (i.nom.clone(), i)).collect(),
        }
    }

    /// Relit un catalogue écrit en JSON, `{"systemes": […], "implants": […]}` (la clé `implants` d'un univers, ou
    /// `implants.json` de la bibliothèque) ; une liste absente est vide.
    pub fn depuis_json(valeur: &Value) -> Result<Self, serde_json::Error> {
        let liste = |cle: &str| {
            valeur
                .get(cle)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        let systemes = liste("systemes")
            .iter()
            .map(Systeme::depuis_json)
            .collect::<Result<Vec<_>, _>>()?;
        let implants = liste("implants")
            .iter()
            .map(Implant::depuis_json)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self::nouveau(systemes, implants))
    }

    /// Un implant du catalogue, par son nom exact.
    pub fn implant(&self, nom: &str) -> Option<&Implant> {
        self.implants.get(nom)
    }

    /// Le corps de celui qui porte ces implants, vu par ce catalogue.
    pub fn corps<'a>(&'a self, poses: &'a [Dict]) -> Corps<'a> {
        Corps {
            catalogue: self,
            poses,
        }
    }
}

// --- Les implants posés sur un personnage ----------------------------------------------------

/// Ce qu'un personnage porte comme implants, et ce que les règles lui permettent encore.
#[derive(Debug, Clone, Copy)]
pub struct Corps<'a> {
    pub catalogue: &'a Catalogue,
    /// Les implants posés, tels qu'ils vivent sur la fiche (`Personnage::implants`).
    pub poses: &'a [Dict],
}

impl<'a> Corps<'a> {
    /// L'implant du catalogue que décrit cette pose ; `None` s'il n'est pas (ou plus) au catalogue.
    pub fn implant(&self, pose: &Dict) -> Option<&'a Implant> {
        self.catalogue.implant(nom_de(pose))
    }

    /// Les implants posés dans ce système, de ce côté (`None` : sans côté).
    pub fn poses_du_systeme(&self, systeme: &str, cote: Option<&str>) -> Vec<&'a Dict> {
        self.poses
            .iter()
            .filter(|p| self.implant(p).is_some_and(|i| i.systeme == systeme))
            .filter(|p| p.get("cote").and_then(Value::as_str) == cote)
            .collect()
    }

    /// Peut-on poser cet implant ? Fondations, emplacements, système d'exploitation unique (11.2).
    pub fn verifier_pose(&self, implant: &Implant, cote: Option<&str>) -> Vec<String> {
        if implant.effet == ESTHETIQUE {
            return Vec::new(); // l'esthétique n'occupe pas d'emplacement
        }
        let Some(systeme) = self.catalogue.systemes.get(&implant.systeme) else {
            return vec![format!(
                "{} : système inconnu « {} ».",
                implant.nom, implant.systeme
            )];
        };
        let par = rempli(&systeme.par).is_some();
        if par && !cote.is_some_and(|c| COTES.contains(&c)) {
            return vec![format!("{} se pose d'un côté : gauche ou droit.", implant.nom)];
        }
        let cote = if par { cote } else { None };
        let deja: Vec<&Dict> = self
            .poses_du_systeme(&systeme.nom, cote)
            .into_iter()
            .filter(|p| self.implant(p).is_some_and(|i| i.effet != ESTHETIQUE))
            .collect();
        if deja.iter().any(|p| nom_de(p) == implant.nom) {
            let ou = cote
                .filter(|c| !c.is_empty())
                .map(|c| format!(" à {c}"))
                .unwrap_or_default();
            return vec![format!("{} est déjà posé{ou}.", implant.nom)];
        }
        if let Some(requiert) = rempli(&systeme.requiert)
            && !self.poses.iter().any(|p| nom_de(p) == requiert)
        {
            return vec![format!(
                "Le {} demande d'abord un {}.",
                systeme.nom.to_lowercase(),
                requiert.to_lowercase()
            )];
        }
        if let Some(fondation) = rempli(&systeme.fondation) {
            if implant.nom == fondation {
                return Vec::new();
            }
            if !deja.iter().any(|p| nom_de(p) == fondation) {
                return vec![format!(
                    "{} demande d'abord la fondation : {}.",
                    implant.nom,
                    fondation.to_lowercase()
                )];
            }
            let options = deja.iter().filter(|p| nom_de(p) != fondation).count();
            // Python plante sur une fondation sans nombre d'options : ici, elle n'en ouvre aucune.
            let places = systeme.options.unwrap_or(0);
            if options >= places {
                return vec![format!(
                    "La fondation {} n'a plus d'emplacement libre ({places} options).",
                    fondation.to_lowercase()
                )];
            }
            return Vec::new();
        }
        if let Some(emplacements) = systeme.emplacements
            && deja.len() >= emplacements
        {
            if systeme.nom == SYSTEME_EXPLOITATION {
                let premier = deja.first().map(|p| nom_de(p)).unwrap_or("");
                return vec![format!(
                    "Un seul système d'exploitation : {premier} est déjà posé."
                )];
            }
            return vec![format!(
                "Le système {} est plein ({emplacements} emplacements).",
                systeme.nom.to_lowercase()
            )];
        }
        Vec::new()
    }

    /// Le meilleur bonus d'implant pour cette compétence : ils ne se cumulent pas (11.3).
    pub fn bonus(&self, competence: &str) -> i32 {
        self.poses
            .iter()
            .filter(|p| p.get("competence").and_then(Value::as_str) == Some(competence))
            .map(|p| entier(p.get("bonus")))
            .max()
            .unwrap_or(0)
    }

    /// L'armure implantée qui protège le mieux (la première posée, à égalité).
    pub fn armure(&self) -> Option<&'a Armure> {
        self.poses
            .iter()
            .filter_map(|p| self.implant(p))
            .filter(|i| i.effet == ARMURE)
            .filter_map(|i| i.armure.as_ref())
            .fold(None, |meilleure: Option<&'a Armure>, armure| match meilleure {
                Some(m) if m.protection_totale() >= armure.protection_totale() => Some(m),
                _ => Some(armure),
            })
    }

    /// Les armes implantées (des lames-mantis, un pistolet intégré…).
    pub fn armes(&self) -> Vec<&'a Arme> {
        self.poses
            .iter()
            .filter_map(|p| self.implant(p))
            .filter(|i| i.effet == ARME)
            .filter_map(|i| i.arme.as_ref())
            .collect()
    }
}

/// La trace d'un implant posé, telle qu'elle vit sur la fiche et dans la sauvegarde : `nom`, `qualite`, `sm`, puis
/// `cote` s'il en a un, puis `competence` et `bonus` pour un implant de bonus.
pub fn pose(implant: &Implant, qualite: &str, cote: Option<&str>) -> Dict {
    let mut trace = Dict::new();
    trace.insert("nom".into(), Value::from(implant.nom.as_str()));
    trace.insert("qualite".into(), Value::from(qualite));
    trace.insert(
        "sm".into(),
        Value::from(cout_de_pose(implant, qualite == "usé", 0)),
    );
    if let Some(cote) = cote.filter(|c| !c.is_empty()) {
        trace.insert("cote".into(), Value::from(cote));
    }
    if implant.effet == BONUS
        && let Some(competence) = rempli(&implant.competence)
    {
        trace.insert("competence".into(), Value::from(competence));
        trace.insert("bonus".into(), Value::from(PLAFOND_BONUS.min(implant.bonus)));
    }
    trace
}

/// Ce qu'a donné une pose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RapportPose {
    pub patient: String,
    pub implant: String,
    pub test: Resultat,
    pub pose: bool,
    pub sm_max_perdue: i32,
}

/// Un charcudoc pose un implant, hors combat : un jet de Médecine ou de Cybernétique (le meilleur).
/// Réussi, l'implant est posé et la Santé mentale maximum baisse ; raté, il ne l'est pas ce jour-là.
///
/// Le charcudoc peut être un personnage ou un PNJ. Pour que le patient se pose lui-même un implant, voir
/// [`se_poser`].
pub fn poser(
    des: &mut Des,
    charcudoc: &mut dyn Soigneur,
    patient: &mut Personnage,
    catalogue: &Catalogue,
    implant: &Implant,
    qualite: &str,
    cote: Option<&str>,
) -> Result<RapportPose, ImplantImpossible> {
    poser_par(des, Some(charcudoc), patient, catalogue, implant, qualite, cote)
}

/// Le patient se pose lui-même un implant, avec sa propre Médecine ou Cybernétique : `poser(des, perso, perso,
/// …)` du Python, que Rust ne permet pas d'écrire avec deux emprunts de la même fiche.
pub fn se_poser(
    des: &mut Des,
    patient: &mut Personnage,
    catalogue: &Catalogue,
    implant: &Implant,
    qualite: &str,
    cote: Option<&str>,
) -> Result<RapportPose, ImplantImpossible> {
    poser_par(des, None, patient, catalogue, implant, qualite, cote)
}

/// La pose, par un autre (`Some`) ou par le patient lui-même (`None`).
fn poser_par(
    des: &mut Des,
    charcudoc: Option<&mut dyn Soigneur>,
    patient: &mut Personnage,
    catalogue: &Catalogue,
    implant: &Implant,
    qualite: &str,
    cote: Option<&str>,
) -> Result<RapportPose, ImplantImpossible> {
    let erreurs = catalogue.corps(&patient.implants).verifier_pose(implant, cote);
    if !erreurs.is_empty() {
        return Err(ImplantImpossible(erreurs.join(" ")));
    }
    // Une compétence inconnue vaut 0 ; à égalité, la Médecine.
    let valeur = |competence: &str, charcudoc: &Option<&mut dyn Soigneur>| match charcudoc {
        Some(c) => c.valeur(competence).unwrap_or(0),
        None => patient.valeur(competence).unwrap_or(0),
    };
    let (medecine, cybernetique) = (valeur(MEDECINE, &charcudoc), valeur(CYBERNETIQUE, &charcudoc));
    let (competence, niveau) = if cybernetique > medecine {
        (CYBERNETIQUE, cybernetique)
    } else {
        (MEDECINE, medecine)
    };
    let test = tester(des, niveau, Difficulte::Normale, false, 0);
    match charcudoc {
        Some(c) => c.cocher(competence, &test),
        None => cocher(patient, competence, &test),
    }
    let mut rapport = RapportPose {
        patient: patient.nom.clone(),
        implant: implant.nom.clone(),
        pose: test.reussi(),
        test,
        sm_max_perdue: 0,
    };
    if rapport.pose {
        let par = catalogue
            .systemes
            .get(&implant.systeme)
            .is_some_and(|s| rempli(&s.par).is_some());
        let trace = pose(implant, qualite, if par { cote } else { None });
        rapport.sm_max_perdue = entier(trace.get("sm"));
        patient.implants.push(trace);
        patient.sm = patient.sm.min(patient.sm_max());
    }
    Ok(rapport)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::personnage::{Caracteristique, MAGIE, creer_personnage, noms_du_socle};
    use crate::progression::tests::netrunner;
    use crate::ressources;

    /// Le catalogue d'implants de la bibliothèque, celui que le Python greffe sur Néo-Tokyo.
    fn catalogue_json() -> Value {
        ressources::lire_bibliotheque::<Value>("implants.json").unwrap()
    }

    fn catalogue() -> Catalogue {
        Catalogue::depuis_json(&catalogue_json()).unwrap()
    }

    /// Kaito, le netrunner de REGLES.md 5 (Volonté 50).
    fn kaito() -> Personnage {
        creer_personnage(&netrunner()).unwrap()
    }

    /// Le Python prend un PNJ (`FichePnj` de Doc Mori, Médecine 70), pas encore porté : un personnage qui n'a que la
    /// Médecine le remplace.
    fn doc_mori() -> Personnage {
        Personnage::nouveau(
            "Doc Mori",
            "Charcudoc",
            Caracteristique::TOUTES.into_iter().map(|c| (c, 30)).collect(),
            [(MEDECINE.to_string(), 70)].into_iter().collect(),
            "",
            "",
            "",
        )
    }

    /// Une pose réussie à coup sûr (01), pour tester les règles sans les dés.
    fn poser_direct(
        patient: &mut Personnage,
        nom: &str,
        cote: Option<&str>,
        qualite: &str,
    ) -> Result<RapportPose, ImplantImpossible> {
        let catalogue = catalogue();
        let implant = catalogue.implant(nom).unwrap().clone();
        let mut des = Des::truques(&[1]);
        poser(
            &mut des,
            &mut doc_mori(),
            patient,
            &catalogue,
            &implant,
            qualite,
            cote,
        )
    }

    fn origine(
        patient: &mut Personnage,
        nom: &str,
        cote: Option<&str>,
    ) -> Result<RapportPose, ImplantImpossible> {
        poser_direct(patient, nom, cote, "d'origine")
    }

    fn message(resultat: Result<RapportPose, ImplantImpossible>) -> String {
        resultat.unwrap_err().0
    }

    #[test]
    fn le_catalogue_est_valide() {
        // Le Python vérifie tout l'univers (`UNIVERS.verifier()`, module univers pas encore porté) : ici, seulement
        // le catalogue d'implants, avec les compétences de Néo-Tokyo (le socle sans la magie, plus ses compétences
        // thématiques).
        let donnees = catalogue_json();
        let liste = |cle: &str| donnees[cle].as_array().unwrap().clone();
        let systemes: Vec<Systeme> = liste("systemes")
            .iter()
            .map(|s| Systeme::depuis_json(s).unwrap())
            .collect();
        let implants: Vec<Implant> = liste("implants")
            .iter()
            .map(|i| Implant::depuis_json(i).unwrap())
            .collect();
        let univers: Value = ressources::lire_univers("cyberpunk.json").unwrap();
        let mut competences: BTreeSet<String> = noms_du_socle()
            .filter(|n| *n != MAGIE)
            .map(str::to_string)
            .collect();
        competences.extend(
            univers["competences_thematiques"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c["nom"].as_str().unwrap().to_string()),
        );
        assert_eq!(
            verifier_catalogue(&systemes, &implants, &competences),
            Vec::<String>::new()
        );
        assert!(implants.len() > 50);
    }

    #[test]
    fn une_option_demande_sa_fondation() {
        let mut kaito = kaito();
        assert!(message(origine(&mut kaito, "Lames-mantis", Some("gauche"))).contains("fondation"));
        origine(&mut kaito, "Bras cybernétique", Some("gauche")).unwrap();
        origine(&mut kaito, "Lames-mantis", Some("gauche")).unwrap();
        // pas de bras cybernétique à droite
        assert!(message(origine(&mut kaito, "Lames-mantis", Some("droit"))).contains("fondation"));
        assert!(message(origine(&mut kaito, "Bras cybernétique", None)).contains("côté"));
    }

    #[test]
    fn une_fondation_a_un_nombre_d_options() {
        let mut kaito = kaito();
        origine(&mut kaito, "Bras cybernétique", Some("gauche")).unwrap();
        for option in ["Lames-mantis", "Pistolet intégré", "Lance-grappin"] {
            origine(&mut kaito, option, Some("gauche")).unwrap();
        }
        assert!(message(origine(&mut kaito, "Servomoteurs", Some("gauche"))).contains("plus d'emplacement"));
    }

    #[test]
    fn un_seul_systeme_d_exploitation() {
        let mut kaito = kaito();
        origine(&mut kaito, "Sandevistan", None).unwrap();
        assert!(message(origine(&mut kaito, "Berserk", None)).contains("Un seul système d'exploitation"));
    }

    #[test]
    fn le_cortex_demande_un_neuroport() {
        let mut kaito = kaito();
        assert!(message(origine(&mut kaito, "Mémoire eidétique", None)).contains("neuroport"));
        origine(&mut kaito, "Neuroport", None).unwrap();
        origine(&mut kaito, "Mémoire eidétique", None).unwrap();
    }

    #[test]
    fn le_prix_en_sante_mentale() {
        let mut kaito = kaito();
        assert_eq!(kaito.sm_max(), 50);
        origine(&mut kaito, "Yeux cybernétiques", None).unwrap(); // standard : 2
        origine(&mut kaito, "Optiques Kiroshi", None).unwrap(); // militaire : 6
        origine(&mut kaito, "Tatouages lumineux", None).unwrap(); // esthétique : 0
        assert_eq!((kaito.sm_max(), kaito.sm), (42, 42));
        poser_direct(&mut kaito, "Peau dermique", None, "usé").unwrap(); // standard usé : 2 + 2
        assert_eq!(kaito.sm_max(), 38);
    }

    #[test]
    fn les_bonus_ne_se_cumulent_pas() {
        let mut kaito = kaito();
        let base = kaito.valeur("Armes à distance").unwrap();
        origine(&mut kaito, "Yeux cybernétiques", None).unwrap();
        origine(&mut kaito, "Viseur balistique", None).unwrap();
        assert_eq!(kaito.valeur("Armes à distance").unwrap(), base + 5);
        origine(&mut kaito, "Optiques Kiroshi", None).unwrap();
        assert_eq!(kaito.valeur("Armes à distance").unwrap(), base + 10); // le meilleur, pas +15
        let catalogue = catalogue();
        assert_eq!(catalogue.corps(&kaito.implants).bonus("Armes à distance"), 10);
    }

    #[test]
    fn l_armure_implantee_la_meilleure_compte() {
        // La part du module de `test_l_armure_implantee_ne_se_cumule_pas` : le cumul avec l'armure portée se joue
        // au combat (pas encore porté).
        let mut kaito = kaito();
        assert!(catalogue().corps(&kaito.implants).armure().is_none());
        let mut des = Des::truques(&[30]);
        let catalogue = catalogue();
        let ossature = catalogue.implant("Ossature blindée").unwrap();
        let r = poser(
            &mut des,
            &mut doc_mori(),
            &mut kaito,
            &catalogue,
            ossature,
            "d'origine",
            None,
        )
        .unwrap();
        assert!(r.pose);
        origine(&mut kaito, "Peau dermique", None).unwrap();
        let armure = catalogue.corps(&kaito.implants).armure().unwrap();
        assert_eq!(
            (armure.nom.as_str(), armure.protection_totale()),
            ("Ossature blindée", 3)
        );
        assert_eq!(armure.malus_pour("Discrétion"), -10); // son malus compte
    }

    #[test]
    fn une_arme_implantee_se_degaine() {
        // La part du module : `armes_du_joueur` est dans la session (outils, pas encore portée).
        let mut kaito = kaito();
        origine(&mut kaito, "Bras cybernétique", Some("droit")).unwrap();
        origine(&mut kaito, "Lames-mantis", Some("droit")).unwrap();
        let catalogue = catalogue();
        let noms: Vec<&str> = catalogue
            .corps(&kaito.implants)
            .armes()
            .iter()
            .map(|a| a.nom.as_str())
            .collect();
        assert_eq!(noms, ["Lames-mantis"]);
    }

    #[test]
    fn un_echec_ne_pose_rien() {
        // La part du module de `test_l_outil_et_un_echec` : l'outil et son schéma sont dans outils, pas encore porté.
        let mut kaito = kaito();
        let catalogue = catalogue();
        let mut des = Des::truques(&[95]);
        let neuroport = catalogue.implant("Neuroport").unwrap();
        let r = poser(
            &mut des,
            &mut doc_mori(),
            &mut kaito,
            &catalogue,
            neuroport,
            "d'origine",
            None,
        )
        .unwrap();
        assert!(!r.pose && kaito.implants.is_empty() && kaito.sm_max() == 50);
        assert_eq!(
            (r.patient.as_str(), r.implant.as_str(), r.sm_max_perdue),
            ("Kaito", "Neuroport", 0)
        );
    }

    // --- Tests propres au portage, valeurs relevées sur le Python ------------------------------

    #[test]
    fn la_trace_d_une_pose_est_celle_de_la_0_3() {
        let catalogue = catalogue();
        let trace = |nom: &str, qualite: &str, cote: Option<&str>| {
            serde_json::to_string(&pose(catalogue.implant(nom).unwrap(), qualite, cote)).unwrap()
        };
        assert_eq!(
            trace("Mémoire eidétique", "usé", None),
            r#"{"nom":"Mémoire eidétique","qualite":"usé","sm":6,"competence":"Érudition","bonus":5}"#
        );
        assert_eq!(
            trace("Lames-mantis", "d'origine", Some("gauche")),
            r#"{"nom":"Lames-mantis","qualite":"d'origine","sm":2,"cote":"gauche"}"#
        );
        assert_eq!(
            trace("Tatouages lumineux", "d'origine", None),
            r#"{"nom":"Tatouages lumineux","qualite":"d'origine","sm":0}"#
        );
        assert_eq!(
            trace("Optiques Kiroshi", "d'origine", None),
            r#"{"nom":"Optiques Kiroshi","qualite":"d'origine","sm":6,"competence":"Armes à distance","bonus":10}"#
        );
    }

    #[test]
    fn le_prix_d_une_pose() {
        let catalogue = catalogue();
        let kiroshi = catalogue.implant("Optiques Kiroshi").unwrap();
        assert_eq!((kiroshi.cout(), cout_de_pose(kiroshi, true, 2)), (6, 10));
        let tatouages = catalogue.implant("Tatouages lumineux").unwrap();
        assert_eq!((tatouages.cout(), cout_de_pose(tatouages, true, 3)), (0, 0));
    }

    #[test]
    fn les_erreurs_d_un_catalogue() {
        let catalogue = catalogue();
        let systemes: Vec<Systeme> = catalogue.systemes.values().cloned().collect();
        let implant = |nom: &str, systeme: &str, effet: &str, gamme: &str| Implant {
            nom: nom.into(),
            systeme: systeme.into(),
            effet: effet.into(),
            gamme: Some(gamme.into()),
            fondation: false,
            competence: None,
            bonus: 0,
            arme: None,
            armure: None,
            description: String::new(),
            electronique: true,
        };
        let mauvais = [
            Implant {
                competence: Some("Inconnue".into()),
                ..implant("A", "Nulle part", BONUS, "standard")
            },
            implant("B", "Peau", "magique", "standard"),
            implant("C", "Peau", ESTHETIQUE, "avancée"),
            implant("D", "Peau", ARME, "standard"),
            implant("E", "Peau", ARMURE, "militaire"),
            implant("F", "Peau", UTILITAIRE, "rare"),
            Implant {
                bonus: 10,
                ..implant("G", "Peau", BONUS, "avancée")
            },
            Implant {
                fondation: true,
                ..implant("H", "Peau", UTILITAIRE, "standard")
            },
        ];
        let competences: BTreeSet<String> = ["Érudition".to_string()].into_iter().collect();
        assert_eq!(
            verifier_catalogue(&systemes, &mauvais, &competences),
            [
                "A : système inconnu « Nulle part ».",
                "A : en gamme standard, le bonus vaut +0.",
                "A : compétence inconnue « Inconnue ».",
                "B : effet inconnu « magique ».",
                "C : l'esthétique et le médical n'ont pas de gamme.",
                "D : quelle arme ?",
                "E : une arme, une armure ou un utilitaire est de gamme standard.",
                "E : quelle armure ?",
                "F : gamme inconnue « rare ».",
                "G : en gamme avancée, le bonus vaut +5.",
                "H : fondation d'aucun système.",
            ]
        );
    }

    #[test]
    fn les_messages_de_verifier_pose() {
        let catalogue = catalogue();
        let implant = |nom: &str| catalogue.implant(nom).unwrap();
        let mut poses = Vec::new();
        let verifier = |poses: &[Dict], nom: &str, cote: Option<&str>| {
            catalogue.corps(poses).verifier_pose(implant(nom), cote)
        };
        assert_eq!(
            verifier(&poses, "Lames-mantis", Some("haut")),
            ["Lames-mantis se pose d'un côté : gauche ou droit."]
        );
        assert_eq!(
            verifier(&poses, "Mémoire eidétique", None),
            ["Le cortex frontal demande d'abord un neuroport."]
        );
        poses.push(pose(implant("Neuroport"), "d'origine", None));
        poses.push(pose(implant("Sandevistan"), "d'origine", None));
        assert_eq!(verifier(&poses, "Neuroport", None), ["Neuroport est déjà posé."]);
        assert_eq!(
            verifier(&poses, "Berserk", None),
            ["Un seul système d'exploitation : Sandevistan est déjà posé."]
        );
        poses.push(pose(implant("Peau dermique"), "d'origine", None));
        poses.push(pose(implant("Ossature blindée"), "d'origine", None));
        assert_eq!(
            verifier(&poses, "Lames-mantis", Some("gauche")),
            ["Lames-mantis demande d'abord la fondation : bras cybernétique."]
        );
        poses.push(pose(implant("Bras cybernétique"), "d'origine", Some("droit")));
        assert_eq!(
            verifier(&poses, "Bras cybernétique", Some("droit")),
            ["Bras cybernétique est déjà posé à droit."]
        );
        assert!(verifier(&poses, "Bras cybernétique", Some("gauche")).is_empty());
        poses.push(pose(implant("Glandes à phéromones"), "d'origine", None));
        assert_eq!(
            verifier(&poses, "Peau caméléon", None),
            ["Le système peau est plein (2 emplacements)."]
        );
        assert!(verifier(&poses, "Tatouages lumineux", None).is_empty()); // l'esthétique n'occupe rien
    }

    #[test]
    fn un_implant_se_relit_avec_son_arme_ou_son_armure() {
        let catalogue = catalogue();
        let pistolet = catalogue.implant("Pistolet intégré").unwrap();
        let arme = pistolet.arme.as_ref().unwrap();
        assert_eq!(
            (arme.nom.as_str(), arme.degats_texte()),
            ("Pistolet intégré", "1d6")
        );
        assert!(pistolet.armure.is_none() && pistolet.electronique && !pistolet.fondation);
        let puce = catalogue.implant("Puce de compétence").unwrap();
        assert_eq!((puce.competence.as_deref(), puce.bonus), (None, 5));
        assert_eq!(
            catalogue.implant("Bras cybernétique").map(|i| i.fondation),
            Some(true)
        );
        let medical = &catalogue.systemes["Médical"];
        assert_eq!((medical.emplacements, medical.options), (None, None));
    }

    #[test]
    fn le_patient_peut_se_poser_un_implant() {
        let mut kaito = kaito();
        kaito.competences.insert(CYBERNETIQUE.into(), 90);
        let catalogue = catalogue();
        let mut des = Des::truques(&[1]);
        let neuroport = catalogue.implant("Neuroport").unwrap();
        let r = se_poser(&mut des, &mut kaito, &catalogue, neuroport, "d'origine", None).unwrap();
        assert!(r.pose && r.sm_max_perdue == 2 && kaito.sm_max() == 48);
        assert!(kaito.competences_cochees.contains(CYBERNETIQUE));
    }
}
