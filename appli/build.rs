// Prépare la compilation Tauri : icône et version dans l'exe, et une autorisation par commande. Une commande absente
// de ces listes n'est pas appelable depuis l'interface, même si le code Rust l'expose.
//
// Les commandes du socle viennent du socle lui-même (DEP_ARIA_COEUR_COMMANDES, publiée par son build.rs) : l'appli
// ne liste que les siennes.

/// Les commandes de l'appli (main.rs, `generate_handler!`).
const COMMANDES_APPLI: &[&str] = &[
    "mesurer_disque",
    "essayer_tache_longue",
    "etat_partie",
    "evenements_partie",
    "repondre_partie",
    "arreter_partie",
    "carte_partie",
    "combat_partie",
    "etat_mj",
    "lister_campagnes",
    "jeter_campagne",
    "lister_corbeille",
    "restaurer_campagne",
    "vider_corbeille",
    "options_creation",
    "nouveau_personnage",
    "nouvelle_campagne",
    "reprendre_campagne",
    "qualifier_mj",
    "lister_personnages",
    "supprimer_personnage",
    "lire_reglages_jeu",
    "enregistrer_reglages_jeu",
];

fn main() {
    let socle = std::env::var("DEP_ARIA_COEUR_COMMANDES").unwrap_or_default();
    let mut commandes: Vec<&'static str> = socle
        .split(',')
        .filter(|c| !c.is_empty())
        .map(|c| &*c.to_owned().leak())
        .collect();
    if commandes.is_empty() {
        // Un script de build signale son échec en s'arrêtant : cargo affiche le message.
        panic!("le socle (aria-coeur) n'a pas publié ses commandes");
    }
    commandes.extend_from_slice(COMMANDES_APPLI);
    let commandes = tauri_build::AppManifest::new().commands(commandes.leak());
    let attributs = tauri_build::Attributes::new().app_manifest(commandes);
    if let Err(erreur) = tauri_build::try_build(attributs) {
        panic!("préparation de Tauri impossible : {erreur:#}");
    }
}
