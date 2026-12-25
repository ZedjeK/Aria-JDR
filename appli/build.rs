// Prépare la compilation Tauri : icône et version dans l'exe, et une autorisation par commande. Une commande absente
// de ces listes n'est pas appelable depuis l'interface, même si le code Rust l'expose.
//
// Les commandes du socle viennent du socle lui-même (DEP_ARIA_COEUR_COMMANDES, publiée par son build.rs) : l'appli
// ne liste que les siennes.

/// Droits administrateur « en permanence » (docs/FICHE.md, décisions 0017 et 0018) : à passer à `true`, avec, dans
/// main.rs, `fenetre::proteger_lancement();` en première ligne de `main`, `.elevee_en_permanence()` et
/// `.operations_permanentes(…)` sur l'appli. L'exe ne demande pas les droits : son interface tourne sans eux.
const ELEVEE_EN_PERMANENCE: bool = false;

/// Les commandes de l'appli (main.rs, `generate_handler!`). Le préfixe `socle_` est réservé à celles du socle.
const COMMANDES_APPLI: &[&str] = &[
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
    "ouvrir_donnees",
    "options_creation",
    "nouveau_personnage",
    "nouvelle_campagne",
    "reprendre_campagne",
    "qualifier_mj",
    "jouer_demo",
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
    // Les bibliothèques de Windows se chargent depuis System32 : un fichier posé à côté de l'exe n'en prend pas la place.
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        // Celle-ci en entraîne une autre, que l'option ne couvre pas : elle attend que le socle ait protégé le
        // lancement d'une appli élevée (`fenetre::proteger_lancement`).
        if ELEVEE_EN_PERMANENCE {
            println!("cargo:rustc-link-arg-bins=/DELAYLOAD:secur32.dll");
            println!("cargo:rustc-link-arg-bins=delayimp.lib");
        }
    }
    if let Err(erreur) = tauri_build::try_build(attributs) {
        panic!("préparation de Tauri impossible : {erreur:#}");
    }
}
