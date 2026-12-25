// Les commandes Rust de l'appli que l'interface peut appeler (appli\src\commandes_*.rs), avec leurs types. Celles du
// socle viennent du paquet aria-interface. Une commande ajoutée ici doit aussi l'être dans appli\build.rs et dans
// appli\capabilities\principale.json.
import { invoke } from '@tauri-apps/api/core';
import type { EtatPartie, Lot } from './lib/partie';

export type { EtatPartie, Lot } from './lib/partie';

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

/** Un modèle que le jeu accepte, et s'il est dans le dossier des modèles. */
export interface ModeleAccepte {
  nom: string;
  fichier: string;
  present: boolean;
}

/** Le MJ de ce PC : qualifié ou non, le serveur llama présent ou non (`moteur` dit alors où le ranger), et les
 * modèles que le jeu accepte. */
export interface EtatMj {
  moteurPresent: boolean;
  moteur: string;
  dossierModeles: string;
  modeles: ModeleAccepte[];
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
/** Ouvre le dossier des données dans l'Explorateur. */
export const ouvrirDonnees = (): Promise<void> => invoke<void>('ouvrir_donnees');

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

// --- La création et le démarrage des parties ---

export interface PersonnagePret {
  id: string;
  titre: string;
}

export interface GenreOffert {
  nom: string;
  complet: boolean;
  magieAuChoix: boolean;
  ton: string;
  personnages: PersonnagePret[];
}

export interface OptionsCreation {
  genres: GenreOffert[];
  tons: string[];
  types: { nom: string; description: string; cran: string }[];
  typeStandard: string;
  crans: string[];
}

/** Ce que le joueur choisit pour une nouvelle campagne (comme le formulaire de la 0.3). */
export interface DemandeNouvelle {
  nom: string;
  genre: string;
  univers: string;
  cadre: string;
  annee: number | null;
  surprendsMoi: boolean;
  ton: string;
  magie: boolean;
  type: string;
  personnage: string;
  cran: string;
}

export const optionsCreation = (): Promise<OptionsCreation> => invoke<OptionsCreation>('options_creation');
export const nouvelleCampagne = (demande: DemandeNouvelle): Promise<void> =>
  invoke<void>('nouvelle_campagne', { demande });
export const reprendreCampagne = (nom: string): Promise<void> => invoke<void>('reprendre_campagne', { nom });
export const nouveauPersonnage = (genre: string, cran: string, avecMj: boolean): Promise<void> =>
  invoke<void>('nouveau_personnage', { genre, cran, avecMj });
/** Qualifie le MJ de ce PC dans la page Partie : plus d'une heure. */
export const qualifierMj = (): Promise<void> => invoke<void>('qualifier_mj');

/** Un personnage prêt, pour la page Personnages. */
export interface DescriptionPersonnage {
  id: string;
  nom: string;
  genre: string;
  parcours: string;
  cran: string;
  livre: boolean;
}

export const listerPersonnages = (): Promise<DescriptionPersonnage[]> =>
  invoke<DescriptionPersonnage[]>('lister_personnages');
export const supprimerPersonnage = (id: string): Promise<string> => invoke<string>('supprimer_personnage', { id });
/** La démo de la 0.3, sans MJ, dans la page Partie. */
export const jouerDemo = (): Promise<void> => invoke<void>('jouer_demo');
