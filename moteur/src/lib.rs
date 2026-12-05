//! Le moteur d'Aria JDR : tout ce qui arbitre les règles (REGLES.md) et prépare le travail du MJ, sans fenêtre ni
//! appel à Windows, pour être testé partout.
//!
//! Il est porté module par module depuis le moteur Python de la version 0.3 (`python\aria`), qui reste la
//! référence tant que le portage n'est pas fini : chaque module porté reprend ses tests.

pub mod campagne;
pub mod choix;
pub mod console;
pub mod des;
pub mod equipement;
pub mod familles;
pub mod gguf;
pub mod grille;
pub mod hasard;
pub mod implants;
pub mod inventaire;
pub mod lieux;
pub mod llm;
pub mod materiel;
pub mod memoire;
pub mod meteo;
pub mod monde;
pub mod noms;
pub mod optimiseur;
pub mod personnage;
pub mod pnj;
pub mod progression;
pub mod reglages;
pub mod rencontres;
pub mod resolution;
pub mod ressources;
pub mod sante_mentale;
pub mod soins;
pub mod temps;
pub mod trame;

// Ce que lieux et rencontres prennent à monde.py et pnj.py, en attendant leur branchement sur monde et pnj.
mod provisoire;
