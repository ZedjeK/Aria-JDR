//! La gestion de ce qu'Aria JDR range dans le dossier de données : les campagnes, la corbeille et le MJ retenu sur
//! ce PC. Rien ici ne démarre une partie.
//!
//! Ce que le joueur ou le MJ ont écrit (noms d'univers, de personnages…) ne passe jamais par un chemin : un nom reçu
//! de l'interface n'est utilisé que s'il est dans la liste que le moteur donne, et l'interface l'affiche en texte.

use std::path::{Path, PathBuf};

use aria_moteur::campagne::{self, Campagne, Horodatage};
use aria_moteur::materiel;
use aria_moteur::monde::Monde;
use aria_moteur::optimiseur::CATALOGUE;
use aria_moteur::personnage::Etat;
use aria_moteur::personnages;
use aria_moteur::sauvegarde;
use aria_moteur::trame;
use aria_moteur::univers::charger_univers;
use serde::Serialize;
use serde_json::Value;

use crate::options_creation::identifiant;

/// Le serveur llama et les modèles : le dossier commun des applis Aria (décision 0009) et `Aria-LLM` dans le dossier
/// de l'utilisateur, comme la 0.3. Le serveur se prend d'abord dans le commun ; pour les modèles, voir
/// `dossier_des_modeles`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Emplacements {
    pub moteur: PathBuf,
    pub modeles: PathBuf,
}

fn profil_utilisateur() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// Les nombres d'un nom de version, dans l'ordre : `b12128` donne [12128], `b12128-2` donne [12128, 2]. Un nom sans
/// nombre passe avant tous les autres.
fn numeros(version: &str) -> Vec<u64> {
    version
        .split(|c: char| !c.is_ascii_digit())
        .filter(|n| !n.is_empty())
        .map(|n| n.parse().unwrap_or(u64::MAX))
        .collect()
}

/// La version la plus récente du serveur, rangé dans `moteurs\llama-prism\<version>\` du dossier commun. Les versions
/// se comparent par leurs numéros : en texte, `b9999` passerait après `b12128`.
fn moteur_commun(commun: &Path) -> Option<PathBuf> {
    let dossier = commun.join("moteurs").join("llama-prism");
    std::fs::read_dir(dossier)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| (e.file_name(), e.path().join("llama-server.exe")))
        .filter(|(_, serveur)| serveur.is_file())
        .max_by_key(|(version, _)| (numeros(&version.to_string_lossy()), version.clone()))
        .map(|(_, serveur)| serveur)
}

/// Le serveur à lancer : le plus récent du dossier commun, sinon celui de la 0.3 (`ancien`). Sans serveur nulle part,
/// c'est l'endroit conseillé pour le ranger, que l'interface montre : « <version> » y reste à remplacer.
fn serveur(commun: &Path, ancien: &Path) -> PathBuf {
    let de_la_0_3 = ancien.join("llama-prism").join("llama-server.exe");
    if let Some(recent) = moteur_commun(commun) {
        recent
    } else if de_la_0_3.is_file() {
        de_la_0_3
    } else {
        commun
            .join("moteurs")
            .join("llama-prism")
            .join("<version>")
            .join("llama-server.exe")
    }
}

/// Le dossier des modèles, entre le commun et celui de la 0.3 : d'abord celui qui tient le modèle retenu par le
/// banc, sinon celui qui tient un modèle du catalogue, sinon le commun (sauf si seul l'ancien existe). Un dossier
/// commun rempli par une autre appli Aria, sans aucun modèle du jeu, ne cache donc pas ceux de la 0.3.
fn dossier_des_modeles(commun: &Path, ancien: &Path, retenu: Option<&str>) -> PathBuf {
    let choix = [commun, ancien];
    let tient = |fichier: &str| choix.iter().find(|d| d.join(fichier).is_file());
    retenu
        .filter(|f| !f.is_empty())
        .and_then(tient)
        .or_else(|| {
            CATALOGUE
                .iter()
                .find_map(|m| commun.join(m.fichier).is_file().then_some(&choix[0]))
        })
        .or_else(|| CATALOGUE.iter().find_map(|m| tient(m.fichier)))
        .map_or_else(
            || {
                // Rien de connu : là où ranger un modèle, c'est-à-dire le commun, sauf si seul l'ancien existe.
                if ancien.is_dir() && !commun.is_dir() {
                    ancien
                } else {
                    commun
                }
                .to_path_buf()
            },
            |d| d.to_path_buf(),
        )
}

/// Le fichier du modèle que le banc a retenu, lu dans `profil_mj.json`.
pub fn modele_retenu(donnees: &Path) -> Option<String> {
    let texte = std::fs::read_to_string(donnees.join("profil_mj.json")).ok()?;
    let profil: Value = serde_json::from_str(&texte).ok()?;
    Some(profil.get("fichier")?.as_str()?.to_string())
}

/// Où sont le serveur llama et les modèles sur ce PC. `retenu` est le modèle à garder sous la main pour jouer ; sans
/// lui (pour qualifier), le catalogue décide, dossier commun d'abord.
pub fn emplacements(retenu: Option<&str>) -> Emplacements {
    let profil = profil_utilisateur();
    let commun = profil.join(".Aria");
    let ancien = profil.join("Aria-LLM");
    let moteur = serveur(&commun, &ancien);
    let modeles = dossier_des_modeles(&commun.join("modeles"), &ancien.join("modeles"), retenu);
    Emplacements { moteur, modeles }
}

/// Un modèle que le jeu accepte, et s'il est dans le dossier des modèles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModeleAccepte {
    pub nom: &'static str,
    pub fichier: &'static str,
    pub present: bool,
}

/// Les modèles que le jeu accepte, du meilleur au plus léger, avec ceux qui sont dans `dossier`.
fn modeles_acceptes(dossier: &Path) -> Vec<ModeleAccepte> {
    CATALOGUE
        .iter()
        .map(|m| ModeleAccepte {
            nom: m.nom,
            fichier: m.fichier,
            present: dossier.join(m.fichier).is_file(),
        })
        .collect()
}

/// Ce que l'interface sait du MJ de ce PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EtatMj {
    pub moteur_present: bool,
    pub moteur: String,
    pub dossier_modeles: String,
    pub modeles: Vec<ModeleAccepte>,
    pub qualifie: bool,
    pub modele: String,
    pub fichier: String,
    pub budget_reflexion: i64,
    pub budget_generateur: i64,
}

/// Le profil enregistré par le banc, s'il vaut encore pour ce PC (même carte graphique, modèle toujours là).
pub fn profil_valide(donnees: &Path, modeles: &Path) -> Option<Value> {
    let texte = std::fs::read_to_string(donnees.join("profil_mj.json")).ok()?;
    let profil: Value = serde_json::from_str(&texte).ok()?;
    let empreinte = profil.get("empreinte").and_then(Value::as_str)?;
    let fichier = profil.get("fichier").and_then(Value::as_str).unwrap_or_default();
    if empreinte != materiel::scanner().empreinte() || fichier.is_empty() || !modeles.join(fichier).is_file()
    {
        return None;
    }
    Some(profil)
}

/// Le MJ retenu sur ce PC, s'il vaut encore, et si le serveur llama est là.
pub fn etat_mj(donnees: &Path) -> EtatMj {
    let lieux = emplacements(modele_retenu(donnees).as_deref());
    let mut etat = EtatMj {
        moteur_present: lieux.moteur.is_file(),
        moteur: lieux.moteur.display().to_string(),
        dossier_modeles: lieux.modeles.display().to_string(),
        modeles: modeles_acceptes(&lieux.modeles),
        qualifie: false,
        modele: String::new(),
        fichier: String::new(),
        budget_reflexion: 0,
        budget_generateur: 0,
    };
    let Some(profil) = profil_valide(donnees, &lieux.modeles) else {
        return etat;
    };
    let texte = |cle: &str| {
        profil
            .get(cle)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let Some(reflexion) = profil.get("budget_reflexion").and_then(Value::as_i64) else {
        return etat;
    };
    etat.qualifie = true;
    etat.modele = texte("modele");
    etat.fichier = texte("fichier");
    etat.budget_reflexion = reflexion;
    etat.budget_generateur = profil
        .get("budget_generateur")
        .and_then(Value::as_i64)
        .filter(|b| *b != 0)
        .unwrap_or(reflexion);
    etat
}

/// Le personnage d'une campagne, en deux mots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PersonnageResume {
    pub nom: String,
    pub parcours: String,
}

/// Une campagne en quelques champs : son univers, le ton, le personnage et où il en est.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DescriptionCampagne {
    pub nom: String,
    pub lisible: bool,
    pub erreur: Option<String>,
    pub univers: String,
    pub genre: String,
    pub ton: String,
    pub magie: bool,
    pub personnage: Option<PersonnageResume>,
    /// « en-cours », « terminee », « mort » ou « a-finir ».
    pub etat: String,
    pub etape: String,
}

impl DescriptionCampagne {
    fn illisible(nom: &str, erreur: String) -> Self {
        Self {
            nom: nom.to_string(),
            lisible: false,
            erreur: Some(erreur),
            univers: String::new(),
            genre: String::new(),
            ton: String::new(),
            magie: false,
            personnage: None,
            etat: String::new(),
            etape: String::new(),
        }
    }
}

/// Décrit une campagne. Une campagne abîmée ne doit pas empêcher de voir les autres : elle est signalée illisible.
pub fn decrire_campagne(donnees: &Path, nom: &str) -> DescriptionCampagne {
    let c = Campagne::nommee(donnees, nom);
    if c.sauvegarde().is_file() {
        let partie = match sauvegarde::charger(&c.sauvegarde()) {
            Ok(p) => p,
            Err(e) => return DescriptionCampagne::illisible(nom, e.to_string()),
        };
        let monde = partie
            .monde
            .as_ref()
            .and_then(|m| Monde::depuis_json(&Value::Object(m.clone())).ok());
        let laissee = monde.as_ref().and_then(trame::trame_de);
        let fin = laissee
            .as_ref()
            .and_then(|t| t.fin.as_ref())
            .and_then(|f| f.nom.clone());
        // Un point de destin peut encore sauver un mort : la partie continue (`Jeu::mort`)
        let perdu = partie.personnage.etat == Etat::Mort && partie.personnage.points_destin == 0;
        let (etat, etape) = if perdu {
            ("mort".to_string(), "mort".to_string())
        } else if trame::arretee(laissee.as_ref()) {
            let etape = fin.map_or_else(|| "terminée".to_string(), |f| format!("terminée ({f})"));
            ("terminee".to_string(), etape)
        } else {
            ("en-cours".to_string(), partie.moment.to_string())
        };
        return DescriptionCampagne {
            nom: nom.to_string(),
            lisible: true,
            erreur: None,
            univers: partie.univers.nom.clone(),
            genre: partie.univers.genre.clone(),
            ton: partie.univers.curseur.valeur().to_string(),
            magie: partie.univers.magie_active,
            personnage: Some(PersonnageResume {
                nom: partie.personnage.nom.clone(),
                parcours: partie.personnage.parcours.clone(),
            }),
            etat,
            etape,
        };
    }
    match charger_univers(&c.univers(), false) {
        Ok(u) => DescriptionCampagne {
            nom: nom.to_string(),
            lisible: true,
            erreur: None,
            univers: u.nom.clone(),
            genre: u.genre.clone(),
            ton: u.curseur.valeur().to_string(),
            magie: u.magie_active,
            personnage: None,
            etat: "a-finir".to_string(),
            etape: "création du personnage à finir".to_string(),
        },
        Err(e) => DescriptionCampagne::illisible(nom, e.to_string()),
    }
}

/// Toutes les campagnes, décrites.
pub fn lister_campagnes(donnees: &Path) -> Result<Vec<DescriptionCampagne>, String> {
    let noms = campagne::noms(donnees).map_err(|e| format!("liste des campagnes illisible : {e}"))?;
    Ok(noms.iter().map(|n| decrire_campagne(donnees, n)).collect())
}

/// Une campagne de la corbeille.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Jetee {
    pub id: String,
    pub nom: String,
    pub date: String,
}

/// « nom_20261115-134500 » : la date lisible, ou rien si le nom n'a pas cette forme.
pub fn date_de_la_corbeille(jetee: &str) -> String {
    let horodatage = jetee.rsplit('_').next().unwrap_or_default();
    let Some((jour, heure)) = horodatage.split_once('-') else {
        return String::new();
    };
    let morceau = |t: &str, a: usize, b: usize| t.get(a..b).map(str::to_string);
    match (
        morceau(jour, 0, 4),
        morceau(jour, 4, 6),
        jour.get(6..).map(str::to_string),
        morceau(heure, 0, 2),
        morceau(heure, 2, 4),
    ) {
        (Some(a), Some(m), Some(j), Some(h), Some(mi)) => format!("{a}-{m}-{j} {h}:{mi}"),
        _ => String::new(),
    }
}

pub fn lister_corbeille(donnees: &Path) -> Result<Vec<Jetee>, String> {
    let jetees = campagne::jetees(donnees).map_err(|e| format!("corbeille illisible : {e}"))?;
    Ok(jetees
        .into_iter()
        .map(|j| Jetee {
            nom: j.rsplit_once('_').map_or(j.as_str(), |(n, _)| n).to_string(),
            date: date_de_la_corbeille(&j),
            id: j,
        })
        .collect())
}

/// L'heure locale de ce PC, pour dater la corbeille comme la 0.3.
pub fn heure_locale() -> Horodatage {
    let maintenant = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    Horodatage::depuis_unix(maintenant.unix_timestamp() + i64::from(maintenant.offset().whole_seconds()))
}

/// Met une campagne à la corbeille, sans l'effacer. Refusé pour une campagne inconnue ou en cours de partie.
pub fn jeter_campagne(donnees: &Path, nom: &str, en_cours: Option<&str>) -> Result<(), String> {
    let noms = campagne::noms(donnees).map_err(|e| e.to_string())?;
    if !noms.iter().any(|n| n == nom) {
        return Err("Cette campagne n'existe pas.".to_string());
    }
    if en_cours == Some(nom) {
        return Err("On joue cette campagne en ce moment : termine la partie d'abord.".to_string());
    }
    campagne::supprimer(donnees, nom, heure_locale())
        .map(|_| ())
        .map_err(|e| format!("mise à la corbeille impossible : {e}"))
}

/// Restaure une campagne de la corbeille ; refusé si une campagne du même nom existe déjà, ou se crée en ce moment.
pub fn restaurer_campagne(donnees: &Path, jetee: &str, en_cours: Option<&str>) -> Result<String, String> {
    let jetees = campagne::jetees(donnees).map_err(|e| e.to_string())?;
    if !jetees.iter().any(|j| j == jetee) {
        return Err("Cette campagne n'est pas dans la corbeille.".to_string());
    }
    if en_cours.is_some() && en_cours == jetee.rsplit_once('_').map(|(nom, _)| nom) {
        return Err("Une campagne du même nom est en cours : termine la partie d'abord.".to_string());
    }
    campagne::restaurer(donnees, jetee)
        .map_err(|e| format!("restauration impossible : {e}"))?
        .ok_or_else(|| "Une campagne du même nom existe déjà : supprime-la d'abord.".to_string())
}

/// Vide la corbeille, définitivement : il faut le confirmer.
pub fn vider_corbeille(donnees: &Path, confirme: bool) -> Result<usize, String> {
    if !confirme {
        return Err("Vider la corbeille est définitif : il faut le confirmer.".to_string());
    }
    campagne::vider_corbeille(donnees).map_err(|e| format!("corbeille impossible à vider : {e}"))
}

/// Un personnage prêt, pour la page Personnages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DescriptionPersonnage {
    /// Le nom de son fichier, « livre » pour celui qui vient avec le jeu.
    pub id: String,
    pub nom: String,
    pub genre: String,
    pub parcours: String,
    pub cran: String,
    /// Livré avec le jeu : il ne se supprime pas.
    pub livre: bool,
}

/// Les personnages prêts, celui du jeu d'abord.
pub fn lister_personnages(donnees: &Path) -> Vec<DescriptionPersonnage> {
    personnages::lister(donnees, None)
        .iter()
        .map(|p| DescriptionPersonnage {
            id: identifiant(p),
            nom: p.nom(),
            genre: p.genre.clone(),
            parcours: p.parcours.clone(),
            cran: p.cran(),
            livre: p.fichier.is_none(),
        })
        .collect()
}

/// Supprime un personnage prêt, désigné par son identifiant (jamais par un chemin) ; rend son nom.
pub fn supprimer_personnage(donnees: &Path, id: &str) -> Result<String, String> {
    let pret = personnages::lister(donnees, None)
        .into_iter()
        .find(|p| identifiant(p) == id)
        .ok_or_else(|| "Ce personnage n'existe pas.".to_string())?;
    if pret.fichier.is_none() {
        return Err(format!(
            "{} est livré avec le jeu : il ne se supprime pas.",
            pret.nom()
        ));
    }
    personnages::supprimer(&pret).map_err(|e| format!("suppression impossible : {e}"))?;
    Ok(pret.nom())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dossier(PathBuf);

    impl Dossier {
        fn nouveau(nom: &str) -> Self {
            let d = std::env::temp_dir().join(format!("aria-appli-{nom}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Self(d)
        }
    }

    impl Drop for Dossier {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn le_dossier_des_modeles_suit_le_modele_retenu_puis_le_catalogue() {
        let d = Dossier::nouveau("modeles");
        let (commun, ancien) = (d.0.join("commun"), d.0.join("ancien"));
        std::fs::create_dir_all(commun.join("unsloth")).unwrap();
        std::fs::create_dir_all(&ancien).unwrap();
        // Rien de connu nulle part : le dossier commun, où ranger un modèle.
        assert_eq!(dossier_des_modeles(&commun, &ancien, None), commun);
        // Un modèle du catalogue seulement dans l'ancien dossier : le commun, sans lui, ne le cache pas.
        let connu = aria_moteur::optimiseur::CATALOGUE[0].fichier;
        std::fs::write(ancien.join(connu), b"x").unwrap();
        assert_eq!(dossier_des_modeles(&commun, &ancien, None), ancien);
        // Le modèle retenu l'emporte sur le catalogue.
        std::fs::write(commun.join("retenu.gguf"), b"x").unwrap();
        assert_eq!(dossier_des_modeles(&commun, &ancien, Some("retenu.gguf")), commun);
        // Un modèle du catalogue dans les deux : le commun.
        std::fs::write(commun.join(connu), b"x").unwrap();
        assert_eq!(dossier_des_modeles(&commun, &ancien, None), commun);
    }

    #[test]
    fn le_serveur_le_plus_recent_se_choisit_par_son_numero() {
        let d = Dossier::nouveau("serveur");
        let poser = |version: &str| {
            let dossier = d.0.join("moteurs").join("llama-prism").join(version);
            std::fs::create_dir_all(&dossier).unwrap();
            std::fs::write(dossier.join("llama-server.exe"), b"x").unwrap();
            dossier.join("llama-server.exe")
        };
        assert_eq!(moteur_commun(&d.0), None);
        let ancien = poser("b9999");
        assert_eq!(moteur_commun(&d.0), Some(ancien));
        let recent = poser("b12128");
        assert_eq!(moteur_commun(&d.0), Some(recent.clone()));
        // Un dossier sans numéro ne passe devant aucune version.
        poser("essai");
        assert_eq!(moteur_commun(&d.0), Some(recent.clone()));
        // Un dossier sans serveur (installation interrompue) ne compte pas.
        std::fs::create_dir_all(d.0.join("moteurs").join("llama-prism").join("b13000")).unwrap();
        assert_eq!(moteur_commun(&d.0), Some(recent));
        // Une construction de la même version, numérotée à la suite.
        let suite = poser("b12128-2");
        assert_eq!(moteur_commun(&d.0), Some(suite));
    }

    #[test]
    fn sans_dossier_commun_les_modeles_restent_ceux_de_la_0_3() {
        let d = Dossier::nouveau("sans-commun");
        let (commun, ancien) = (d.0.join("commun"), d.0.join("ancien"));
        // Aucun des deux n'existe : le commun, où ranger un modèle.
        assert_eq!(dossier_des_modeles(&commun, &ancien, None), commun);
        std::fs::create_dir_all(&ancien).unwrap();
        assert_eq!(dossier_des_modeles(&commun, &ancien, None), ancien);
    }

    #[test]
    fn sans_serveur_l_endroit_conseille_est_le_dossier_commun() {
        let d = Dossier::nouveau("serveur-absent");
        let (commun, ancien) = (d.0.join(".Aria"), d.0.join("Aria-LLM"));
        let conseille = serveur(&commun, &ancien);
        assert!(conseille.starts_with(&commun) && !conseille.is_file());
        // Celui de la 0.3 sert tant que le commun n'en a pas.
        let de_la_0_3 = ancien.join("llama-prism").join("llama-server.exe");
        std::fs::create_dir_all(de_la_0_3.parent().unwrap()).unwrap();
        std::fs::write(&de_la_0_3, b"x").unwrap();
        assert_eq!(serveur(&commun, &ancien), de_la_0_3);
        let recent = commun.join("moteurs").join("llama-prism").join("b12128");
        std::fs::create_dir_all(&recent).unwrap();
        std::fs::write(recent.join("llama-server.exe"), b"x").unwrap();
        assert_eq!(serveur(&commun, &ancien), recent.join("llama-server.exe"));
    }

    #[test]
    fn les_modeles_acceptes_disent_lesquels_sont_la() {
        let d = Dossier::nouveau("modeles-acceptes");
        assert!(modeles_acceptes(&d.0.join("absent")).iter().all(|m| !m.present));
        std::fs::write(d.0.join(CATALOGUE[0].fichier), b"x").unwrap();
        std::fs::write(d.0.join("inconnu.gguf"), b"x").unwrap();
        let liste = modeles_acceptes(&d.0);
        assert_eq!(liste.len(), CATALOGUE.len());
        assert!(liste[0].present && liste[1..].iter().all(|m| !m.present));
    }

    #[test]
    fn un_mort_qui_a_un_point_de_destin_se_reprend() {
        use aria_moteur::personnage::DEBUTANT;
        use aria_moteur::sauvegarde::Partie;
        use aria_moteur::univers::univers_etalon;
        let d = Dossier::nouveau("destin");
        let univers = univers_etalon("cyberpunk.json", false).unwrap();
        let mut kaito = univers
            .creer_personnage("Netrunner", &[], DEBUTANT, &aria_moteur::demo::fiche_kaito())
            .unwrap();
        kaito.etat = Etat::Mort;
        let c = Campagne::nommee(&d.0, "neo-tokyo");
        for (points, etat) in [(1, "en-cours"), (0, "mort")] {
            kaito.points_destin = points;
            sauvegarde::sauvegarder(&Partie::nouvelle(kaito.clone(), univers.clone()), &c.sauvegarde())
                .unwrap();
            assert_eq!(decrire_campagne(&d.0, "neo-tokyo").etat, etat);
        }
    }

    #[test]
    fn restaurer_ne_touche_pas_a_une_campagne_qui_se_cree() {
        let d = Dossier::nouveau("restaurer");
        let jetee = "osaka_20261225-101500";
        std::fs::create_dir_all(campagne::corbeille(&d.0).join(jetee)).unwrap();
        std::fs::write(campagne::corbeille(&d.0).join(jetee).join("univers.json"), "{}").unwrap();
        let place = campagne::racine(&d.0).join("osaka");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(place.join("campagne.json"), "{}").unwrap();
        assert!(
            restaurer_campagne(&d.0, jetee, Some("osaka"))
                .unwrap_err()
                .contains("en cours")
        );
        // Abandonnée, elle laisse la place
        assert_eq!(restaurer_campagne(&d.0, jetee, None).unwrap(), "osaka");
        assert!(place.join("univers.json").is_file() && !place.join("campagne.json").exists());
    }

    #[test]
    fn le_personnage_du_jeu_se_liste_mais_ne_se_supprime_pas() {
        let d = Dossier::nouveau("personnages");
        let liste = lister_personnages(&d.0);
        let livre = liste.iter().find(|p| p.livre).unwrap();
        assert_eq!(livre.id, "livre");
        assert_eq!(livre.genre, "Cyberpunk");
        assert!(
            supprimer_personnage(&d.0, "livre")
                .unwrap_err()
                .contains("livré avec le jeu")
        );
        assert_eq!(
            supprimer_personnage(&d.0, r"..\x.json").unwrap_err(),
            "Ce personnage n'existe pas."
        );
    }

    #[test]
    fn la_date_de_la_corbeille_se_lit_dans_son_nom() {
        assert_eq!(date_de_la_corbeille("osaka_20261115-134500"), "2026-11-15 13:45");
        assert_eq!(date_de_la_corbeille("sans-date"), "");
    }

    #[test]
    fn une_campagne_abimee_n_empeche_pas_de_voir_les_autres() {
        let d = Dossier::nouveau("abimee");
        let dossier = campagne::racine(&d.0).join("abimee");
        std::fs::create_dir_all(&dossier).unwrap();
        std::fs::write(dossier.join("sauvegarde.json"), "pas du JSON").unwrap();
        let liste = lister_campagnes(&d.0).unwrap();
        assert_eq!(liste.len(), 1);
        assert!(!liste[0].lisible && liste[0].erreur.is_some());
    }

    #[test]
    fn la_corbeille_garde_restaure_et_se_vide_sur_confirmation() {
        let d = Dossier::nouveau("corbeille");
        let osaka = campagne::racine(&d.0).join("osaka");
        std::fs::create_dir_all(&osaka).unwrap();
        std::fs::write(osaka.join("univers.json"), "{}").unwrap();
        assert!(jeter_campagne(&d.0, "osaka", Some("osaka")).is_err());
        assert!(jeter_campagne(&d.0, "inconnue", None).is_err());
        jeter_campagne(&d.0, "osaka", None).unwrap();
        let jetees = lister_corbeille(&d.0).unwrap();
        assert_eq!(jetees.len(), 1);
        assert_eq!(jetees[0].nom, "osaka");
        assert_eq!(restaurer_campagne(&d.0, &jetees[0].id, None).unwrap(), "osaka");
        jeter_campagne(&d.0, "osaka", None).unwrap();
        assert!(vider_corbeille(&d.0, false).is_err());
        assert_eq!(vider_corbeille(&d.0, true).unwrap(), 1);
    }
}
