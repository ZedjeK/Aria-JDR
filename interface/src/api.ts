// Les commandes Rust de l'appli que l'interface peut appeler (appli\src\commandes.rs), avec leurs types. Celles du
// socle viennent du paquet aria-interface. Une commande ajoutée ici doit aussi l'être dans appli\build.rs et dans
// appli\capabilities\principale.json.
import { invoke } from '@tauri-apps/api/core';
import type { EtatPartie, Lot } from './lib/partie';

export type { EtatPartie, Lot } from './lib/partie';

/** Place libre et taille du disque, en octets. */
export interface Espace {
  libre: number;
  total: number;
}

export const mesurerDisque = (): Promise<Espace> => invoke<Espace>('mesurer_disque');

/** Exemple à retirer : une tâche de 10 secondes, pour vérifier la progression et l'annulation pendant la recette. */
export const essayerTacheLongue = (): Promise<string> => invoke<string>('essayer_tache_longue');

// --- La partie en cours (appli\src\commandes_partie.rs) ---

export const etatPartie = (): Promise<EtatPartie> => invoke<EtatPartie>('etat_partie');

/** Les événements d'après `apres`, en attendant jusqu'à `attenteMs` s'il n'y en a pas encore. */
export const evenementsPartie = (apres: number, attenteMs: number): Promise<Lot> =>
  invoke<Lot>('evenements_partie', { apres, attenteMs });

export const repondrePartie = (texte: string): Promise<void> => invoke<void>('repondre_partie', { texte });

export const arreterPartie = (): Promise<void> => invoke<void>('arreter_partie');

/** La carte de la campagne en cours, posée par le moteur ; `null` sans monde. */
export const cartePartie = (): Promise<unknown> => invoke<unknown>('carte_partie');

/** La carte du combat à pied en cours ; `null` hors combat. */
export const combatPartie = (): Promise<unknown> => invoke<unknown>('combat_partie');
