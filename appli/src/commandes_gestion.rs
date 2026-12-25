//! Les commandes de la gestion : campagnes, corbeille et MJ de ce PC. Chacune figure aussi dans build.rs et dans
//! capabilities\principale.json. Les lectures qui touchent au disque ou au matériel tournent sur un fil à part.

use std::sync::Arc;

use aria_coeur::fenetre::Etat;
use aria_coeur::journal;
use tauri::State;

use crate::gestion::{self, DescriptionCampagne, DescriptionPersonnage, EtatMj, Jetee};
use crate::options_creation::{self, OptionsCreation};
use crate::partie::Partie;

#[tauri::command]
pub async fn etat_mj(etat: State<'_, Etat>) -> Result<EtatMj, String> {
    let donnees = etat.dossier.racine().to_path_buf();
    tauri::async_runtime::spawn_blocking(move || gestion::etat_mj(&donnees))
        .await
        .map_err(|e| format!("lecture du MJ interrompue : {e}"))
}

#[tauri::command]
pub async fn lister_campagnes(etat: State<'_, Etat>) -> Result<Vec<DescriptionCampagne>, String> {
    let donnees = etat.dossier.racine().to_path_buf();
    tauri::async_runtime::spawn_blocking(move || gestion::lister_campagnes(&donnees))
        .await
        .map_err(|e| format!("lecture des campagnes interrompue : {e}"))?
}

#[tauri::command]
pub fn jeter_campagne(
    etat: State<'_, Etat>,
    partie: State<'_, Arc<Partie>>,
    nom: String,
) -> Result<(), String> {
    let en_cours = partie.campagne_ouverte();
    gestion::jeter_campagne(etat.dossier.racine(), &nom, en_cours.as_deref())?;
    journal::consigner(
        &etat.dossier,
        "campagne",
        &format!("Campagne « {nom} » mise à la corbeille."),
    );
    Ok(())
}

#[tauri::command]
pub fn lister_corbeille(etat: State<'_, Etat>) -> Result<Vec<Jetee>, String> {
    gestion::lister_corbeille(etat.dossier.racine())
}

#[tauri::command]
pub fn restaurer_campagne(
    etat: State<'_, Etat>,
    partie: State<'_, Arc<Partie>>,
    id: String,
) -> Result<String, String> {
    let en_cours = partie.campagne_ouverte();
    let nom = gestion::restaurer_campagne(etat.dossier.racine(), &id, en_cours.as_deref())?;
    journal::consigner(
        &etat.dossier,
        "campagne",
        &format!("Campagne « {nom} » restaurée."),
    );
    Ok(nom)
}

#[tauri::command]
pub fn vider_corbeille(etat: State<'_, Etat>, confirme: bool) -> Result<usize, String> {
    let nombre = gestion::vider_corbeille(etat.dossier.racine(), confirme)?;
    journal::consigner(
        &etat.dossier,
        "campagne",
        &format!("Corbeille vidée : {nombre} campagne(s) effacée(s)."),
    );
    Ok(nombre)
}

/// Les choix des formulaires de création : genres, tons, types de campagne, expériences, personnages prêts.
#[tauri::command]
pub async fn options_creation(etat: State<'_, Etat>) -> Result<OptionsCreation, String> {
    let donnees = etat.dossier.racine().to_path_buf();
    tauri::async_runtime::spawn_blocking(move || options_creation::options(&donnees))
        .await
        .map_err(|e| format!("lecture des choix interrompue : {e}"))?
}

#[tauri::command]
pub fn lister_personnages(etat: State<'_, Etat>) -> Vec<DescriptionPersonnage> {
    gestion::lister_personnages(etat.dossier.racine())
}

#[tauri::command]
pub fn supprimer_personnage(etat: State<'_, Etat>, id: String) -> Result<String, String> {
    let nom = gestion::supprimer_personnage(etat.dossier.racine(), &id)?;
    journal::consigner(
        &etat.dossier,
        "personnage",
        &format!("Personnage « {nom} » supprimé."),
    );
    Ok(nom)
}
