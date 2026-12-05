//! Les commandes de la partie en cours : ce que la page lit (état, événements, cartes) et ce qu'elle envoie (la
//! réponse du joueur, l'arrêt). Chacune figure aussi dans build.rs et dans capabilities\principale.json.

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tauri::State;

use crate::partie::{EtatPartie, Lot, Partie};

/// L'attente la plus longue qu'une page peut demander pour de nouveaux événements.
const ATTENTE_MAX: Duration = Duration::from_secs(25);

#[tauri::command]
pub fn etat_partie(partie: State<'_, Arc<Partie>>) -> EtatPartie {
    partie.etat()
}

/// Les événements d'après `apres` ; attend jusqu'à `attente_ms` millisecondes s'il n'y en a pas encore, sur un fil
/// à part pour ne pas figer la fenêtre.
#[tauri::command]
pub async fn evenements_partie(
    partie: State<'_, Arc<Partie>>,
    apres: u64,
    attente_ms: u64,
) -> Result<Lot, String> {
    let partie = Arc::clone(&partie);
    let attente = Duration::from_millis(attente_ms).min(ATTENTE_MAX);
    tauri::async_runtime::spawn_blocking(move || partie.evenements(apres, attente))
        .await
        .map_err(|e| format!("lecture de la partie interrompue : {e}"))
}

/// La plus longue saisie acceptée du joueur, comme la 0.3.
pub const SAISIE_MAX: usize = 2000;

#[tauri::command]
pub fn repondre_partie(partie: State<'_, Arc<Partie>>, texte: String) -> Result<(), String> {
    if texte.chars().count() > SAISIE_MAX {
        return Err("Le texte est trop long (2 000 caractères au plus).".to_string());
    }
    partie.repondre(&texte)
}

#[tauri::command]
pub fn arreter_partie(partie: State<'_, Arc<Partie>>) {
    partie.arreter();
}

#[tauri::command]
pub fn carte_partie(partie: State<'_, Arc<Partie>>) -> Option<Value> {
    partie.carte()
}

#[tauri::command]
pub fn combat_partie(partie: State<'_, Arc<Partie>>) -> Option<Value> {
    partie.combat()
}
