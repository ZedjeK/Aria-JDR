//! Les univers : réglages, habillage des compétences, compétences thématiques, parcours, armurerie et domaines de
//! magie.
//!
//! Référence : REGLES.md 1.2, 4 et 10. Un univers se décrit dans un fichier JSON (voir le dossier `univers/`), qu'il
//! soit écrit à la main ou généré par le LLM ; le code le vérifie toujours.
//!
//! Le JSON écrit est exactement celui de la 0.3 (`univers_vers_dict`) : l'univers est copié en entier dans chaque
//! sauvegarde et dans `univers.json` d'une campagne, et les deux versions doivent se relire l'une l'autre.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use indexmap::IndexMap;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use thiserror::Error;

use crate::economie::{self, Assortiment, Marchandise};
use crate::equipement::{Arme, Armure, Qualite, verifier_arme, verifier_armure};
use crate::implants::{Catalogue, Implant, Systeme, pose, verifier_catalogue};
use crate::inventaire::{Armurerie, equipement_de_depart};
use crate::magie::{DOMAINES_PAR_PERSO, Domaine, Effet, ProprieteSort, Puissance, Sort, verifier_domaines};
use crate::personnage::{
    CRANS, CreationInvalide, DEBUTANT, DefCompetence, Dict, MAGIE, NB_COMPETENCES_PARCOURS, Personnage,
    competence_du_socle, cran, creer_personnage, socle,
};
use crate::reglages::Curseur;
use crate::ressources;
use crate::sante_mentale::{Choc, ReglagesMentaux};
use crate::vehicules::{
    Vehicule, vehicule_depuis_json, vehicule_vers_json, verifier_armement, verifier_vehicule,
};

pub const MAX_COMPETENCES_THEMATIQUES: usize = 3;
pub const BASE_MAX_THEMATIQUE: i32 = 10;
pub const DOMAINE_THEMATIQUE: &str = "Thématique";

// L'équipement de départ (REGLES.md 5)
pub const OPTIONS_MAX: usize = 3;
pub const OBJETS_PROPOSES: (usize, usize) = (3, 4);
pub const OBJETS_GARDES: usize = 2;
pub const PROTECTION_DEPART: i32 = 3;
/// Les sortes de pièces au-dessus du départ.
pub const PIECE_ARME: &str = "arme";
pub const PIECE_ARMURE: &str = "armure";
pub const PIECE_IMPLANT: &str = "implant";
pub const GAMME_AU_DESSUS: &str = "avancée";
/// Le nom de l'unité d'argent quand l'univers n'en donne pas.
pub const MONNAIE_PAR_DEFAUT: &str = "crédits";

/// Les cases des listes de départ, dans l'ordre où la 0.3 les vérifie.
const CASES: [&str; 4] = ["armes", "armures", "implants", "vehicules"];

/// L'univers ne respecte pas les règles. `erreurs` liste tous les problèmes trouvés.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("Univers invalide :\n- {}", .erreurs.join("\n- "))]
pub struct UniversInvalide {
    pub erreurs: Vec<String>,
}

impl UniversInvalide {
    /// L'erreur qui porte ces problèmes.
    pub fn new(erreurs: Vec<String>) -> Self {
        Self { erreurs }
    }
}

/// Un objet que l'univers ne connaît pas (le `KeyError` de `Univers.arme`, `Univers.sort`… en Python).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("Introuvable dans cet univers : {genre} « {nom} ».")]
pub struct Introuvable {
    /// « arme », « armure », « véhicule », « domaine de magie », « sort », « implant ».
    pub genre: &'static str,
    pub nom: String,
}

/// La création d'un personnage dans un univers a échoué : par l'univers (parcours ou domaines inconnus) ou par les
/// règles de création (REGLES.md 5).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CreationImpossible {
    #[error(transparent)]
    Univers(#[from] UniversInvalide),
    #[error(transparent)]
    Creation(#[from] CreationInvalide),
}

impl CreationImpossible {
    /// Tous les problèmes trouvés.
    pub fn erreurs(&self) -> &[String] {
        match self {
            CreationImpossible::Univers(e) => &e.erreurs,
            CreationImpossible::Creation(e) => &e.erreurs,
        }
    }
}

/// Ce que le joueur écrit sur sa fiche ; l'univers fournit le reste (compétences du parcours, magie, compétences
/// thématiques, bonus de PV). Les arguments `**fiche` de `Univers.creer_personnage` en Python.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FicheCreation {
    pub nom: String,
    pub caracteristiques: IndexMap<crate::personnage::Caracteristique, i32>,
    pub points_parcours: IndexMap<String, i32>,
    pub points_personnels: IndexMap<String, i32>,
    pub motivation: String,
    pub lien: String,
    pub defaut: String,
}

/// Les choix de l'équipement de départ (REGLES.md 5) : une option par case, 2 objets racontés, le côté d'un
/// implant, et les pièces au-dessus du départ d'un personnage aguerri ou vétéran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChoixDepart {
    pub arme: Option<String>,
    pub armure: Option<String>,
    pub implant: Option<String>,
    pub vehicule: Option<String>,
    pub objets: Vec<String>,
    /// « gauche » ou « droit » (droit par défaut, comme en Python).
    pub cote: String,
    pub pieces: Vec<String>,
}

impl Default for ChoixDepart {
    fn default() -> Self {
        Self {
            arme: None,
            armure: None,
            implant: None,
            vehicule: None,
            objets: Vec::new(),
            cote: "droit".to_string(),
            pieces: Vec::new(),
        }
    }
}

/// Ce que le personnage emporte en main au départ : les noms, dans le catalogue de l'univers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Depart {
    pub arme: Option<String>,
    pub armure: Option<String>,
    pub vehicule: Option<String>,
}

/// Un univers de campagne. Les champs suivent l'ordre de la 0.3.
#[derive(Debug, Clone, PartialEq)]
pub struct Univers {
    pub nom: String,
    pub genre: String,
    pub cadre: String,
    pub curseur: Curseur,
    pub monde_impitoyable: bool,
    /// `magie` dans le JSON.
    pub magie_active: bool,
    /// Nom de socle → nom dans l'univers.
    pub habillage: IndexMap<String, String>,
    pub competences_thematiques: Vec<DefCompetence>,
    /// Nom du parcours → ses 8 compétences.
    pub parcours: IndexMap<String, Vec<String>>,
    pub armes: Vec<Arme>,
    pub armures: Vec<Armure>,
    pub chocs_banals: BTreeSet<Choc>,
    pub chocs_normaux: BTreeSet<Choc>,
    /// Les domaines de magie, si l'univers en a.
    pub domaines: Vec<Domaine>,
    /// Les systèmes du corps, si l'univers a des implants.
    pub systemes: Vec<Systeme>,
    /// Le catalogue des implants (REGLES.md 11).
    pub implants: Vec<Implant>,
    /// Les véhicules et les montures (REGLES.md 12).
    pub vehicules: Vec<Vehicule>,
    /// Nom du parcours → ses 3 phrases.
    pub descriptions: IndexMap<String, String>,
    /// Nom du parcours → ses listes de départ (REGLES.md 5), gardées telles que le JSON les écrit :
    /// `{"armes": [...], "armures": [...], "implants": [...], "vehicules": [...], "objets": [...]}`, où `null`
    /// veut dire « rien ».
    pub equipements: IndexMap<String, Dict>,
    /// Nom adapté au cadre → nom dans la bibliothèque.
    pub origines: IndexMap<String, String>,
    /// Nom du parcours → son rang de revenu (REGLES.md 13.4).
    pub rangs: IndexMap<String, String>,
    /// Le nom de l'unité dans cet univers ; l'échelle est la même partout.
    pub monnaie: String,
    /// « modeste » → le visage que le genre lui donne.
    pub niveaux_de_vie: IndexMap<String, String>,
}

impl Univers {
    /// Un univers vide, avec les valeurs par défaut de la 0.3 (curseur standard, magie active, crédits).
    pub fn nouveau(nom: &str, genre: &str) -> Self {
        Self {
            nom: nom.to_string(),
            genre: genre.to_string(),
            cadre: String::new(),
            curseur: Curseur::Standard,
            monde_impitoyable: false,
            magie_active: true,
            habillage: IndexMap::new(),
            competences_thematiques: Vec::new(),
            parcours: IndexMap::new(),
            armes: Vec::new(),
            armures: Vec::new(),
            chocs_banals: BTreeSet::new(),
            chocs_normaux: BTreeSet::new(),
            domaines: Vec::new(),
            systemes: Vec::new(),
            implants: Vec::new(),
            vehicules: Vec::new(),
            descriptions: IndexMap::new(),
            equipements: IndexMap::new(),
            origines: IndexMap::new(),
            rangs: IndexMap::new(),
            monnaie: MONNAIE_PAR_DEFAUT.to_string(),
            niveaux_de_vie: IndexMap::new(),
        }
    }

    /// Le nom qu'une compétence de socle porte dans cet univers (« Technologie » → « Piratage »).
    pub fn nom_affiche<'a>(&'a self, competence: &'a str) -> &'a str {
        self.habillage.get(competence).map_or(competence, String::as_str)
    }

    /// Les compétences qu'un personnage peut avoir ici : le socle (sans la Magie si elle est désactivée), puis les
    /// compétences thématiques.
    pub fn competences_disponibles(&self) -> IndexMap<String, DefCompetence> {
        let mut disponibles: IndexMap<String, DefCompetence> = socle()
            .into_iter()
            .filter(|c| self.magie_active || c.nom != MAGIE)
            .map(|c| (c.nom.clone(), c))
            .collect();
        for c in &self.competences_thematiques {
            disponibles.insert(c.nom.clone(), c.clone());
        }
        disponibles
    }

    /// Ce que l'univers change aux chocs (REGLES.md 1.2 et 9.3).
    pub fn reglages_mentaux(&self) -> ReglagesMentaux {
        ReglagesMentaux {
            curseur: self.curseur,
            monde_impitoyable: self.monde_impitoyable,
            chocs_banals: self.chocs_banals.clone(),
            chocs_normaux: self.chocs_normaux.clone(),
        }
    }

    /// L'arme de ce nom.
    pub fn arme(&self, nom: &str) -> Result<&Arme, Introuvable> {
        trouver(&self.armes, nom, "arme", |a| &a.nom)
    }

    /// L'armure de ce nom.
    pub fn armure(&self, nom: &str) -> Result<&Armure, Introuvable> {
        trouver(&self.armures, nom, "armure", |a| &a.nom)
    }

    /// Le nom qu'un objet de la bibliothèque porte dans cet univers (le même s'il n'a pas été adapté).
    pub fn nom_local<'a>(&'a self, nom_bibliotheque: &'a str) -> &'a str {
        self.origines
            .iter()
            .find(|(_, origine)| *origine == nom_bibliotheque)
            .map_or(nom_bibliotheque, |(local, _)| local.as_str())
    }

    /// Le véhicule de ce nom.
    pub fn vehicule(&self, nom: &str) -> Result<&Vehicule, Introuvable> {
        trouver(&self.vehicules, nom, "véhicule", |v| &v.nom)
    }

    /// Le domaine de magie de ce nom.
    pub fn domaine(&self, nom: &str) -> Result<&Domaine, Introuvable> {
        trouver(&self.domaines, nom, "domaine de magie", |d| &d.nom)
    }

    /// Le sort (appris ou improvisation) de ce nom, dans tous les domaines.
    pub fn sort(&self, nom: &str) -> Result<&Sort, Introuvable> {
        self.domaines
            .iter()
            .flat_map(Domaine::tous)
            .find(|s| s.nom == nom)
            .ok_or_else(|| introuvable("sort", nom))
    }

    /// L'implant de ce nom.
    pub fn implant(&self, nom: &str) -> Result<&Implant, Introuvable> {
        trouver(&self.implants, nom, "implant", |i| &i.nom)
    }

    /// Tous les sorts appris et toutes les improvisations de ces domaines (REGLES.md 10.5).
    pub fn sorts_connus(&self, domaines: &[String]) -> Result<Vec<&Sort>, Introuvable> {
        let mut sorts = Vec::new();
        for nom in domaines {
            sorts.extend(self.domaine(nom)?.tous());
        }
        Ok(sorts)
    }

    /// Le catalogue d'implants de l'univers, par nom, pour regarder le corps d'un personnage.
    pub fn catalogue(&self) -> Catalogue {
        Catalogue::nouveau(self.systemes.iter().cloned(), self.implants.iter().cloned())
    }

    /// Crée un perso dans cet univers : parcours, magie, compétences thématiques, PV et points de destin.
    /// `domaines` : ses deux domaines de magie, si l'univers en a. `cran` : son expérience de départ.
    pub fn creer_personnage(
        &self,
        parcours: &str,
        domaines: &[String],
        cran_de_depart: &str,
        fiche: &FicheCreation,
    ) -> Result<Personnage, CreationImpossible> {
        let Some(competences_parcours) = self.parcours.get(parcours) else {
            return Err(UniversInvalide::new(vec![format!(
                "Parcours inconnu dans {} : « {parcours} ».",
                self.nom
            )])
            .into());
        };
        if !domaines.is_empty() {
            let mut erreurs: Vec<String> = domaines
                .iter()
                .filter(|d| !self.domaines.iter().any(|x| &x.nom == *d))
                .map(|d| format!("Domaine de magie inconnu dans {} : « {d} ».", self.nom))
                .collect();
            let distincts: HashSet<&String> = domaines.iter().collect();
            if distincts.len() != DOMAINES_PAR_PERSO {
                erreurs.push(format!(
                    "Un personnage choisit {DOMAINES_PAR_PERSO} domaines de magie différents."
                ));
            }
            if !erreurs.is_empty() {
                return Err(UniversInvalide::new(erreurs).into());
            }
        }
        let creation = crate::personnage::Creation {
            nom: fiche.nom.clone(),
            caracteristiques: fiche.caracteristiques.clone(),
            parcours: parcours.to_string(),
            competences_parcours: competences_parcours.clone(),
            points_parcours: fiche.points_parcours.clone(),
            points_personnels: fiche.points_personnels.clone(),
            motivation: fiche.motivation.clone(),
            lien: fiche.lien.clone(),
            defaut: fiche.defaut.clone(),
            magie_active: self.magie_active,
            competences_thematiques: self.competences_thematiques.clone(),
            bonus_pv: self.curseur.bonus_pv(),
            cran: cran_de_depart.to_string(),
        };
        let mut perso = creer_personnage(&creation)?;
        perso.points_destin = self.curseur.points_destin();
        perso.domaines = domaines.to_vec();
        let rang = self
            .rangs
            .get(parcours)
            .map_or(economie::RANG_PAR_DEFAUT, String::as_str);
        economie::installer(&mut perso, rang, cran_ou_debutant(cran_de_depart).paliers);
        Ok(perso)
    }

    /// Ce qu'un personnage aguerri ou vétéran peut avoir en plus au départ (REGLES.md 5), avec sa sorte : une arme
    /// personnalisée (de marque, le plus souvent), une armure de protection 4, un implant avancé.
    pub fn pieces_possibles(&self) -> IndexMap<String, &'static str> {
        let mut pieces = IndexMap::new();
        for arme in &self.armes {
            if arme.qualite == Qualite::Personnalise
                && !arme.montee
                && economie::disponibilite(Marchandise::Arme(arme), Some(self as &dyn Assortiment))
                    != economie::MILITAIRE
            {
                pieces.insert(arme.nom.clone(), PIECE_ARME);
            }
        }
        for armure in &self.armures {
            if armure.protection == PROTECTION_DEPART + 1
                && matches!(armure.qualite, Qualite::Origine | Qualite::Personnalise)
            {
                pieces.insert(armure.nom.clone(), PIECE_ARMURE);
            }
        }
        for implant in &self.implants {
            if implant.gamme.as_deref() == Some(GAMME_AU_DESSUS) {
                pieces.insert(implant.nom.clone(), PIECE_IMPLANT);
            }
        }
        pieces
    }

    /// Les pièces au-dessus du départ : le bon nombre, une seule de chaque sorte, et un implant que le corps peut
    /// recevoir après celui du métier (vide si tout va).
    pub fn verifier_pieces(
        &self,
        pieces: &[String],
        cran_de_depart: &str,
        implant: Option<&str>,
        cote: &str,
    ) -> Vec<String> {
        let possibles = self.pieces_possibles();
        let nb_sortes = possibles.values().collect::<HashSet<_>>().len();
        let du_cran = usize::try_from(cran_ou_debutant(cran_de_depart).pieces).unwrap_or(0);
        let attendu = du_cran.min(nb_sortes);
        let mut erreurs: Vec<String> = pieces
            .iter()
            .filter(|p| !possibles.contains_key(*p))
            .map(|p| format!("« {p} » n'est pas une pièce de départ possible."))
            .collect();
        let sortes: Vec<&str> = pieces.iter().filter_map(|p| possibles.get(p).copied()).collect();
        if sortes.iter().collect::<HashSet<_>>().len() != sortes.len() {
            erreurs.push("Une seule pièce de chaque sorte : une arme, une armure, un implant.".to_string());
        }
        if pieces.len() != attendu {
            erreurs.push(format!(
                "{attendu} pièce(s) au-dessus de l'équipement de départ, pas {}.",
                pieces.len()
            ));
        }
        if !erreurs.is_empty() {
            return erreurs;
        }
        let mut poses = Vec::new();
        if let Some(implant) = implant.filter(|i| !i.is_empty()) {
            match self.pose_de(implant, cote) {
                Ok(trace) => poses.push(trace),
                // Python laisse passer le KeyError : ici, il devient une erreur de plus.
                Err(e) => return vec![e.to_string()],
            }
        }
        let catalogue = self.catalogue();
        for piece in pieces {
            if possibles.get(piece).copied() != Some(PIECE_IMPLANT) {
                continue;
            }
            match self.implant(piece) {
                Ok(fiche) => erreurs.extend(catalogue.corps(&poses).verifier_pose(fiche, Some(cote))),
                Err(e) => erreurs.push(e.to_string()),
            }
        }
        erreurs
    }

    /// La trace d'un implant posé d'origine, du côté voulu s'il se pose d'un côté.
    fn pose_de(&self, implant: &str, cote: &str) -> Result<Dict, Introuvable> {
        let fiche = self.implant(implant)?;
        let par = self
            .systemes
            .iter()
            .find(|s| s.nom == fiche.systeme)
            .is_some_and(|s| s.par.as_deref().is_some_and(|p| !p.is_empty()));
        Ok(pose(fiche, "d'origine", if par { Some(cote) } else { None }))
    }

    /// L'équipement de départ, choisi dans les listes du parcours (REGLES.md 5) : une option par case, et 2 objets
    /// racontés. L'implant est posé tout de suite, et coûte sa Santé mentale maximum. `choix.pieces` : pour un
    /// personnage aguerri ou vétéran, ce qu'il a au-dessus ; une arme ou une armure remplace celle du métier, un
    /// implant s'ajoute.
    pub fn equiper(&self, perso: &mut Personnage, choix: &ChoixDepart) -> Result<Depart, UniversInvalide> {
        let mut erreurs = self.verifier_depart(&perso.parcours, choix);
        if !choix.pieces.is_empty() || cran_ou_debutant(&perso.cran).pieces != 0 {
            erreurs.extend(self.verifier_pieces(
                &choix.pieces,
                &perso.cran,
                choix.implant.as_deref(),
                &choix.cote,
            ));
        }
        if !erreurs.is_empty() {
            return Err(UniversInvalide::new(erreurs));
        }
        let sortes = &self.pieces_possibles();
        let de_sorte = |sorte: &'static str| {
            choix
                .pieces
                .iter()
                .filter(move |p| sortes.get(*p).copied() == Some(sorte))
                .cloned()
        };
        let en_plus: Vec<String> = de_sorte(PIECE_IMPLANT).collect();
        let arme = de_sorte(PIECE_ARME).next().or_else(|| choix.arme.clone());
        let armure = de_sorte(PIECE_ARMURE).next().or_else(|| choix.armure.clone());
        let implants = choix
            .implant
            .iter()
            .filter(|i| !i.is_empty())
            .cloned()
            .chain(en_plus);
        for nom in implants {
            let trace = self
                .pose_de(&nom, &choix.cote)
                .map_err(|e| UniversInvalide::new(vec![e.to_string()]))?;
            perso.implants.push(trace);
            perso.sm = perso.sm.min(perso.sm_max());
        }
        perso.objets = choix.objets.clone();
        equipement_de_depart(perso, self, arme.as_deref(), armure.as_deref(), &choix.objets)
            .map_err(|e| UniversInvalide::new(vec![e.to_string()]))?;
        Ok(Depart {
            arme,
            armure,
            vehicule: choix.vehicule.clone(),
        })
    }

    /// Les choix de départ sont-ils dans les listes du parcours ? (vide s'ils le sont)
    pub fn verifier_depart(&self, parcours: &str, choix: &ChoixDepart) -> Vec<String> {
        let Some(listes) = self.equipements.get(parcours) else {
            return vec![format!(
                "Le parcours « {parcours} » n'a pas de listes d'équipement."
            )];
        };
        let mut erreurs = Vec::new();
        let valeurs = [&choix.arme, &choix.armure, &choix.implant, &choix.vehicule];
        for (case, valeur) in CASES.iter().zip(valeurs) {
            let options = options_de(listes, case);
            if options.is_empty() {
                if valeur.is_some() {
                    erreurs.push(format!("Le parcours ne propose rien pour « {case} »."));
                }
            } else if !options.contains(valeur) {
                let lisibles: Vec<&str> = options.iter().map(|o| ou_rien(o.as_deref())).collect();
                erreurs.push(format!(
                    "« {} » n'est pas dans la liste « {case} » : {}.",
                    ou_rien(valeur.as_deref()),
                    lisibles.join(", ")
                ));
            }
        }
        let proposes = textes_de(listes, "objets");
        let distincts: HashSet<&String> = choix.objets.iter().collect();
        if choix.objets.len() != OBJETS_GARDES
            || distincts.len() != choix.objets.len()
            || choix.objets.iter().any(|o| !proposes.contains(o))
        {
            erreurs.push(format!(
                "{OBJETS_GARDES} objets différents, parmi : {}.",
                proposes.join(", ")
            ));
        }
        erreurs
    }

    /// Les listes de départ (REGLES.md 5) : tout existe dans l'univers, tout est d'origine et générique, une
    /// protection de 3 au plus, un implant de gamme standard, un véhicule léger ou moyen.
    fn verifier_equipements(&self) -> Vec<String> {
        let mut erreurs = Vec::new();
        for (parcours, listes) in &self.equipements {
            if !self.parcours.contains_key(parcours) {
                erreurs.push(format!("Équipement d'un parcours inconnu : « {parcours} »."));
            }
            for case in CASES {
                let options = options_de(listes, case);
                if options.len() > OPTIONS_MAX {
                    erreurs.push(format!(
                        "{parcours} : {OPTIONS_MAX} options au plus pour « {case} »."
                    ));
                }
                for option in options.iter().flatten() {
                    if let Err(e) = self.verifier_option(case, option) {
                        erreurs.push(format!("{parcours} : {e}"));
                    }
                }
            }
            let nb_objets = textes_de(listes, "objets").len();
            if !(OBJETS_PROPOSES.0..=OBJETS_PROPOSES.1).contains(&nb_objets) {
                erreurs.push(format!(
                    "{parcours} : de {} à {} objets racontés.",
                    OBJETS_PROPOSES.0, OBJETS_PROPOSES.1
                ));
            }
        }
        erreurs
    }

    /// Une option d'une liste de départ : `Err` porte le message sans le nom du parcours.
    fn verifier_option(&self, case: &str, option: &str) -> Result<(), String> {
        let generique = |qualite: Qualite, fabricant: &Option<String>| {
            if qualite != Qualite::Origine || fabricant.as_deref().is_some_and(|f| !f.is_empty()) {
                Err(format!("« {option} » doit être d'origine et sans fabricant."))
            } else {
                Ok(())
            }
        };
        match case {
            "armes" => {
                let arme = self.arme(option).map_err(|e| e.to_string())?;
                generique(arme.qualite, &arme.fabricant)
            }
            "armures" => {
                let armure = self.armure(option).map_err(|e| e.to_string())?;
                generique(armure.qualite, &armure.fabricant)?;
                if armure.protection_totale() > PROTECTION_DEPART {
                    return Err(format!("« {option} » protège plus de {PROTECTION_DEPART}."));
                }
                Ok(())
            }
            "implants" => {
                let implant = self.implant(option).map_err(|e| e.to_string())?;
                if !matches!(implant.gamme.as_deref(), None | Some("standard")) {
                    return Err(format!("« {option} » n'est pas de gamme standard."));
                }
                Ok(())
            }
            _ => {
                let vehicule = self.vehicule(option).map_err(|e| e.to_string())?;
                generique(vehicule.qualite, &vehicule.fabricant)?;
                if !matches!(vehicule.gabarit.as_str(), "léger" | "moyen") {
                    return Err(format!("« {option} » est trop lourd pour un départ."));
                }
                Ok(())
            }
        }
    }

    /// Liste tous les problèmes de l'univers (vide s'il est valide).
    ///
    /// `genere` : vrai s'il vient du LLM (les objets légendaires sont alors refusés).
    pub fn verifier(&self, genere: bool) -> Vec<String> {
        let mut erreurs = Vec::new();
        if self.nom.trim().is_empty() {
            erreurs.push("L'univers n'a pas de nom.".to_string());
        }
        for socle in self.habillage.keys() {
            if competence_du_socle(socle).is_none() {
                erreurs.push(format!(
                    "Habillage d'une compétence qui n'est pas du socle : « {socle} »."
                ));
            }
        }

        if self.competences_thematiques.len() > MAX_COMPETENCES_THEMATIQUES {
            erreurs.push(format!(
                "Au plus {MAX_COMPETENCES_THEMATIQUES} compétences thématiques par univers."
            ));
        }
        for thematique in &self.competences_thematiques {
            if competence_du_socle(&thematique.nom).is_some() {
                erreurs.push(format!("« {} » existe déjà dans le socle.", thematique.nom));
            }
            if !thematique
                .base
                .is_some_and(|b| (0..=BASE_MAX_THEMATIQUE).contains(&b))
            {
                erreurs.push(format!(
                    "« {} » : la base d'une compétence thématique va de 0 à {BASE_MAX_THEMATIQUE}.",
                    thematique.nom
                ));
            }
            if thematique.description.trim().is_empty() {
                erreurs.push(format!(
                    "« {} » n'a pas de description de son champ d'action.",
                    thematique.nom
                ));
            }
        }

        let disponibles = self.competences_disponibles();
        for (nom_parcours, competences) in &self.parcours {
            let distinctes: HashSet<&String> = competences.iter().collect();
            if competences.len() != NB_COMPETENCES_PARCOURS || distinctes.len() != competences.len() {
                erreurs.push(format!(
                    "Le parcours « {nom_parcours} » doit avoir {NB_COMPETENCES_PARCOURS} compétences distinctes."
                ));
            }
            for competence in competences {
                if !disponibles.contains_key(competence) {
                    erreurs.push(format!(
                        "Le parcours « {nom_parcours} » utilise une compétence absente : « {competence} »."
                    ));
                }
            }
        }

        for arme in &self.armes {
            erreurs.extend(
                verifier_arme(arme, genere)
                    .into_iter()
                    .map(|e| format!("{} : {e}", arme.nom)),
            );
        }
        for armure in &self.armures {
            erreurs.extend(
                verifier_armure(armure, genere)
                    .into_iter()
                    .map(|e| format!("{} : {e}", armure.nom)),
            );
            for competence in armure.malus.keys() {
                if !disponibles.contains_key(competence) {
                    erreurs.push(format!(
                        "{} : malus sur une compétence absente « {competence} ».",
                        armure.nom
                    ));
                }
            }
        }

        if !self.domaines.is_empty() {
            if !self.magie_active {
                erreurs
                    .push("L'univers a des domaines de magie, mais la magie y est désactivée.".to_string());
            }
            erreurs.extend(verifier_domaines(&self.domaines));
        }
        if !self.implants.is_empty() {
            let noms: BTreeSet<String> = disponibles.keys().cloned().collect();
            erreurs.extend(verifier_catalogue(&self.systemes, &self.implants, &noms));
        }
        erreurs.extend(self.verifier_equipements());
        let armes: IndexMap<String, Arme> = self.armes.iter().map(|a| (a.nom.clone(), a.clone())).collect();
        for vehicule in &self.vehicules {
            erreurs.extend(
                verifier_vehicule(vehicule, genere)
                    .into_iter()
                    .chain(verifier_armement(vehicule, &armes))
                    .map(|e| format!("{} : {e}", vehicule.nom)),
            );
        }
        erreurs
    }

    /// Construit un univers à partir de son JSON, et le vérifie (`univers_depuis_dict`).
    pub fn depuis_json(donnees: &Value, genere: bool) -> Result<Self, UniversInvalide> {
        let univers = lire(donnees)
            .map_err(|e| UniversInvalide::new(vec![format!("Fichier d'univers mal formé : {e}")]))?;
        let erreurs = univers.verifier(genere);
        if !erreurs.is_empty() {
            return Err(UniversInvalide::new(erreurs));
        }
        Ok(univers)
    }

    /// Le JSON de l'univers, celui de la 0.3 (`univers_vers_dict`).
    pub fn vers_json(&self) -> Value {
        let mut d = Map::new();
        d.insert("nom".into(), Value::from(self.nom.as_str()));
        d.insert("genre".into(), Value::from(self.genre.as_str()));
        d.insert("cadre".into(), Value::from(self.cadre.as_str()));
        d.insert("curseur".into(), Value::from(self.curseur.valeur()));
        d.insert("monde_impitoyable".into(), Value::Bool(self.monde_impitoyable));
        d.insert("magie".into(), Value::Bool(self.magie_active));
        d.insert("habillage".into(), textes(&self.habillage));
        d.insert(
            "competences_thematiques".into(),
            Value::Array(
                self.competences_thematiques
                    .iter()
                    .map(|c| {
                        let mut t = Map::new();
                        t.insert("nom".into(), Value::from(c.nom.as_str()));
                        t.insert("base".into(), c.base.map_or(Value::Null, Value::from));
                        t.insert("description".into(), Value::from(c.description.as_str()));
                        Value::Object(t)
                    })
                    .collect(),
            ),
        );
        d.insert(
            "parcours".into(),
            Value::Object(
                self.parcours
                    .iter()
                    .map(|(nom, competences)| (nom.clone(), liste(competences)))
                    .collect(),
            ),
        );
        d.insert(
            "armes".into(),
            Value::Array(self.armes.iter().map(Arme::vers_json).collect()),
        );
        d.insert(
            "armures".into(),
            Value::Array(self.armures.iter().map(Armure::vers_json).collect()),
        );
        d.insert("chocs_banals".into(), noms_de_chocs(&self.chocs_banals));
        d.insert("chocs_normaux".into(), noms_de_chocs(&self.chocs_normaux));
        d.insert(
            "domaines".into(),
            Value::Array(self.domaines.iter().map(domaine_vers_json).collect()),
        );
        if !self.implants.is_empty() {
            let mut catalogue = Map::new();
            catalogue.insert(
                "systemes".into(),
                Value::Array(self.systemes.iter().map(systeme_vers_json).collect()),
            );
            catalogue.insert(
                "implants".into(),
                Value::Array(self.implants.iter().map(implant_vers_json).collect()),
            );
            d.insert("implants".into(), Value::Object(catalogue));
        }
        if !self.vehicules.is_empty() {
            d.insert(
                "vehicules".into(),
                Value::Array(self.vehicules.iter().map(vehicule_vers_json).collect()),
            );
        }
        if !self.descriptions.is_empty() {
            d.insert("descriptions".into(), textes(&self.descriptions));
        }
        if !self.equipements.is_empty() {
            d.insert(
                "equipements".into(),
                Value::Object(
                    self.equipements
                        .iter()
                        .map(|(nom, listes)| (nom.clone(), Value::Object(listes.clone())))
                        .collect(),
                ),
            );
        }
        if !self.origines.is_empty() {
            d.insert("origines".into(), textes(&self.origines));
        }
        if !self.rangs.is_empty() {
            d.insert("rangs".into(), textes(&self.rangs));
        }
        d.insert("monnaie".into(), Value::from(self.monnaie.as_str()));
        if !self.niveaux_de_vie.is_empty() {
            d.insert("niveaux_de_vie".into(), textes(&self.niveaux_de_vie));
        }
        Value::Object(d)
    }
}

impl Armurerie for Univers {
    fn arme(&self, nom: &str) -> Option<&Arme> {
        Univers::arme(self, nom).ok()
    }
}

impl Assortiment for Univers {
    fn nom(&self) -> &str {
        &self.nom
    }

    fn monnaie(&self) -> &str {
        &self.monnaie
    }

    fn armes(&self) -> &[Arme] {
        &self.armes
    }

    fn armures(&self) -> &[Armure] {
        &self.armures
    }

    fn implants(&self) -> &[Implant] {
        &self.implants
    }

    fn vehicules(&self) -> &[Vehicule] {
        &self.vehicules
    }

    fn origine(&self, nom: &str) -> Option<&str> {
        self.origines.get(nom).map(String::as_str)
    }
}

fn cran_ou_debutant(nom: &str) -> &'static crate::personnage::Cran {
    cran(nom).or_else(|| cran(DEBUTANT)).unwrap_or(&CRANS[0])
}

fn introuvable(genre: &'static str, nom: &str) -> Introuvable {
    Introuvable {
        genre,
        nom: nom.to_string(),
    }
}

fn trouver<'a, T>(
    objets: &'a [T],
    nom: &str,
    genre: &'static str,
    nom_de: impl Fn(&T) -> &String,
) -> Result<&'a T, Introuvable> {
    objets
        .iter()
        .find(|o| nom_de(o) == nom)
        .ok_or_else(|| introuvable(genre, nom))
}

/// `o or "rien"` en Python.
fn ou_rien(texte: Option<&str>) -> &str {
    texte.filter(|t| !t.is_empty()).unwrap_or("rien")
}

/// Les options d'une case des listes de départ ; `None` pour « rien » (`null` dans le JSON).
fn options_de(listes: &Dict, case: &str) -> Vec<Option<String>> {
    listes
        .get(case)
        .and_then(Value::as_array)
        .map(|options| options.iter().map(|o| o.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

/// Les textes d'une liste de départ (les objets racontés).
fn textes_de(listes: &Dict, case: &str) -> Vec<String> {
    options_de(listes, case).into_iter().flatten().collect()
}

// --- Lecture et écriture en JSON ---------------------------------------------------------------------------

/// Lit et vérifie un univers depuis un fichier JSON (`charger_univers`).
pub fn charger_univers(chemin: &Path, genere: bool) -> Result<Univers, UniversInvalide> {
    let texte = std::fs::read_to_string(chemin)
        .map_err(|e| UniversInvalide::new(vec![format!("Fichier d'univers illisible : {e}")]))?;
    let donnees: Value = serde_json::from_str(&texte)
        .map_err(|e| UniversInvalide::new(vec![format!("Fichier d'univers mal formé : {e}")]))?;
    Univers::depuis_json(&donnees, genere)
}

/// Un univers étalon embarqué (`"cyberpunk.json"`, `"fantasy.json"`), lu et vérifié.
pub fn univers_etalon(nom: &str, genere: bool) -> Result<Univers, UniversInvalide> {
    let donnees: Value =
        ressources::lire_univers(nom).map_err(|e| UniversInvalide::new(vec![e.to_string()]))?;
    Univers::depuis_json(&donnees, genere)
}

/// Une clé obligatoire ; son absence s'écrit comme le `KeyError` de Python (`'genre'`).
fn obligatoire<T: DeserializeOwned>(d: &Value, cle: &str) -> Result<T, String> {
    let valeur = d.get(cle).ok_or_else(|| format!("'{cle}'"))?;
    T::deserialize(valeur).map_err(|e| format!("{cle} : {e}"))
}

/// Une clé facultative, avec sa valeur par défaut.
fn facultatif<T: DeserializeOwned>(d: &Value, cle: &str, defaut: T) -> Result<T, String> {
    match d.get(cle) {
        None => Ok(defaut),
        Some(valeur) => T::deserialize(valeur).map_err(|e| format!("{cle} : {e}")),
    }
}

/// Une liste facultative d'objets JSON, lus un à un.
fn objets<T>(d: &Value, cle: &str, lire: impl Fn(&Value) -> Result<T, String>) -> Result<Vec<T>, String> {
    facultatif::<Vec<Value>>(d, cle, Vec::new())?
        .iter()
        .map(lire)
        .collect()
}

fn lire(d: &Value) -> Result<Univers, String> {
    let curseur: String = facultatif(d, "curseur", "standard".to_string())?;
    let curseur =
        Curseur::depuis_valeur(&curseur).ok_or_else(|| format!("'{curseur}' is not a valid Curseur"))?;
    let chocs = |cle: &str| -> Result<BTreeSet<Choc>, String> {
        facultatif::<Vec<String>>(d, cle, Vec::new())?
            .iter()
            .map(|c| Choc::depuis_nom(c).ok_or_else(|| format!("'{c}'")))
            .collect()
    };
    let implants = d
        .get("implants")
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));
    Ok(Univers {
        nom: obligatoire(d, "nom")?,
        genre: obligatoire(d, "genre")?,
        cadre: facultatif(d, "cadre", String::new())?,
        curseur,
        monde_impitoyable: facultatif(d, "monde_impitoyable", false)?,
        magie_active: facultatif(d, "magie", true)?,
        habillage: facultatif(d, "habillage", IndexMap::new())?,
        competences_thematiques: objets(d, "competences_thematiques", |c| {
            let mut definition = DefCompetence::new(
                &obligatoire::<String>(c, "nom")?,
                DOMAINE_THEMATIQUE,
                facultatif::<Option<i32>>(c, "base", Some(0))?,
            );
            definition.description = facultatif(c, "description", String::new())?;
            Ok(definition)
        })?,
        parcours: facultatif(d, "parcours", IndexMap::new())?,
        armes: objets(d, "armes", |a| Arme::depuis_json(a).map_err(|e| e.to_string()))?,
        armures: objets(d, "armures", |a| {
            Armure::depuis_json(a).map_err(|e| e.to_string())
        })?,
        chocs_banals: chocs("chocs_banals")?,
        chocs_normaux: chocs("chocs_normaux")?,
        domaines: objets(d, "domaines", domaine_depuis_json)?,
        systemes: objets(&implants, "systemes", |s| {
            Systeme::depuis_json(s).map_err(|e| e.to_string())
        })?,
        implants: objets(&implants, "implants", |i| {
            Implant::depuis_json(i).map_err(|e| e.to_string())
        })?,
        vehicules: objets(d, "vehicules", |v| {
            vehicule_depuis_json(v, None).map_err(|e| e.to_string())
        })?,
        descriptions: facultatif(d, "descriptions", IndexMap::new())?,
        equipements: facultatif(d, "equipements", IndexMap::new())?,
        origines: facultatif(d, "origines", IndexMap::new())?,
        rangs: facultatif(d, "rangs", IndexMap::new())?,
        monnaie: facultatif(d, "monnaie", MONNAIE_PAR_DEFAUT.to_string())?,
        niveaux_de_vie: facultatif(d, "niveaux_de_vie", IndexMap::new())?,
    })
}

/// Un sort écrit dans un domaine (`_sort_depuis_dict`).
fn sort_depuis_json(d: &Value, domaine: &str, improvisation: bool) -> Result<Sort, String> {
    let effet: String = obligatoire(d, "effet")?;
    let puissance: String = obligatoire(d, "puissance")?;
    let propriete = match d
        .get("propriete")
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty())
    {
        Some(p) => Some(
            ProprieteSort::depuis_valeur(p).ok_or_else(|| format!("'{p}' is not a valid ProprieteSort"))?,
        ),
        None => None,
    };
    Ok(Sort {
        nom: obligatoire(d, "nom")?,
        effet: Effet::depuis_valeur(&effet).ok_or_else(|| format!("'{effet}' is not a valid Effet"))?,
        puissance: Puissance::depuis_valeur(&puissance)
            .ok_or_else(|| format!("'{puissance}' is not a valid Puissance"))?,
        propriete,
        description: facultatif(d, "description", String::new())?,
        improvisation,
        domaine: domaine.to_string(),
    })
}

/// Un domaine de magie écrit dans un univers (`domaine_depuis_dict`) ; ses sorts savent d'où ils viennent.
pub fn domaine_depuis_json(d: &Value) -> Result<Domaine, String> {
    let nom: String = obligatoire(d, "nom")?;
    let effets = obligatoire::<Vec<String>>(d, "effets")?
        .iter()
        .map(|e| Effet::depuis_valeur(e).ok_or_else(|| format!("'{e}' is not a valid Effet")))
        .collect::<Result<BTreeSet<_>, _>>()?;
    Ok(Domaine {
        sorts: objets(d, "sorts", |s| sort_depuis_json(s, &nom, false))?,
        improvisations: objets(d, "improvisations", |s| sort_depuis_json(s, &nom, true))?,
        description: facultatif(d, "description", String::new())?,
        effets,
        nom,
    })
}

/// Un sort en JSON (`_sort_vers_dict`).
fn sort_vers_json(sort: &Sort) -> Value {
    let mut d = Map::new();
    d.insert("nom".into(), Value::from(sort.nom.as_str()));
    d.insert("effet".into(), Value::from(sort.effet.valeur()));
    d.insert("puissance".into(), Value::from(sort.puissance.valeur()));
    if let Some(propriete) = sort.propriete {
        d.insert("propriete".into(), Value::from(propriete.valeur()));
    }
    if !sort.description.is_empty() {
        d.insert("description".into(), Value::from(sort.description.as_str()));
    }
    Value::Object(d)
}

/// Un domaine en JSON, ses effets triés par nom.
pub fn domaine_vers_json(domaine: &Domaine) -> Value {
    let mut effets: Vec<&str> = domaine.effets.iter().map(|e| e.valeur()).collect();
    effets.sort_unstable();
    let mut d = Map::new();
    d.insert("nom".into(), Value::from(domaine.nom.as_str()));
    d.insert("description".into(), Value::from(domaine.description.as_str()));
    d.insert("effets".into(), Value::from(effets));
    d.insert(
        "sorts".into(),
        Value::Array(domaine.sorts.iter().map(sort_vers_json).collect()),
    );
    d.insert(
        "improvisations".into(),
        Value::Array(domaine.improvisations.iter().map(sort_vers_json).collect()),
    );
    Value::Object(d)
}

/// Un système du corps en JSON (`_systeme_vers_dict`) : `emplacements` toujours, le reste s'il est donné.
fn systeme_vers_json(s: &Systeme) -> Value {
    let mut d = Map::new();
    d.insert("nom".into(), Value::from(s.nom.as_str()));
    d.insert(
        "emplacements".into(),
        s.emplacements.map_or(Value::Null, Value::from),
    );
    if let Some(options) = s.options {
        d.insert("options".into(), Value::from(options));
    }
    for (cle, valeur) in [
        ("fondation", &s.fondation),
        ("requiert", &s.requiert),
        ("par", &s.par),
    ] {
        if let Some(valeur) = valeur {
            d.insert(cle.into(), Value::from(valeur.as_str()));
        }
    }
    Value::Object(d)
}

/// Une fiche d'arme ou d'armure sans son nom (celui de l'implant).
fn sans_nom(fiche: Value) -> Value {
    match fiche {
        Value::Object(champs) => Value::Object(champs.into_iter().filter(|(cle, _)| cle != "nom").collect()),
        autre => autre,
    }
}

/// Un implant du catalogue en JSON (`_implant_vers_dict`).
fn implant_vers_json(i: &Implant) -> Value {
    let mut d = Map::new();
    d.insert("nom".into(), Value::from(i.nom.as_str()));
    d.insert("systeme".into(), Value::from(i.systeme.as_str()));
    d.insert("effet".into(), Value::from(i.effet.as_str()));
    d.insert(
        "gamme".into(),
        i.gamme.as_deref().map_or(Value::Null, Value::from),
    );
    d.insert("fondation".into(), Value::Bool(i.fondation));
    d.insert("electronique".into(), Value::Bool(i.electronique));
    if let Some(competence) = i.competence.as_deref().filter(|c| !c.is_empty()) {
        d.insert("competence".into(), Value::from(competence));
    }
    if i.bonus != 0 {
        d.insert("bonus".into(), Value::from(i.bonus));
    }
    if let Some(arme) = &i.arme {
        d.insert("arme".into(), sans_nom(arme.vers_json()));
    }
    if let Some(armure) = &i.armure {
        d.insert("armure".into(), sans_nom(armure.vers_json()));
    }
    if !i.description.is_empty() {
        d.insert("description".into(), Value::from(i.description.as_str()));
    }
    Value::Object(d)
}

fn textes(dict: &IndexMap<String, String>) -> Value {
    Value::Object(
        dict.iter()
            .map(|(cle, valeur)| (cle.clone(), Value::from(valeur.as_str())))
            .collect(),
    )
}

fn liste(textes: &[String]) -> Value {
    Value::Array(textes.iter().map(|t| Value::from(t.as_str())).collect())
}

/// Les noms des chocs, triés par ordre alphabétique (`sorted(c.name …)`).
fn noms_de_chocs(chocs: &BTreeSet<Choc>) -> Value {
    let mut noms: Vec<&str> = chocs.iter().map(|c| c.nom()).collect();
    noms.sort_unstable();
    Value::from(noms)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::personnage::{AGUERRI, Caracteristique, VETERAN};
    use crate::progression::tests::netrunner;
    use crate::resolution::Difficulte;

    pub(crate) fn donnees_cyberpunk() -> Value {
        ressources::lire_univers("cyberpunk.json").unwrap()
    }

    /// Néo-Tokyo 2087, l'univers cyberpunk étalon.
    pub(crate) fn cyberpunk() -> Univers {
        univers_etalon("cyberpunk.json", false).unwrap()
    }

    /// L'univers fantasy étalon, vérifié comme un univers généré.
    pub(crate) fn fantasy() -> Univers {
        univers_etalon("fantasy.json", true).unwrap()
    }

    fn erreurs_de(modifier: impl FnOnce(&mut Value)) -> Vec<String> {
        let mut donnees = donnees_cyberpunk();
        modifier(&mut donnees);
        Univers::depuis_json(&donnees, true).unwrap_err().erreurs
    }

    fn contient(erreurs: &[String], morceau: &str) -> bool {
        erreurs.iter().any(|e| e.contains(morceau))
    }

    fn points(liste: &[(&str, i32)]) -> IndexMap<String, i32> {
        liste.iter().map(|(n, v)| (n.to_string(), *v)).collect()
    }

    fn textes(liste: &[&str]) -> Vec<String> {
        liste.iter().map(|t| t.to_string()).collect()
    }

    /// La fiche du Netrunner, sans ce que l'univers fournit lui-même.
    pub(crate) fn fiche_kaito() -> FicheCreation {
        let c = netrunner();
        FicheCreation {
            nom: c.nom,
            caracteristiques: c.caracteristiques,
            points_parcours: c.points_parcours,
            points_personnels: c.points_personnels,
            motivation: c.motivation,
            lien: c.lien,
            defaut: c.defaut,
        }
    }

    /// Kaito, le netrunner de REGLES.md 5, créé dans cet univers.
    pub(crate) fn kaito(univers: &Univers) -> Personnage {
        univers
            .creer_personnage("Netrunner", &[], DEBUTANT, &fiche_kaito())
            .unwrap()
    }

    fn kaito_au_cran(univers: &Univers, cran_de_depart: &str) -> Personnage {
        let mut perso = kaito(univers);
        perso.cran = cran_de_depart.to_string();
        perso
    }

    /// Elara, la mage de l'univers Fantasy étalon (`banc.FICHE_ELARA`) : Arcanes 50, 14 PM.
    pub(crate) fn fiche_elara() -> FicheCreation {
        use Caracteristique::*;
        FicheCreation {
            nom: "Elara".into(),
            caracteristiques: [
                (Force, 35),
                (Constitution, 45),
                (Dexterite, 50),
                (Intelligence, 60),
                (Volonte, 70),
                (Presence, 40),
            ]
            .into_iter()
            .collect(),
            points_parcours: points(&[
                ("Magie", 50),
                ("Occultisme", 45),
                ("Érudition", 40),
                ("Perception", 30),
                ("Perspicacité", 30),
                ("Médecine", 45),
                ("Persuasion", 30),
                ("Esquive", 30),
            ]),
            points_personnels: points(&[
                ("Discrétion", 20),
                ("Corps à corps", 20),
                ("Survie", 20),
                ("Athlétisme", 20),
                ("Alchimie", 20),
            ]),
            motivation: "Retrouver le maître qui l'a abandonnée".into(),
            lien: "Son frère cadet Tomas, apprenti forgeron".into(),
            defaut: "Trop orgueilleuse pour demander de l'aide".into(),
        }
    }

    /// Les deux domaines d'Elara.
    pub(crate) fn domaines_elara() -> Vec<String> {
        textes(&["Pyromancie", "Guérison"])
    }

    /// `banc.EQUIPEMENT_KAITO` : ses choix dans les listes du Netrunner.
    pub(crate) fn equipement_kaito() -> ChoixDepart {
        ChoixDepart {
            arme: Some("Pistolet silencieux".into()),
            armure: Some("Veste renforcée".into()),
            implant: Some("Neuroport".into()),
            objets: textes(&["deck", "fausse identité numérique"]),
            ..ChoixDepart::default()
        }
    }

    // --- test_univers.py -------------------------------------------------------------------------------------

    #[test]
    fn charger_l_univers_cyberpunk() {
        let univers = cyberpunk();
        assert_eq!(univers.nom, "Néo-Tokyo 2087");
        assert_eq!(univers.curseur, Curseur::Standard);
        assert!(!univers.magie_active);
        assert_eq!(univers.nom_affiche("Technologie"), "Piratage");
        assert_eq!(univers.nom_affiche("Esquive"), "Esquive"); // pas renommée
        assert_eq!(univers.arme("Pistolet lourd Arasaka").unwrap().bonus().degats, 1);
        let absente = univers.arme("Sabre laser").unwrap_err();
        assert_eq!(
            absente.to_string(),
            "Introuvable dans cet univers : arme « Sabre laser »."
        );
    }

    #[test]
    fn reglages_mentaux_de_l_univers() {
        let reglages = cyberpunk().reglages_mentaux();
        assert!(reglages.monde_impitoyable);
        assert_eq!(reglages.chocs_banals, BTreeSet::from([Choc::ViolenceBrutale]));
    }

    #[test]
    fn creer_kaito_dans_l_univers() {
        let kaito = kaito(&cyberpunk());
        assert_eq!(kaito.competence("Technologie").unwrap(), 75);
        assert_eq!(kaito.competence("Cybernétique").unwrap(), 5); // compétence thématique à sa base
        assert_eq!(kaito.points_destin, 2); // curseur standard
        assert_eq!((kaito.pv, kaito.pv_max()), (23, 23)); // (35 + 45) / 10 + 15 en standard
        assert!(!kaito.competences.contains_key("Magie"));
        // L'économie l'installe selon le rang de son métier (REGLES.md 13.4), valeurs relevées sur la 0.3.
        assert_eq!(
            (kaito.argent, kaito.niveau_de_vie.as_str(), kaito.echeance),
            (2000, "modeste", 8)
        );
    }

    #[test]
    fn parcours_avec_competence_thematique() {
        let mut fiche = fiche_kaito();
        fiche.points_parcours = points(&[
            ("Armes à distance", 55),
            ("Corps à corps", 40),
            ("Esquive", 20),
            ("Athlétisme", 30),
            ("Perception", 25),
            ("Intimidation", 40),
            ("Pilotage", 30),
            ("Cybernétique", 60),
        ]);
        fiche.points_personnels = points(&[("Survie", 40), ("Persuasion", 30), ("Discrétion", 30)]);
        let solo = cyberpunk()
            .creer_personnage("Solo", &[], DEBUTANT, &fiche)
            .unwrap();
        assert_eq!(solo.competence("Cybernétique").unwrap(), 65);
    }

    #[test]
    fn parcours_inconnu() {
        let erreur = cyberpunk()
            .creer_personnage("Chevalier", &[], DEBUTANT, &fiche_kaito())
            .unwrap_err();
        assert!(matches!(erreur, CreationImpossible::Univers(_)));
        assert_eq!(
            erreur.erreurs(),
            ["Parcours inconnu dans Néo-Tokyo 2087 : « Chevalier »."]
        );
    }

    #[test]
    fn aller_retour_en_json() {
        for univers in [cyberpunk(), fantasy()] {
            let ecrit = univers.vers_json();
            let relu = Univers::depuis_json(&ecrit, false).unwrap();
            assert_eq!(relu, univers);
            assert_eq!(relu.vers_json(), ecrit);
        }
    }

    #[test]
    fn habillage_d_une_competence_hors_socle() {
        let erreurs = erreurs_de(|d| {
            d["habillage"]["Piratage"] = Value::from("Hacking");
        });
        assert!(contient(&erreurs, "« Piratage »"));
    }

    #[test]
    fn garde_fous_des_competences_thematiques() {
        let erreurs = erreurs_de(|d| {
            d["competences_thematiques"] = serde_json::json!([
                {"nom": "Être génial", "base": 80, "description": "Tout."},
                {"nom": "Médecine", "base": 5, "description": "Doublon du socle."},
                {"nom": "Sans description", "base": 5},
                {"nom": "Quatrième", "base": 5, "description": "Une de trop."},
            ]);
        });
        assert!(contient(&erreurs, "Au plus 3"));
        assert!(contient(&erreurs, "« Être génial » : la base"));
        assert!(contient(&erreurs, "« Médecine » existe déjà"));
        assert!(contient(&erreurs, "« Sans description » n'a pas de description"));
    }

    #[test]
    fn parcours_invalides() {
        let erreurs = erreurs_de(|d| {
            d["parcours"]["Mage"] = serde_json::json!([
                "Magie",
                "Érudition",
                "Occultisme",
                "Perception",
                "Perspicacité",
                "Médecine",
                "Sciences",
                "Arts"
            ]);
            d["parcours"]["Court"] = serde_json::json!(["Esquive"]);
        });
        // La magie est désactivée.
        assert!(contient(
            &erreurs,
            "« Mage » utilise une compétence absente : « Magie »"
        ));
        assert!(contient(&erreurs, "« Court » doit avoir 8"));
    }

    #[test]
    fn armurerie_verifiee() {
        let erreurs = erreurs_de(|d| {
            d["armes"].as_array_mut().unwrap().push(serde_json::json!({
                "nom": "Épée du destin", "competence": "Corps à corps", "degats": "4d20", "portee": "contact",
                "qualite": "légendaire"
            }));
            d["armures"]
                .as_array_mut()
                .unwrap()
                .push(serde_json::json!({"nom": "Exo", "protection": 5, "malus": {"Piratage": -20}}));
        });
        assert!(
            erreurs
                .iter()
                .any(|e| e.contains("Épée du destin") && e.contains("légendaire"))
        );
        assert!(contient(&erreurs, "Exo : malus sur une compétence absente"));
    }

    #[test]
    fn fichier_mal_forme() {
        let modifications: [fn(&mut Value); 4] = [
            |d| d["curseur"] = Value::from("épique"),
            |d| d["chocs_banals"] = serde_json::json!(["CHOC_INVENTE"]),
            |d| {
                d.as_object_mut().unwrap().shift_remove("genre");
            },
            |d| d["armes"][0]["portee"] = Value::from("très loin"),
        ];
        for modifier in modifications {
            let erreurs = erreurs_de(modifier);
            assert!(contient(&erreurs, "mal formé"), "{erreurs:?}");
        }
    }

    #[test]
    fn le_fichier_d_origine_n_est_pas_modifie() {
        let avant = donnees_cyberpunk();
        let copie = avant.clone();
        Univers::depuis_json(&copie, false).unwrap().vers_json();
        assert_eq!(copie, avant);
        assert_eq!(donnees_cyberpunk(), avant);
    }

    // --- test_depart.py (ce qui ne passe pas par la bibliothèque) -------------------------------------------

    #[test]
    fn neo_tokyo_a_ses_parcours_ses_implants_et_ses_vehicules() {
        // La part de `test_neo_tokyo_est_compose_depuis_la_bibliotheque` qui ne compose rien.
        let u = cyberpunk();
        assert_eq!(u.parcours.len(), 19);
        assert_eq!(
            u.parcours["Netrunner"].last().map(String::as_str),
            Some("Esquive")
        );
        assert!(u.descriptions["Solo"].starts_with("Mercenaire augmenté"));
        assert!(!u.implants.is_empty() && !u.vehicules.is_empty() && u.domaines.is_empty());
        // Les modèles de marque sont là.
        assert_eq!(
            u.arme("Pistolet lourd Arasaka").unwrap().fabricant.as_deref(),
            Some("Arasaka")
        );
    }

    #[test]
    fn kaito_choisit_dans_les_listes_du_netrunner() {
        let u = cyberpunk();
        let mut perso = kaito(&u);
        let depart = u.equiper(&mut perso, &equipement_kaito()).unwrap();
        assert_eq!(
            depart,
            Depart {
                arme: Some("Pistolet silencieux".into()),
                armure: Some("Veste renforcée".into()),
                vehicule: None
            }
        );
        assert_eq!(perso.implants[0]["nom"], "Neuroport");
        assert_eq!(perso.sm_max(), 48);
        assert_eq!(perso.objets, ["deck", "fausse identité numérique"]);
        // L'inventaire de départ est fait (REGLES.md 13.4).
        assert!(perso.inventaire.is_some());
    }

    /// Un changement des choix de départ.
    type Changement = fn(&mut ChoixDepart);

    #[test]
    fn un_choix_hors_des_listes_est_refuse() {
        let cas: [(Changement, &str); 5] = [
            (
                |c| c.arme = Some("Fusil d'assaut".into()),
                "n'est pas dans la liste « armes »",
            ),
            (
                |c| c.implant = Some("Lames-mantis".into()),
                "n'est pas dans la liste « implants »",
            ),
            (
                |c| c.vehicule = Some("Moto sportive".into()),
                "ne propose rien pour « vehicules »",
            ),
            (|c| c.objets = textes(&["deck"]), "2 objets différents"),
            (|c| c.objets = textes(&["deck", "un tank"]), "2 objets différents"),
        ];
        let u = cyberpunk();
        for (changer, erreur) in cas {
            let mut choix = equipement_kaito();
            changer(&mut choix);
            let erreurs = u.equiper(&mut kaito(&u), &choix).unwrap_err().erreurs;
            assert!(contient(&erreurs, erreur), "{erreurs:?}");
        }
    }

    #[test]
    fn les_messages_d_un_choix_hors_des_listes() {
        let u = cyberpunk();
        let choix = ChoixDepart {
            arme: Some("Fusil d'assaut".into()),
            ..equipement_kaito()
        };
        assert_eq!(
            u.verifier_depart("Netrunner", &choix),
            [
                "« Fusil d'assaut » n'est pas dans la liste « armes » : Pistolet léger, Pistolet silencieux, rien."
            ]
        );
        let sans_objets = ChoixDepart {
            objets: Vec::new(),
            ..equipement_kaito()
        };
        assert_eq!(
            u.verifier_depart("Netrunner", &sans_objets),
            [
                "2 objets différents, parmi : deck, câbles d'interface, lunettes AR, fausse identité numérique."
            ]
        );
        assert_eq!(
            u.verifier_depart("Chevalier", &choix),
            ["Le parcours « Chevalier » n'a pas de listes d'équipement."]
        );
    }

    #[test]
    fn rien_quand_la_liste_le_permet() {
        let u = cyberpunk();
        let choix = ChoixDepart {
            implant: Some("Paume d'interface".into()),
            objets: textes(&["câbles d'interface", "lunettes AR"]),
            ..ChoixDepart::default()
        };
        let depart = u.equiper(&mut kaito(&u), &choix).unwrap();
        assert!(depart.arme.is_none() && depart.armure.is_none());
    }

    #[test]
    fn le_coursier_part_avec_sa_moto() {
        let u = cyberpunk();
        let vehicules = options_de(&u.equipements["Coursier"], "vehicules");
        assert!(!vehicules.is_empty());
        for v in vehicules.iter().flatten() {
            assert!(["léger", "moyen"].contains(&u.vehicule(v).unwrap().gabarit.as_str()));
        }
    }

    #[test]
    fn les_listes_de_depart_sont_verifiees() {
        let cas = [
            ("armures", "Armure tactique", "protège plus de 3"),
            ("armes", "Pistolet lourd Arasaka", "d'origine et sans fabricant"),
            ("implants", "Réflexes câblés Kerenzikov", "gamme standard"),
            ("vehicules", "Blindé de transport", "trop lourd"),
            ("armes", "Sabre laser", "Introuvable"),
        ];
        for (case, option, erreur) in cas {
            let mut donnees = donnees_cyberpunk();
            donnees["equipements"]["Netrunner"][case] = serde_json::json!([option]);
            let erreurs = Univers::depuis_json(&donnees, false).unwrap_err().erreurs;
            assert!(contient(&erreurs, erreur), "{erreurs:?}");
        }
        let mut donnees = donnees_cyberpunk();
        donnees["equipements"]["Netrunner"]["armes"] = serde_json::json!(["Sabre laser"]);
        assert_eq!(
            Univers::depuis_json(&donnees, false).unwrap_err().erreurs,
            ["Netrunner : Introuvable dans cet univers : arme « Sabre laser »."]
        );
    }

    // --- test_trame.py : les pièces au-dessus du départ (REGLES.md 5) ---------------------------------------

    #[test]
    fn les_pieces_au_dessus() {
        let u = cyberpunk();
        let possibles = u.pieces_possibles();
        assert_eq!(possibles["Pistolet lourd Arasaka"], PIECE_ARME);
        assert_eq!(possibles["Armure tactique"], PIECE_ARMURE);
        assert_eq!(possibles["Viseur balistique"], PIECE_IMPLANT);
        // Unique : jamais au départ.
        assert!(!possibles.contains_key("Fusil à rail Militech « Breakthrough »"));
        assert!(!possibles.contains_key("Gilet balistique") && !possibles.contains_key("Neuroport"));
        assert_eq!(
            u.verifier_pieces(&[], DEBUTANT, None, "droit"),
            Vec::<String>::new()
        );
        assert!(u.verifier_pieces(&[], AGUERRI, None, "droit")[0].contains("1 pièce(s)"));
        let deux_armures = textes(&["Armure tactique", "Exosquelette léger"]);
        assert!(
            u.verifier_pieces(&deux_armures, VETERAN, None, "droit")
                .join(" ")
                .to_lowercase()
                .contains("une seule pièce de chaque sorte")
        );
        assert!(u.verifier_pieces(&textes(&["Katana"]), AGUERRI, None, "droit")[0].contains("pas une pièce"));
        // Les 27 pièces de Néo-Tokyo, dans l'ordre de la 0.3.
        let noms: Vec<&str> = possibles.keys().map(String::as_str).collect();
        assert_eq!(noms.len(), 27);
        assert_eq!(
            (noms[0], noms[5], noms[8], noms[26]),
            (
                "Pistolet lourd Arasaka",
                "Armure tactique",
                "Mémoire eidétique",
                "Amortisseurs silencieux"
            )
        );
    }

    #[test]
    fn un_implant_au_dessus_s_ajoute_et_coute_sa_sante_mentale() {
        // La part univers du test de la trame (le brouillon de création n'est pas encore porté) : le cortex
        // frontal demande d'abord un neuroport.
        let u = cyberpunk();
        let memoire = textes(&["Mémoire eidétique"]);
        let erreurs = u.verifier_pieces(&memoire, AGUERRI, Some("Paume d'interface"), "droit");
        assert!(contient(&erreurs, "neuroport"), "{erreurs:?}");
        assert_eq!(
            u.verifier_pieces(&memoire, AGUERRI, Some("Neuroport"), "droit"),
            Vec::<String>::new()
        );
        let mut perso = kaito_au_cran(&u, AGUERRI);
        let choix = ChoixDepart {
            pieces: memoire,
            ..equipement_kaito()
        };
        u.equiper(&mut perso, &choix).unwrap();
        assert_eq!(perso.implants.last().unwrap()["nom"], "Mémoire eidétique");
        assert_eq!(perso.sm, perso.sm_max());
        let erreurs = u
            .equiper(&mut kaito_au_cran(&u, AGUERRI), &equipement_kaito())
            .unwrap_err()
            .erreurs;
        assert!(contient(&erreurs, "1 pièce"), "{erreurs:?}");
    }

    #[test]
    fn une_arme_ou_une_armure_au_dessus_remplace_celle_du_metier() {
        let u = cyberpunk();
        let mut perso = kaito_au_cran(&u, VETERAN);
        let choix = ChoixDepart {
            pieces: textes(&["Pistolet lourd Arasaka", "Armure tactique"]),
            ..equipement_kaito()
        };
        let depart = u.equiper(&mut perso, &choix).unwrap();
        assert_eq!(depart.arme.as_deref(), Some("Pistolet lourd Arasaka"));
        assert_eq!(depart.armure.as_deref(), Some("Armure tactique"));
        let objets = perso.inventaire.as_ref().unwrap()["objets"]
            .as_array()
            .unwrap()
            .clone();
        let noms: Vec<&str> = objets.iter().map(|o| o["nom"].as_str().unwrap()).collect();
        assert!(noms.contains(&"Pistolet lourd Arasaka") && noms.contains(&"Armure tactique"));
        assert!(!noms.contains(&"Pistolet silencieux"));
    }

    // --- test_magie.py : les domaines de l'univers Fantasy --------------------------------------------------

    #[test]
    fn puissance_cout_et_difficulte_des_sorts_de_l_univers() {
        let f = fantasy();
        assert_eq!(f.sort("Brasier").unwrap().cout(), 7); // majeur + une propriété
        // Improvisation modérée : un cran de plus.
        assert_eq!(
            f.sort("Écran de fumée").unwrap().difficulte(),
            Difficulte::Difficile
        );
        assert_eq!(
            f.sort("Allumer ou souffler une flamme").unwrap().difficulte(),
            Difficulte::Normale
        );
        assert!(f.sort("Boule de neige").is_err());
    }

    #[test]
    fn les_domaines_d_exemple_sont_valides() {
        let f = fantasy();
        assert_eq!(verifier_domaines(&f.domaines), Vec::<String>::new());
        assert!(!f.domaine("Guérison").unwrap().effets.contains(&Effet::Attaque));
    }

    #[test]
    fn verifier_les_domaines_d_un_univers() {
        let f = fantasy();
        assert!(contient(
            &verifier_domaines(&f.domaines[..2]),
            "de 3 à 6 domaines"
        ));
        let mut double = f.domaines[..3].to_vec();
        double.push(f.domaines[0].clone());
        assert!(contient(&verifier_domaines(&double), "existe deux fois"));
    }

    #[test]
    fn un_perso_choisit_deux_domaines() {
        let f = fantasy();
        let elara = f
            .creer_personnage("Mage", &domaines_elara(), DEBUTANT, &fiche_elara())
            .unwrap();
        assert_eq!(elara.domaines, domaines_elara());
        assert_eq!(elara.pm, 14);
        assert_eq!(f.sorts_connus(&elara.domaines).unwrap().len(), 18);
        let un_seul = f.creer_personnage("Mage", &textes(&["Pyromancie"]), DEBUTANT, &fiche_elara());
        assert!(contient(un_seul.unwrap_err().erreurs(), "2 domaines"));
        let inconnu = f.creer_personnage(
            "Mage",
            &textes(&["Pyromancie", "Chronomancie"]),
            DEBUTANT,
            &fiche_elara(),
        );
        assert!(contient(inconnu.unwrap_err().erreurs(), "inconnu"));
        // Les sorts savent d'où ils viennent.
        let sort = f.sort("Brasier").unwrap();
        assert_eq!(sort.domaine, "Pyromancie");
        assert!(!sort.improvisation && f.sort("Écran de fumée").unwrap().improvisation);
    }

    #[test]
    fn une_fiche_qui_enfreint_la_creation_est_refusee_par_ses_regles() {
        let mut fiche = fiche_kaito();
        fiche.motivation = String::new();
        let erreur = cyberpunk()
            .creer_personnage("Netrunner", &[], DEBUTANT, &fiche)
            .unwrap_err();
        assert!(matches!(erreur, CreationImpossible::Creation(_)));
        assert!(contient(erreur.erreurs(), "« motivation » est vide"));
    }

    // --- test_implants.py : le catalogue de la bibliothèque greffé sur Néo-Tokyo ----------------------------

    /// Néo-Tokyo, avec le catalogue d'implants de la bibliothèque.
    fn neo_tokyo_chrome() -> Univers {
        let mut donnees = donnees_cyberpunk();
        let catalogue: Value = ressources::lire_bibliotheque("implants.json").unwrap();
        let implants: Vec<Value> = catalogue["implants"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| {
                let mut i = i.as_object().unwrap().clone();
                i.shift_remove("genres");
                Value::Object(i)
            })
            .collect();
        donnees["implants"] = serde_json::json!({"systemes": catalogue["systemes"], "implants": implants});
        Univers::depuis_json(&donnees, false).unwrap()
    }

    #[test]
    fn le_catalogue_est_valide() {
        let u = neo_tokyo_chrome();
        assert_eq!(u.verifier(false), Vec::<String>::new());
        assert!(u.implants.len() > 50);
        // Le catalogue sert au corps du personnage.
        let catalogue = u.catalogue();
        let poses: Vec<Dict> = Vec::new();
        let corps = catalogue.corps(&poses);
        assert!(
            corps
                .verifier_pose(u.implant("Neuroport").unwrap(), None)
                .is_empty()
        );
    }

    // --- Ce que les autres modules attendent de l'univers ---------------------------------------------------

    #[test]
    fn l_univers_est_une_armurerie_et_un_assortiment() {
        let u = cyberpunk();
        let armurerie: &dyn Armurerie = &u;
        assert!(armurerie.arme("Pistolet silencieux").is_some() && armurerie.arme("Sabre laser").is_none());
        let assortiment: &dyn Assortiment = &u;
        assert_eq!(assortiment.nom(), "Néo-Tokyo 2087");
        assert_eq!(assortiment.monnaie(), "crédits");
        assert_eq!(assortiment.armes().len(), u.armes.len());
        assert!(assortiment.implant("Neuroport").is_some());
        assert!(assortiment.vehicule("Blindé de transport").is_some());
        assert!(u.vehicule("Tapis volant").is_err() && u.domaine("Pyromancie").is_err());
        assert_eq!(
            u.implant("Tapis volant").unwrap_err().to_string(),
            "Introuvable dans cet univers : implant « Tapis volant »."
        );
    }

    #[test]
    fn le_nom_local_suit_les_origines() {
        let mut u = cyberpunk();
        assert_eq!(u.nom_local("Neuroport"), "Neuroport");
        u.origines.insert("Port neural".into(), "Neuroport".into());
        assert_eq!(u.nom_local("Neuroport"), "Port neural");
        assert_eq!(Assortiment::origine(&u, "Port neural"), Some("Neuroport"));
        // Les origines s'écrivent et se relisent.
        let relu = Univers::depuis_json(&u.vers_json(), false).unwrap();
        assert_eq!(relu.origines, u.origines);
    }

    #[test]
    fn un_calibre_s_ecrit_et_se_relit() {
        // La part univers de `test_appliquer_pose_le_calibre_et_suit_le_renommage` (le générateur n'est pas
        // encore porté).
        let mut donnees = donnees_cyberpunk();
        donnees["armes"][0]["calibre"] = Value::from(".45 ACP");
        let u = Univers::depuis_json(&donnees, false).unwrap();
        assert_eq!(u.armes[0].calibre.as_deref(), Some(".45 ACP"));
        assert_eq!(u.vers_json()["armes"][0]["calibre"], ".45 ACP");
        assert!(u.arme("Couteau").unwrap().calibre.is_none());
    }

    #[test]
    fn le_json_ecrit_suit_l_ordre_de_la_0_3() {
        let ecrit = cyberpunk().vers_json();
        let cles: Vec<&str> = ecrit.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(
            cles,
            [
                "nom",
                "genre",
                "cadre",
                "curseur",
                "monde_impitoyable",
                "magie",
                "habillage",
                "competences_thematiques",
                "parcours",
                "armes",
                "armures",
                "chocs_banals",
                "chocs_normaux",
                "domaines",
                "implants",
                "vehicules",
                "descriptions",
                "equipements",
                "rangs",
                "monnaie",
                "niveaux_de_vie"
            ]
        );
        let f = fantasy().vers_json();
        let domaine = &f["domaines"][0];
        let cles: Vec<&str> = domaine.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(cles, ["nom", "description", "effets", "sorts", "improvisations"]);
        let effets: Vec<&str> = domaine["effets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e.as_str().unwrap())
            .collect();
        let mut tries = effets.clone();
        tries.sort_unstable();
        assert_eq!(effets, tries);
    }

    #[test]
    fn un_univers_vide_a_les_valeurs_de_la_0_3() {
        let mut donnees = serde_json::json!({"nom": "Vide", "genre": "Essai"});
        let u = Univers::depuis_json(&donnees, false).unwrap();
        assert_eq!(u, Univers::nouveau("Vide", "Essai"));
        donnees["cadre"] = Value::from("");
        donnees["curseur"] = Value::from("standard");
        assert_eq!(Univers::depuis_json(&donnees, false).unwrap(), u);
        let erreurs = Univers::depuis_json(&serde_json::json!({"nom": " ", "genre": "Essai"}), false)
            .unwrap_err()
            .erreurs;
        assert_eq!(erreurs, ["L'univers n'a pas de nom."]);
    }
}
