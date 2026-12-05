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

// --- La gestion : campagnes, corbeille, MJ de ce PC (appli\src\commandes_gestion.rs) ---

/** Le MJ de ce PC : qualifié ou non, et le serveur llama présent ou non. */
export interface EtatMj {
  moteurPresent: boolean;
  moteur: string;
  qualifie: boolean;
  modele: string;
  fichier: string;
  budgetReflexion: number;
  budgetGenerateur: number;
}

/** Une campagne en quelques champs. `etat` : « en-cours », « terminee », « mort » ou « a-finir ». */
export interface DescriptionCampagne {
  nom: string;
  lisible: boolean;
  erreur: string | null;
  univers: string;
  genre: string;
  ton: string;
  magie: boolean;
  personnage: { nom: string; parcours: string } | null;
  etat: string;
  etape: string;
}

/** Une campagne de la corbeille. */
export interface Jetee {
  id: string;
  nom: string;
  date: string;
}

export const etatMj = (): Promise<EtatMj> => invoke<EtatMj>('etat_mj');
export const listerCampagnes = (): Promise<DescriptionCampagne[]> => invoke<DescriptionCampagne[]>('lister_campagnes');
export const jeterCampagne = (nom: string): Promise<void> => invoke<void>('jeter_campagne', { nom });
export const listerCorbeille = (): Promise<Jetee[]> => invoke<Jetee[]>('lister_corbeille');
export const restaurerCampagne = (id: string): Promise<string> => invoke<string>('restaurer_campagne', { id });
export const viderCorbeille = (confirme: boolean): Promise<number> => invoke<number>('vider_corbeille', { confirme });

// --- Les réglages du jeu (appli\src\commandes_reglages.rs) ---

/** Les réglages du combat à pied. `recit` : « round », « fin » ou « aucun ». */
export interface ReglagesCombat {
  recit: string;
  pvExacts: boolean;
  choisirSaDefense: boolean;
  pnjParLeLlm: boolean;
}

/** Les réglages du jeu : combat et habillage des cartes (« genre » ou un habillage). */
export interface ReglagesJeu {
  combat: ReglagesCombat;
  cartes: { habillage: string };
}

export const lireReglagesJeu = (): Promise<ReglagesJeu> => invoke<ReglagesJeu>('lire_reglages_jeu');
export const enregistrerReglagesJeu = (reglages: ReglagesJeu): Promise<ReglagesJeu> =>
  invoke<ReglagesJeu>('enregistrer_reglages_jeu', { reglages });
