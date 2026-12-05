//! Le moteur d'Aria JDR : tout ce qui arbitre les règles (REGLES.md) et prépare le travail du MJ, sans fenêtre ni
//! appel à Windows, pour être testé partout.
//!
//! Il est porté module par module depuis le moteur Python de la version 0.3 (`python\aria`), qui reste la
//! référence tant que le portage n'est pas fini : chaque module porté reprend ses tests.

pub mod amorce;
pub mod banc_generateur;
pub mod bibliotheque;
pub mod campagne;
pub mod carte;
pub mod carte_combat;
pub mod choix;
pub mod combat;
pub mod combat_auto;
pub mod combat_joueur;
pub mod combat_plan;
pub mod commerce;
pub mod compte_rendu;
pub mod console;
pub mod creation;
pub mod creation_texte;
pub mod demo;
pub mod deplacements;
pub mod des;
pub mod economie;
pub mod equipement;
pub mod familles;
pub mod gains;
pub mod generateur;
pub mod gguf;
pub mod grille;
pub mod habillages;
pub mod hasard;
pub mod implants;
pub mod inventaire;
pub mod lieux;
pub mod llm;
pub mod magie;
pub mod materiel;
pub mod memoire;
pub mod meteo;
pub mod missions;
pub mod mj;
pub mod monde;
pub mod noms;
pub mod optimiseur;
pub mod outils;
pub mod personnage;
pub mod personnages;
pub mod pnj;
pub mod poursuite;
pub mod progression;
pub mod reglages;
pub mod rencontres;
pub mod resolution;
pub mod ressources;
pub mod sante_mentale;
pub mod sauvegarde;
pub mod simulateur_combat;
pub mod soins;
pub mod temps;
pub mod trame;
pub mod univers;
pub mod vehicules;
pub mod vue_combat;
