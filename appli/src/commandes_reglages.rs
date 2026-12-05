//! Les commandes des réglages du jeu. Chacune figure aussi dans build.rs et dans capabilities\principale.json.

use aria_coeur::fenetre::Etat;
use aria_coeur::journal;
use tauri::State;

use crate::reglages_jeu::{self, ReglagesJeu};

#[tauri::command]
pub fn lire_reglages_jeu(etat: State<'_, Etat>) -> ReglagesJeu {
    reglages_jeu::lire(&etat.dossier)
}

#[tauri::command]
pub fn enregistrer_reglages_jeu(etat: State<'_, Etat>, reglages: ReglagesJeu) -> Result<ReglagesJeu, String> {
    let enregistres = reglages_jeu::enregistrer(&etat.dossier, &reglages)?;
    journal::consigner(&etat.dossier, "reglages", "Réglages du jeu enregistrés.");
    Ok(enregistres)
}
