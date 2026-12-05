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
        for cle in ["combat", "cartes"] {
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
