//! Les commandes qui démarrent un travail dans la partie : créer un personnage prêt (et, une fois le jeu branché,
//! reprendre ou commencer une campagne, qualifier le MJ). Chacune figure aussi dans build.rs et dans
//! capabilities\principale.json. Le travail tourne dans le fil de la partie ; la page le suit par ses événements.

use std::sync::Arc;

use aria_coeur::fenetre::Etat;
use aria_moteur::bibliotheque::GENRES;
use aria_moteur::creation_texte::ErreurGuide;
use aria_moteur::personnage::{CRANS, DEBUTANT};
use aria_moteur::personnages::{self, ErreurPersonnages};
use tauri::State;

use crate::partie::{Fin, Partie};

/// Ce qu'une erreur de la création devient pour la partie : l'arrêt demandé par le joueur n'en est pas une.
fn fin_de_creation(erreur: ErreurPersonnages) -> Fin {
    match erreur {
        ErreurPersonnages::Guide(ErreurGuide::Interrompu(_)) => Fin::Interrompue,
        autre => Fin::Erreur(autre.to_string()),
    }
}

/// Vérifie le genre et l'expérience demandés ; l'expérience vide vaut « débutant », comme la 0.3.
pub fn verifier_personnage(genre: &str, cran: &str) -> Result<String, String> {
    if !GENRES.contains(&genre) {
        return Err("Ce genre n'existe pas.".to_string());
    }
    let cran = if cran.is_empty() { DEBUTANT } else { cran };
    if !CRANS.iter().any(|c| c.nom == cran) {
        return Err("Cette expérience n'existe pas.".to_string());
    }
    Ok(cran.to_string())
}

/// Crée un personnage prêt pour un genre, dans la page Partie. Sans le MJ pour l'instant : c'est le joueur qui donne
/// le nom et la personnalité.
#[tauri::command]
pub fn nouveau_personnage(
    etat: State<'_, Etat>,
    partie: State<'_, Arc<Partie>>,
    genre: String,
    cran: String,
) -> Result<(), String> {
    let cran = verifier_personnage(&genre, &cran)?;
    let donnees = etat.dossier.racine().to_path_buf();
    let titre = format!("Nouveau personnage ({genre})");
    partie
        .demarrer(
            "personnage",
            &titre,
            None,
            move |console| match personnages::creer(&donnees, &genre, &cran, None, console) {
                Ok(_) => Fin::Terminee,
                Err(erreur) => fin_de_creation(erreur),
            },
        )
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use aria_moteur::console::Interrompu;

    #[test]
    fn le_genre_et_l_experience_sont_verifies() {
        assert_eq!(verifier_personnage("Cyberpunk", "").unwrap(), "débutant");
        assert_eq!(verifier_personnage("Cyberpunk", "vétéran").unwrap(), "vétéran");
        assert!(verifier_personnage("Western spatial", "").is_err());
        assert!(verifier_personnage("Cyberpunk", "légende").is_err());
    }

    #[test]
    fn l_arret_du_joueur_n_est_pas_une_erreur() {
        let fin = fin_de_creation(ErreurPersonnages::Guide(ErreurGuide::Interrompu(Interrompu)));
        assert_eq!(fin, Fin::Interrompue);
        let fin = fin_de_creation(ErreurPersonnages::Guide(ErreurGuide::Abandon));
        assert!(matches!(fin, Fin::Erreur(_)));
    }
}
