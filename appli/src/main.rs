//! Aria JDR : l'exe Windows. Le socle (crate aria-coeur, fonction `fenetre`) prépare le dossier de données,
//! propose l'installation, ouvre la fenêtre Tauri et tient tout le contrat ; l'appli lui donne son identité et ses
//! propres commandes, listées dans build.rs.

// Pas de console derrière la fenêtre, sauf en débogage.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod attache;
mod commandes_demarrage;
mod commandes_gestion;
mod commandes_partie;
mod commandes_reglages;
mod gestion;
mod options_creation;
mod partie;
mod reglages_jeu;

use std::sync::Arc;

use aria_coeur::donnees::Dossier;
use aria_coeur::fenetre::{self, Appli};
use aria_coeur::identite::Identite;
use aria_coeur::journal;
use tauri::Manager;

/// La promesse de l'appli, en une phrase.
// Laissée sur une ligne quelle que soit sa longueur : init.ps1 y écrit une promesse de 200 caractères au plus, et
// rustfmt couperait la ligne au-delà de la largeur fixée par rustfmt.toml (issue #57).
#[rustfmt::skip]
const PROMESSE: &str = "Un jeu de rôle solo : un LLM local raconte, le code arbitre les règles.";

/// Ce que l'appli dit d'elle-même, rempli par init.ps1.
const IDENTITE: Identite = Identite {
    nom: "JDR",
    promesse: PROMESSE,
    // La version de `[workspace.package]` dans Cargo.toml : celle de l'appli, pas celle du socle.
    version: env!("CARGO_PKG_VERSION"),
    en_fond: false,
};

/// Note au journal de l'appli ce que fait la partie (le dossier de données est connu une fois l'appli lancée).
fn noter(genre: &str, bilan: &str) {
    if let Ok(dossier) = Dossier::du_profil() {
        journal::consigner(&dossier, genre, bilan);
    }
}

/// Ce que la partie a pour se sauvegarder quand le jeu se ferme : le socle en donne quatre secondes en tout.
const DELAI_DE_FERMETURE: std::time::Duration = std::time::Duration::from_secs(3);

/// Chaque serveur du MJ que le jeu lance s'arrête avec lui, même s'il plante.
fn attacher_le_serveur(processus: &std::process::Child) {
    if let Err(erreur) = attache::au_jeu(processus) {
        noter("mj", &format!("Serveur du MJ pas attaché au jeu : {erreur}"));
    }
}

fn main() {
    aria_moteur::llm::a_chaque_serveur(attacher_le_serveur);
    fenetre::lancer(
        IDENTITE,
        Appli::new(
            tauri::generate_context!(),
            tauri::generate_handler![
                commandes_partie::etat_partie,
                commandes_partie::evenements_partie,
                commandes_partie::repondre_partie,
                commandes_partie::arreter_partie,
                commandes_partie::carte_partie,
                commandes_partie::combat_partie,
                commandes_demarrage::nouveau_personnage,
                commandes_demarrage::nouvelle_campagne,
                commandes_demarrage::reprendre_campagne,
                commandes_demarrage::qualifier_mj,
                commandes_demarrage::jouer_demo,
                commandes_gestion::etat_mj,
                commandes_gestion::lister_campagnes,
                commandes_gestion::jeter_campagne,
                commandes_gestion::lister_corbeille,
                commandes_gestion::restaurer_campagne,
                commandes_gestion::vider_corbeille,
                commandes_gestion::ouvrir_donnees,
                commandes_gestion::options_creation,
                commandes_gestion::lister_personnages,
                commandes_gestion::supprimer_personnage,
                commandes_reglages::lire_reglages_jeu,
                commandes_reglages::enregistrer_reglages_jeu,
            ],
        )
        .avant_ecriture(reglages_jeu::reprendre_de_la_0_3)
        .contenu_des_donnees(&["campagnes", "personnages"])
        .preparer(|constructeur| constructeur.manage(partie::Partie::new(Arc::new(noter))))
        .empecher_mise_a_jour(|app| {
            app.try_state::<Arc<partie::Partie>>()
                .and_then(|partie| partie.raison_d_attendre())
        })
        .avant_de_quitter(|app| {
            if let Some(partie) = app.try_state::<Arc<partie::Partie>>() {
                partie.fermer(DELAI_DE_FERMETURE);
            }
        }),
    );
}
