//! Les réglages propres au jeu, rangés sous la clé `appli` des réglages du socle (`reglages.json`) : le combat à
//! pied (quand le MJ raconte, les PV des ennemis, le choix de sa défense, les ennemis choisis par le LLM) et
//! l'habillage des cartes. La 0.3 les rangeait à la racine du même fichier : ils sont repris de là s'il le faut.

use aria_coeur::donnees::Dossier;
use aria_coeur::reglages::Reglages;
use aria_moteur::habillages::HABILLAGES;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Quand le MJ raconte un combat : à chaque round, à la fin seulement, jamais.
pub const RECITS: [&str; 3] = ["round", "fin", "aucun"];

/// Les clés que la 0.3 gardait à la racine de `reglages.json`.
const CLES_DE_LA_0_3: [&str; 2] = ["combat", "cartes"];

fn round() -> String {
    "round".to_string()
}

fn genre() -> String {
    "genre".to_string()
}

/// Les réglages du combat à pied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReglagesCombat {
    pub recit: String,
    pub pv_exacts: bool,
    pub choisir_sa_defense: bool,
    /// Le LLM choisit les actions des PNJ, un plan par round : plus lent, éteint par défaut.
    pub pnj_par_le_llm: bool,
}

impl Default for ReglagesCombat {
    fn default() -> Self {
        Self {
            recit: round(),
            pv_exacts: false,
            choisir_sa_defense: false,
            pnj_par_le_llm: false,
        }
    }
}

/// L'habillage des cartes : « genre » (celui du genre de la campagne) ou l'un des habillages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReglagesCartes {
    pub habillage: String,
}

impl Default for ReglagesCartes {
    fn default() -> Self {
        Self { habillage: genre() }
    }
}

/// Les réglages du jeu.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReglagesJeu {
    pub combat: ReglagesCombat,
    pub cartes: ReglagesCartes,
}

impl ReglagesJeu {
    /// Les valeurs hors liste reprennent leur valeur par défaut.
    #[must_use]
    pub fn assaini(mut self) -> Self {
        if !RECITS.contains(&self.combat.recit.as_str()) {
            self.combat.recit = round();
        }
        let habillage = self.cartes.habillage.as_str();
        if habillage != "genre" && !HABILLAGES.iter().any(|(cle, _)| *cle == habillage) {
            self.cartes.habillage = genre();
        }
        self
    }

    /// Lit les réglages du jeu ; un fichier de la 0.3 (clés `combat` et `cartes` à la racine) est repris.
    pub fn depuis_fichier(texte_du_fichier: Option<&str>, reglages: &Reglages) -> Self {
        if !reglages.appli.is_empty() {
            return reglages.de_l_appli::<ReglagesJeu>().assaini();
        }
        let ancien: Option<Value> = texte_du_fichier.and_then(|t| serde_json::from_str(t).ok());
        let Some(Value::Object(ancien)) = ancien else {
            return Self::default();
        };
        let mut repris = serde_json::Map::new();
        for cle in CLES_DE_LA_0_3 {
            if let Some(v @ Value::Object(_)) = ancien.get(cle) {
                repris.insert(cle.to_string(), v.clone());
            }
        }
        serde_json::from_value::<ReglagesJeu>(Value::Object(repris))
            .unwrap_or_default()
            .assaini()
    }
}

/// Les réglages du jeu de ce dossier de données.
pub fn lire(dossier: &Dossier) -> ReglagesJeu {
    let texte = std::fs::read_to_string(dossier.racine().join("reglages.json")).ok();
    ReglagesJeu::depuis_fichier(texte.as_deref(), &Reglages::charger(dossier))
}

/// Range sous la clé `appli` les réglages que la 0.3 gardait à la racine de `reglages.json`. À jouer avant la première
/// écriture du socle : il réécrit le fichier sans les clés qu'il ne connaît pas, et les réglages du joueur partiraient
/// avec. Sans réglage de la 0.3, ou une fois la reprise faite, le fichier n'est pas touché.
pub fn reprendre_de_la_0_3(dossier: &Dossier) -> Result<(), String> {
    let Ok(texte) = std::fs::read_to_string(dossier.racine().join("reglages.json")) else {
        return Ok(());
    };
    let de_la_0_3 = serde_json::from_str::<Value>(&texte).is_ok_and(|v| {
        CLES_DE_LA_0_3
            .iter()
            .any(|cle| v.get(cle).is_some_and(Value::is_object))
    });
    if !de_la_0_3 || !Reglages::charger(dossier).appli.is_empty() {
        return Ok(());
    }
    enregistrer(dossier, &lire(dossier)).map(|_| ())
}

/// Enregistre les réglages du jeu, sans toucher à ceux du socle.
pub fn enregistrer(dossier: &Dossier, jeu: &ReglagesJeu) -> Result<ReglagesJeu, String> {
    let propres = jeu.clone().assaini();
    let mut reglages = Reglages::charger(dossier);
    reglages.regler_l_appli(&propres)?;
    reglages
        .enregistrer(dossier)
        .map_err(|e| format!("réglages impossibles à enregistrer : {e}"))?;
    Ok(propres)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_fichier_de_la_0_3_est_repris() {
        let texte = r#"{"fond": {"actif": true}, "combat": {"recit": "fin", "pvExacts": true}, "cartes": {"habillage": "rouille"}}"#;
        let r = ReglagesJeu::depuis_fichier(Some(texte), &Reglages::depuis_json(texte));
        assert_eq!(r.combat.recit, "fin");
        assert!(r.combat.pv_exacts && !r.combat.choisir_sa_defense);
        assert_eq!(r.cartes.habillage, "rouille");
    }

    /// Un dossier de données jetable, avec ce `reglages.json`.
    struct Donnees(Dossier);

    impl Donnees {
        fn avec(nom: &str, reglages: &str) -> Self {
            let d = std::env::temp_dir().join(format!("aria-reglages-{nom}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("reglages.json"), reglages).unwrap();
            Self(Dossier::a(d))
        }

        fn fichier(&self) -> String {
            std::fs::read_to_string(self.0.racine().join("reglages.json")).unwrap()
        }
    }

    impl Drop for Donnees {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.0.racine());
        }
    }

    const DE_LA_0_3: &str = r#"{"fond": {"actif": false, "vitesse": "lente", "minimum": 2, "maximum": 5}, "combat": {"recit": "fin", "pvExacts": true}, "cartes": {"habillage": "rouille"}, "proposerInstallation": true, "chercherMisesAJour": false}"#;

    #[test]
    fn les_reglages_de_la_0_3_survivent_a_l_assistant_du_premier_lancement() {
        let d = Donnees::avec("assistant", DE_LA_0_3);
        reprendre_de_la_0_3(&d.0).unwrap();
        // Ce que fait le socle quand l'assistant se ferme : il réécrit le fichier, sans les clés de la 0.3.
        let mut socle = Reglages::charger(&d.0);
        socle.assistant_vu = true;
        socle.enregistrer(&d.0).unwrap();
        let jeu = lire(&d.0);
        assert_eq!(jeu.combat.recit, "fin");
        assert!(jeu.combat.pv_exacts);
        assert_eq!(jeu.cartes.habillage, "rouille");
        // Ceux du socle restent ceux de la 0.3.
        let socle = Reglages::charger(&d.0);
        assert!(!socle.fond.actif && !socle.chercher_mises_a_jour && socle.assistant_vu);
    }

    #[test]
    fn la_reprise_garde_une_copie_et_ne_se_joue_qu_une_fois() {
        // Une valeur illisible reprend sa valeur par défaut, sans empêcher le lancement.
        let ancien = r#"{"combat": {"recit": 42, "pvExacts": true}, "cartes": []}"#;
        let d = Donnees::avec("copie", ancien);
        reprendre_de_la_0_3(&d.0).unwrap();
        assert!(RECITS.contains(&lire(&d.0).combat.recit.as_str()));
        let copies: Vec<_> = std::fs::read_dir(d.0.racine().join("sauvegardes"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().ends_with("_reglages.json"))
            .map(|p| std::fs::read_to_string(p).unwrap())
            .collect();
        assert_eq!(copies, [ancien]);
        let repris = d.fichier();
        reprendre_de_la_0_3(&d.0).unwrap();
        assert_eq!(d.fichier(), repris);
    }

    #[test]
    fn la_reprise_ne_touche_que_les_reglages_de_la_0_3() {
        for (nom, texte) in [
            ("vide", "{}"),
            ("abime", "pas du JSON"),
            (
                "deja",
                r#"{"format": 1, "appli": {"combat": {"recit": "aucun"}}, "combat": {"recit": "fin"}}"#,
            ),
        ] {
            let d = Donnees::avec(nom, texte);
            reprendre_de_la_0_3(&d.0).unwrap();
            assert_eq!(d.fichier(), texte, "{nom}");
        }
        // Sans fichier : une première installation, rien à reprendre ni à créer.
        let d = Donnees::avec("absent", "{}");
        std::fs::remove_file(d.0.racine().join("reglages.json")).unwrap();
        reprendre_de_la_0_3(&d.0).unwrap();
        assert!(!d.0.racine().join("reglages.json").exists());
    }

    #[test]
    fn les_valeurs_hors_liste_reprennent_leur_valeur_par_defaut() {
        let mut r = ReglagesJeu::default();
        r.combat.recit = "toujours".into();
        r.cartes.habillage = "pastel".into();
        let r = r.assaini();
        assert_eq!(
            (r.combat.recit.as_str(), r.cartes.habillage.as_str()),
            ("round", "genre")
        );
        assert_eq!(
            ReglagesJeu::depuis_fichier(None, &Reglages::depuis_json("{}")),
            ReglagesJeu::default()
        );
    }
}
