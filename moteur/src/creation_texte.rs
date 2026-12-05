//! La création de personnage guidée, en texte (REGLES.md 5), en attendant l'interface graphique.
//!
//! À chaque étape, le code propose ; le joueur garde (Entrée), saisit lui-même, ou relance. « tout » au début :
//! tout est proposé d'un coup (les chiffres par le code, la personnalité par le LLM), puis on relit le
//! récapitulatif. Le guide parle au joueur par la [`Console`].

use indexmap::IndexMap;
use thiserror::Error;

use crate::campagne::strip_python;
use crate::console::{Console, Interrompu};
use crate::creation::{
    Brouillon, ErreurCreation, Etape, EtapeInvalide, SEXES, proposer_caracteristiques, proposer_domaines,
    proposer_equipement, proposer_personnalite, proposer_points_parcours, proposer_points_personnels,
    tout_proposer,
};
use crate::generateur::texte_python;
use crate::hasard::Hasard;
use crate::llm::{Discuter, ErreurLLM};
use crate::personnage::{CRANS, Caracteristique, DEBUTANT, Personnage, cran};
use crate::univers::{Depart, Univers};

/// Les abréviations des caractéristiques, sur leurs trois premières lettres.
pub const ABREVIATIONS: [(&str, Caracteristique); 7] = [
    ("for", Caracteristique::Force),
    ("con", Caracteristique::Constitution),
    ("dex", Caracteristique::Dexterite),
    ("int", Caracteristique::Intelligence),
    ("vol", Caracteristique::Volonte),
    ("pre", Caracteristique::Presence),
    ("pré", Caracteristique::Presence),
];

/// Ce qui arrête le guide.
#[derive(Debug, Error)]
pub enum ErreurGuide {
    /// Le joueur a quitté la création (« q » ou « quitter »).
    #[error("Le joueur a quitté la création.")]
    Abandon,
    #[error(transparent)]
    Interrompu(#[from] Interrompu),
    #[error(transparent)]
    Etape(#[from] EtapeInvalide),
    #[error(transparent)]
    Llm(#[from] ErreurLLM),
}

impl From<ErreurCreation> for ErreurGuide {
    fn from(erreur: ErreurCreation) -> Self {
        match erreur {
            ErreurCreation::Etape(e) => Self::Etape(e),
            ErreurCreation::Llm(e) => Self::Llm(e),
        }
    }
}

/// « Piratage 70, Esquive 15 » → [("Piratage", 70), ("Esquive", 15)].
fn paires(texte: &str) -> Result<Vec<(String, i32)>, EtapeInvalide> {
    let mut paires = Vec::new();
    for morceau in texte.split(',') {
        let morceau = strip_python(morceau);
        let lue = morceau.rsplit_once(' ').and_then(|(nom, valeur)| {
            let chiffres = valeur.trim_start_matches('-');
            let lisible = !chiffres.is_empty() && chiffres.chars().all(|c| c.is_ascii_digit());
            lisible
                .then(|| valeur.parse::<i32>().ok())
                .flatten()
                .map(|v| (strip_python(nom).to_string(), v))
        });
        match lue {
            Some(paire) => paires.push(paire),
            None => {
                return Err(EtapeInvalide::new(vec![format!(
                    "Je ne comprends pas « {morceau} » : écris « Nom valeur »."
                )]));
            }
        }
    }
    Ok(paires)
}

/// « for 50, con 45, dex 60, int 65, vol 40, pré 40 ».
pub fn lire_caracteristiques(texte: &str) -> Result<IndexMap<Caracteristique, i32>, EtapeInvalide> {
    let mut valeurs = IndexMap::new();
    for (nom, valeur) in paires(texte)? {
        let debut: String = nom.to_lowercase().chars().take(3).collect();
        let Some((_, cle)) = ABREVIATIONS.iter().find(|(a, _)| *a == debut) else {
            return Err(EtapeInvalide::new(vec![format!(
                "Caractéristique inconnue : « {nom} » (for, con, dex, int, vol, pré)."
            )]));
        };
        valeurs.insert(*cle, valeur);
    }
    Ok(valeurs)
}

/// Les compétences sous leur nom dans l'univers (« Piratage ») ou dans le socle (« Technologie »).
pub fn lire_points(univers: &Univers, texte: &str) -> Result<IndexMap<String, i32>, EtapeInvalide> {
    let disponibles = univers.competences_disponibles();
    let mut inverse: IndexMap<String, String> = disponibles
        .keys()
        .map(|c| (c.to_lowercase(), c.clone()))
        .collect();
    inverse.extend(
        disponibles
            .keys()
            .map(|c| (univers.nom_affiche(c).to_lowercase(), c.clone())),
    );
    let mut points: IndexMap<String, i32> = IndexMap::new();
    for (nom, valeur) in paires(texte)? {
        let Some(socle) = inverse.get(&nom.to_lowercase()) else {
            return Err(EtapeInvalide::new(vec![format!(
                "Compétence inconnue dans cet univers : « {nom} »."
            )]));
        };
        *points.entry(socle.clone()).or_insert(0) += valeur;
    }
    Ok(points)
}

fn objets_lisibles(equipement: &crate::personnage::Dict) -> Vec<String> {
    ["arme", "armure", "implant", "vehicule"]
        .iter()
        .filter(|c| crate::commerce::vrai(equipement.get(**c)))
        .map(|c| texte_python(equipement.get(*c)))
        .collect()
}

fn liste(equipement: &crate::personnage::Dict, cle: &str) -> Vec<String> {
    equipement
        .get(cle)
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .map(|v| texte_python(Some(v)))
        .collect()
}

/// Le récapitulatif du brouillon, ligne par ligne, avec ses avertissements.
pub fn resume(b: &Brouillon) -> Vec<String> {
    let u = b.univers;
    let mut lignes = vec![format!("Parcours : {}", b.parcours)];
    if !b.caracteristiques.is_empty() {
        let caracteristiques: Vec<String> = b
            .caracteristiques
            .iter()
            .map(|(c, v)| format!("{} {v}", c.libelle()))
            .collect();
        lignes.push(format!("Caractéristiques : {}", caracteristiques.join(", ")));
    }
    if !b.points_parcours.is_empty() || !b.points_personnels.is_empty() {
        let mut competences: Vec<&String> = b.points_parcours.keys().collect();
        for c in b.points_personnels.keys() {
            if !competences.contains(&c) {
                competences.push(c);
            }
        }
        competences.sort_by_key(|c| -b.valeur(c));
        let lisibles: Vec<String> = competences
            .iter()
            .map(|c| format!("{} {}", u.nom_affiche(c), b.valeur(c)))
            .collect();
        lignes.push(format!("Compétences : {}", lisibles.join(", ")));
    }
    if !b.domaines.is_empty() {
        lignes.push(format!("Domaines : {}", b.domaines.join(", ")));
    }
    let e = &b.equipement;
    if !e.is_empty() {
        let mut objets = objets_lisibles(e);
        objets.extend(liste(e, "objets"));
        let objets = if objets.is_empty() {
            "rien".to_string()
        } else {
            objets.join(", ")
        };
        lignes.push(format!("Équipement : {objets}"));
        let pieces = liste(e, "pieces");
        if !pieces.is_empty() {
            lignes.push(format!("En plus ({}) : {}", b.cran, pieces.join(", ")));
        }
    }
    let r = &b.roleplay;
    if !r.is_empty() {
        let champ = |cle: &str| r.get(cle).map_or("", String::as_str);
        let sexe = champ("sexe");
        let sexe = if sexe.is_empty() {
            String::new()
        } else {
            format!(" ({sexe})")
        };
        lignes.push(format!("Nom : {}{sexe}", champ("nom")));
        lignes.push(format!("Motivation : {}", champ("motivation")));
        lignes.push(format!("Lien : {}", champ("lien")));
        lignes.push(format!("Défaut : {}", champ("defaut")));
        if !champ("allure").is_empty() {
            lignes.push(format!("Allure : {}", champ("allure")));
        }
    }
    lignes.extend(b.avertissements().into_iter().map(|a| format!("⚠ {a}")));
    lignes
}

/// Ce que le code propose à une étape, d'après le brouillon (et le hasard pour les domaines et l'équipement).
type Proposer = dyn Fn(&Brouillon, &mut Hasard) -> Etape;
/// Ce que le joueur écrit, lu en valeur d'étape.
type Lire<'l> = dyn Fn(&str) -> Result<Etape, EtapeInvalide> + 'l;

/// Le dialogue de création. Il parle par la console ; `serveur` : le LLM, s'il est là pour la personnalité.
pub struct Guide<'u, 'c> {
    pub univers: &'u Univers,
    console: &'c mut dyn Console,
    pub serveur: Option<&'c dyn Discuter>,
    pub budget: Option<u32>,
    pub hasard: Hasard,
    pub cran: String,
}

impl<'u, 'c> Guide<'u, 'c> {
    /// Un guide sans LLM, au cran débutant, avec le hasard du système.
    pub fn new(univers: &'u Univers, console: &'c mut dyn Console) -> Self {
        Self {
            univers,
            console,
            serveur: None,
            budget: None,
            hasard: Hasard::du_systeme(),
            cran: DEBUTANT.to_string(),
        }
    }

    fn dire(&mut self, texte: &str) -> Result<(), ErreurGuide> {
        Ok(self.console.sortie(texte)?)
    }

    /// Pose une question ; « q » ou « quitter » abandonne la création.
    pub fn demander(&mut self, question: &str) -> Result<String, ErreurGuide> {
        let reponse = strip_python(&self.console.entree(question)?).to_string();
        if matches!(reponse.to_lowercase().as_str(), "q" | "quitter") {
            return Err(ErreurGuide::Abandon);
        }
        Ok(reponse)
    }

    /// Propose, puis garde, relance ou lit la saisie du joueur, jusqu'à une valeur valide.
    fn etape(
        &mut self,
        b: &mut Brouillon<'u>,
        titre: &str,
        proposer: &Proposer,
        lire: Option<&Lire>,
        aide: &str,
    ) -> Result<(), ErreurGuide> {
        let mut propose = proposer(b, &mut self.hasard);
        loop {
            let texte = format!("\n{titre} — proposé : {}", self.lisible(&propose));
            self.dire(&texte)?;
            let aide = if aide.is_empty() {
                String::new()
            } else {
                format!(", ou {aide}")
            };
            let reponse = self.demander(&format!("Entrée pour garder, « r » pour relancer{aide} : "))?;
            let resultat = if reponse.is_empty() {
                b.fixer(propose.clone())
            } else if reponse.to_lowercase() == "r" {
                propose = proposer(b, &mut self.hasard);
                continue;
            } else {
                match lire {
                    None => Err(EtapeInvalide::new(vec!["Ici, garde ou relance.".to_string()])),
                    Some(lire) => lire(&reponse).and_then(|valeur| b.fixer(valeur)),
                }
            };
            match resultat {
                Ok(()) => return Ok(()),
                Err(erreur) => {
                    for e in &erreur.erreurs {
                        self.dire(&format!("  ✗ {e}"))?;
                    }
                }
            }
        }
    }

    /// Une valeur d'étape, lisible par le joueur.
    pub fn lisible(&self, valeur: &Etape) -> String {
        let u = self.univers;
        match valeur {
            Etape::Caracteristiques(v) => v
                .iter()
                .map(|(c, x)| format!("{} {x}", c.libelle()))
                .collect::<Vec<_>>()
                .join(", "),
            Etape::PointsParcours(v) | Etape::PointsPersonnels(v) => v
                .iter()
                .map(|(c, x)| format!("{} +{x}", u.nom_affiche(c)))
                .collect::<Vec<_>>()
                .join(", "),
            Etape::Equipement(v) => {
                let mut tout = objets_lisibles(v);
                tout.extend(liste(v, "objets"));
                tout.extend(liste(v, "pieces").into_iter().map(|p| format!("{p} (en plus)")));
                if tout.is_empty() {
                    "rien".to_string()
                } else {
                    tout.join(", ")
                }
            }
            Etape::Domaines(v) => {
                if v.is_empty() {
                    "aucun".to_string()
                } else {
                    v.join(", ")
                }
            }
            Etape::Parcours(v) => v.clone(),
            Etape::Roleplay(v) => format!("{v:?}"),
        }
    }

    /// Le personnage créé, et ce qu'il emporte en main.
    pub fn creer(&mut self) -> Result<(Personnage, Option<Depart>), ErreurGuide> {
        Ok(self.composer()?.finaliser()?)
    }

    /// Tout le dialogue, jusqu'à un brouillon complet que le moteur accepte.
    pub fn composer(&mut self) -> Result<Brouillon<'u>, ErreurGuide> {
        let u = self.univers;
        self.dire(&format!("\n=== Création de ton personnage — {} ===", u.nom))?;
        if self.cran != DEBUTANT {
            let c = cran(&self.cran).unwrap_or(&CRANS[0]);
            let texte = format!(
                "Un personnage {} : {} points personnels, {} au plus dans une compétence, {} pièce(s) d'équipement \
                 au-dessus du départ.",
                self.cran, c.points_personnels, c.plafond, c.pieces
            );
            self.dire(&texte)?;
        }
        let reponse =
            self.demander("« tout » pour tout proposer d'un coup, Entrée pour y aller pas à pas : ")?;
        let mut b = if reponse.to_lowercase() == "tout" {
            let cran_de_depart = self.cran.clone();
            tout_proposer(
                u,
                self.serveur,
                self.budget,
                &mut self.hasard,
                None,
                &cran_de_depart,
            )?
        } else {
            self.pas_a_pas("")?
        };
        loop {
            if b.roleplay.is_empty() {
                self.roleplay(&mut b)?;
            }
            self.dire(&format!("\n{}", resume(&b).join("\n")))?;
            let reponse = self
                .demander("Entrée pour valider, « p » pour reprendre pas à pas : ")?
                .to_lowercase();
            if reponse == "p" {
                let parcours = b.parcours.clone();
                b = self.pas_a_pas(&parcours)?;
                continue;
            }
            // le moteur refait toutes les vérifications ; le personnage sera créé à partir du brouillon
            match b.finaliser() {
                Ok(_) => return Ok(b),
                Err(erreur) => {
                    for e in &erreur.erreurs {
                        self.dire(&format!("  ✗ {e}"))?;
                    }
                    let parcours = b.parcours.clone();
                    b = self.pas_a_pas(&parcours)?;
                }
            }
        }
    }

    /// Les étapes une à une ; `parcours` : celui qu'Entrée garde (vide : aucun).
    pub fn pas_a_pas(&mut self, parcours: &str) -> Result<Brouillon<'u>, ErreurGuide> {
        let u = self.univers;
        let mut b = Brouillon::au_cran(u, &self.cran);
        let mut noms: Vec<&String> = u.parcours.keys().collect();
        noms.sort();
        self.dire("\nLes parcours :")?;
        for (i, nom) in noms.iter().enumerate() {
            let description = u.descriptions.get(*nom).map_or("", String::as_str);
            self.dire(&format!("  {}. {nom} — {description}", i + 1))?;
        }
        loop {
            let entree = if parcours.is_empty() {
                String::new()
            } else {
                format!(", Entrée pour {parcours}")
            };
            let reponse = self.demander(&format!("Ton parcours (numéro ou nom{entree}) : "))?;
            let numero = (!reponse.is_empty() && reponse.chars().all(|c| c.is_ascii_digit()))
                .then(|| reponse.parse::<usize>().ok())
                .flatten()
                .filter(|n| (1..=noms.len()).contains(n));
            let choisi = if reponse.is_empty() {
                parcours.to_string()
            } else if let Some(n) = numero {
                noms.get(n - 1).map_or_else(String::new, |nom| (*nom).clone())
            } else {
                reponse
            };
            match b.fixer(Etape::Parcours(choisi)) {
                Ok(()) => break,
                Err(erreur) => {
                    let premiere = erreur.erreurs.first().cloned().unwrap_or_default();
                    self.dire(&format!("  ✗ {premiere}"))?;
                }
            }
        }
        self.etape(
            &mut b,
            "Caractéristiques (300 points, de 20 à 80)",
            &|b, _| Etape::Caracteristiques(proposer_caracteristiques(b)),
            Some(&|t| lire_caracteristiques(t).map(Etape::Caracteristiques)),
            "écris « for 50, con 45, dex 60, int 65, vol 40, pré 40 »",
        )?;
        self.etape(
            &mut b,
            "Points de parcours (300, sur ses 8 compétences)",
            &|b, _| Etape::PointsParcours(proposer_points_parcours(b)),
            Some(&|t| lire_points(u, t).map(Etape::PointsParcours)),
            "écris « Piratage 70, … »",
        )?;
        let points = cran(&self.cran).unwrap_or(&CRANS[0]).points_personnels;
        self.etape(
            &mut b,
            &format!("Points personnels ({points}, sur n'importe quelles compétences)"),
            &|b, _| Etape::PointsPersonnels(proposer_points_personnels(b)),
            Some(&|t| lire_points(u, t).map(Etape::PointsPersonnels)),
            "écris « Esquive 20, … »",
        )?;
        if u.magie_active && !u.domaines.is_empty() {
            self.etape(
                &mut b,
                "Domaines de magie (2)",
                &|b, hasard| Etape::Domaines(proposer_domaines(b, hasard)),
                Some(&|t| {
                    Ok(Etape::Domaines(
                        t.split(',').map(|d| strip_python(d).to_string()).collect(),
                    ))
                }),
                "écris « Pyromancie, Guérison »",
            )?;
        }
        if u.equipements.get(&b.parcours).is_some_and(|l| !l.is_empty()) {
            self.etape(
                &mut b,
                "Équipement de départ",
                &|b, hasard| Etape::Equipement(proposer_equipement(b, hasard)),
                None,
                "",
            )?;
        }
        Ok(b)
    }

    /// La personnalité : proposée par le LLM s'il répond, sinon écrite par le joueur.
    pub fn roleplay(&mut self, b: &mut Brouillon<'u>) -> Result<(), ErreurGuide> {
        let reponse = self.demander("Une femme ou un homme ? (f / h, Entrée pour laisser le hasard) : ")?;
        let initiale: String = reponse.to_lowercase().chars().take(1).collect();
        let sexe = match initiale.as_str() {
            "f" => SEXES[0],
            "h" => SEXES[1],
            _ => self.hasard.choisir(&SEXES).copied().unwrap_or(SEXES[1]),
        };
        let mut propose = match self.serveur {
            Some(serveur) => proposer_personnalite(serveur, b, self.budget, &mut self.hasard, sexe)?,
            None => None,
        };
        loop {
            if let Some(roleplay) = propose.clone() {
                let lignes: Vec<String> = roleplay
                    .iter()
                    .filter(|(k, _)| *k != "sexe")
                    .map(|(k, v)| format!("  {k} : {v}"))
                    .collect();
                self.dire(&format!(
                    "\nPersonnalité proposée ({sexe}) :\n{}",
                    lignes.join("\n")
                ))?;
                let reponse = self
                    .demander("Entrée pour garder, « r » pour une autre, « m » pour l'écrire toi-même : ")?;
                if reponse.is_empty() {
                    b.fixer(Etape::Roleplay(roleplay))?;
                    return Ok(());
                }
                if reponse.to_lowercase() == "r" {
                    propose = match self.serveur {
                        Some(serveur) => {
                            proposer_personnalite(serveur, b, self.budget, &mut self.hasard, sexe)?
                        }
                        None => None,
                    };
                    continue;
                }
            }
            let mut roleplay: IndexMap<String, String> = IndexMap::new();
            for (cle, question) in [
                ("nom", "Son nom"),
                ("motivation", "Ce qu'il cherche"),
                ("lien", "Qui ou quoi compte pour lui"),
                ("defaut", "Son défaut"),
                ("allure", "Son allure (facultatif)"),
            ] {
                let reponse = self.demander(&format!("{question} : "))?;
                roleplay.insert(cle.to_string(), reponse);
            }
            roleplay.insert("sexe".into(), sexe.to_string());
            match b.fixer(Etape::Roleplay(roleplay)) {
                Ok(()) => return Ok(()),
                Err(erreur) => {
                    for e in &erreur.erreurs {
                        self.dire(&format!("  ✗ {e}"))?;
                    }
                    propose = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::console::ConsoleScriptee;
    use crate::creation::tests::personnalite;
    use crate::llm::ServeurScripte;
    use crate::personnage::VETERAN;
    use crate::univers::tests::cyberpunk;

    use Caracteristique as C;

    fn guide<'u, 'c>(univers: &'u Univers, console: &'c mut ConsoleScriptee, graine: i128) -> Guide<'u, 'c> {
        let mut guide = Guide::new(univers, console);
        guide.hasard = Hasard::avec_graine(graine);
        guide
    }

    // --- test_creation.py : le dialogue en texte ---

    #[test]
    fn lire_les_saisies() {
        let neo_tokyo = cyberpunk();
        let lues = lire_caracteristiques("for 50, con 45, dex 60, int 65, vol 40, pré 40").unwrap();
        assert_eq!(lues[&C::Presence], 40);
        let points = lire_points(&neo_tokyo, "Piratage 70, Technologie 5").unwrap();
        assert_eq!(points, IndexMap::from([("Technologie".to_string(), 75)]));
        let e = lire_points(&neo_tokyo, "Jonglage 10").unwrap_err();
        assert!(e.to_string().contains("inconnue"));
        let e = lire_caracteristiques("for").unwrap_err();
        assert!(e.to_string().contains("Nom valeur"));
    }

    #[test]
    fn tout_proposer_puis_valider() {
        let neo_tokyo = cyberpunk();
        let serveur = ServeurScripte::new(vec![personnalite(&[])]);
        let mut console = ConsoleScriptee::new(&["tout", "", ""]); // tout proposer, valider
        let (perso, _depart) = {
            let mut g = guide(&neo_tokyo, &mut console, 7);
            g.serveur = Some(&serveur);
            g.creer().unwrap()
        };
        assert!(perso.nom == "Yuki Sato" && perso.allure.starts_with("Cheveux argentés"));
        assert!(console.texte().contains("\nCompétences :"));
    }

    #[test]
    fn pas_a_pas_avec_une_saisie_fausse_puis_juste() {
        let neo_tokyo = cyberpunk();
        let mut console = ConsoleScriptee::new(&[
            "", // pas à pas
            "Netrunner",
            "for 90, con 10, dex 50, int 50, vol 50, pré 50", // refusé
            "for 35, con 45, dex 60, int 75, vol 50, pré 35",
            "", // points de parcours proposés
            "r",
            "", // points personnels : relancés puis gardés
            "", // équipement
            "f",
            "Yuki",
            "Payer sa dette",
            "Sa mère",
            "Trop curieuse",
            "", // le roleplay, sans LLM
            "", // valider
        ]);
        let (perso, _) = guide(&neo_tokyo, &mut console, 1).creer().unwrap();
        assert!(
            perso.caracteristiques[&C::Intelligence] == 75 && perso.nom == "Yuki" && perso.sexe == "femme"
        );
        assert!(console.dits.iter().any(|ligne| ligne.contains("de 20 à 80")));
        assert!(console.reponses.is_empty());
    }

    #[test]
    fn quitter_la_creation() {
        let neo_tokyo = cyberpunk();
        let mut console = ConsoleScriptee::new(&["q"]);
        assert!(matches!(
            guide(&neo_tokyo, &mut console, 0).creer(),
            Err(ErreurGuide::Abandon)
        ));
        let mut console = ConsoleScriptee::new(&[]); // le joueur arrête la partie
        assert!(matches!(
            guide(&neo_tokyo, &mut console, 0).creer(),
            Err(ErreurGuide::Interrompu(_))
        ));
    }

    // --- test_trame.py : le guide annonce le cran ---

    #[test]
    fn le_guide_annonce_le_cran() {
        let neo_tokyo = cyberpunk();
        let mut console =
            ConsoleScriptee::new(&["tout", "h", "Kenji", "Sa dette", "Son frère", "Têtu", "", ""]);
        let (perso, _) = {
            let mut g = guide(&neo_tokyo, &mut console, 1);
            g.cran = VETERAN.to_string();
            g.creer().unwrap()
        };
        let texte = console.texte();
        assert!(
            perso.cran == VETERAN
                && texte.contains("300 points personnels")
                && texte.contains("En plus (vétéran)")
        );
    }

    #[test]
    fn le_recapitulatif_du_brouillon() {
        let neo_tokyo = cyberpunk();
        let mut b = Brouillon::new(&neo_tokyo);
        crate::creation::proposer_chiffres(&mut b, &mut Hasard::avec_graine(2), Some("Netrunner")).unwrap();
        b.fixer(Etape::Roleplay(crate::creation::tests::roleplay(&[])))
            .unwrap();
        let lignes = resume(&b);
        // les lignes de la 0.3 (l'ordre des compétences à égalité y dépend du hachage de Python)
        assert_eq!(lignes[0], "Parcours : Netrunner");
        assert_eq!(
            lignes[1],
            "Caractéristiques : Force 40, Constitution 40, Dextérité 70, Intelligence 65, Volonté 40, Présence 45"
        );
        assert!(
            lignes[2].starts_with("Compétences : ") && lignes[2].ends_with("Bricolage tech 35, Arnaque 30")
        );
        assert_eq!(
            lignes[3..],
            [
                "Équipement : Pistolet léger, Neuroport, lunettes AR, deck",
                "Nom : Yuki Sato",
                "Motivation : Racheter la dette de sa mère.",
                "Lien : Sa mère, malade.",
                "Défaut : Ne sait pas dire non à un job.",
                "Allure : Cheveux argentés, imper trop grand.",
            ]
        );
    }
}
