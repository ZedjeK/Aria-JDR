// La partie en cours, côté page : la forme des événements que le moteur publie (appli\src\partie.rs), la lecture
// d'un menu, et ce que la page en affiche. Logique pure, testée par vitest ; la page (pages\Partie.svelte) affiche.

/** Un événement de la partie : un texte du moteur, une question, un menu, la réponse du joueur, la fin. */
export interface Evenement {
  n: number;
  type: 'texte' | 'invite' | 'menu' | 'joueur' | 'fin';
  texte: string;
}

/** Les événements d'après un numéro, tels que les rend la commande `evenements_partie`. */
export interface Lot {
  evenements: Evenement[];
  actif: boolean;
  attend: string | null;
  dernier: number;
}

/** Ce que la page sait de la partie (commande `etat_partie`). */
export interface EtatPartie {
  actif: boolean;
  nature: string;
  titre: string;
  campagne: string | null;
  attend: string | null;
  arret: boolean;
  erreur: string | null;
  dernier: number;
}

/** Une option d'un menu : une raison non vide la grise. */
export interface OptionMenu {
  libelle: string;
  raison: string;
}

/** Un choix que le moteur pose au joueur. */
export interface Menu {
  titre: string;
  options: OptionMenu[];
}

/** Une ligne du journal de la partie. */
export interface Ligne {
  n: number;
  genre: 'texte' | 'joueur' | 'invite';
  texte: string;
}

const estObjet = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null;

/** Lit le menu publié par le moteur (du JSON) ; `null` s'il est illisible. */
export function lireMenu(texte: string): Menu | null {
  let donnees: unknown;
  try {
    donnees = JSON.parse(texte);
  } catch {
    return null;
  }
  if (!estObjet(donnees) || typeof donnees['titre'] !== 'string' || !Array.isArray(donnees['options'])) return null;
  const options: OptionMenu[] = [];
  for (const o of donnees['options']) {
    if (!estObjet(o) || typeof o['libelle'] !== 'string') return null;
    options.push({ libelle: o['libelle'], raison: typeof o['raison'] === 'string' ? o['raison'] : '' });
  }
  return { titre: donnees['titre'], options };
}

/** L'état du journal : ses lignes, et le menu qui attend le joueur s'il y en a un. */
export interface Journal {
  lignes: Ligne[];
  menu: Menu | null;
}

/** Ajoute des événements au journal, comme la page de la 0.3 : l'invite nue « > » ne s'écrit pas, un menu s'annonce
 * par son titre, et une réponse du joueur tranche le menu en cours. */
export function ajouter(journal: Journal, evenements: Evenement[]): Journal {
  const lignes = [...journal.lignes];
  let menu = journal.menu;
  for (const e of evenements) {
    if (e.type === 'texte') lignes.push({ n: e.n, genre: 'texte', texte: e.texte });
    else if (e.type === 'joueur') {
      lignes.push({ n: e.n, genre: 'joueur', texte: `> ${e.texte}` });
      menu = null;
    } else if (e.type === 'invite' && e.texte.trim() !== '>') {
      lignes.push({ n: e.n, genre: 'invite', texte: e.texte.trim() });
    } else if (e.type === 'menu') {
      menu = lireMenu(e.texte);
      if (menu) lignes.push({ n: e.n, genre: 'invite', texte: menu.titre });
    }
  }
  return { lignes, menu };
}

/** « 42 s », « 3 min 07 s ». */
export function duree(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${String(s % 60).padStart(2, '0')} s`;
}

/** Le jeu attend une action libre du joueur (pas un menu, pas une autre question). */
export function attendUneAction(attend: string | null, menu: Menu | null): boolean {
  return attend !== null && attend.trim() === '>' && menu === null;
}

/** La question du moteur se valide par Entrée seule (« Entrée pour garder… ») : le champ vide s'envoie alors, comme
 * à la console de la 0.3. Sans cela le joueur ne pouvait ni valider son personnage ni garder une proposition. */
export function accepteLeVide(attend: string | null): boolean {
  return attend !== null && attend.includes('Entrée');
}

/** Ce que dit la ligne d'état de la partie. */
export function etatDeLaPartie(
  actif: boolean,
  attend: string | null,
  menu: Menu | null,
  nature: string,
  dernier: number,
): string {
  if (!actif) return dernier ? 'Partie terminée.' : "Aucune partie n'est ouverte.";
  if (attend === null) {
    return nature === 'banc'
      ? 'La qualification tourne : une ligne par situation, plus d’une heure en tout.'
      : 'Le jeu travaille : le MJ réfléchit (une minute pour une réponse, jusqu’à une dizaine pour créer un univers).';
  }
  return menu ? 'À toi de jouer : choisis une action (touches 1 à 9).' : 'À toi de jouer.';
}

/** Ce que dit la ligne d'état une fois l'arrêt demandé, tant que le jeu n'a pas pu s'arrêter. */
export const arretDemande = (nature: string): string =>
  nature === 'banc'
    ? 'Arrêt demandé : la qualification s’arrête à la fin de la situation en cours.'
    : 'Arrêt demandé : le jeu s’arrête dès que le MJ a fini ce qu’il fait (dix minutes au plus).';

/** Ce que le jeu demande avant d'interrompre : le titre du dialogue, et ce qui se garde ou se perd. */
export interface Interruption {
  titre: string;
  texte: string;
}

/** La question posée avant d'interrompre, selon ce qui tourne (`EtatPartie.nature`). */
export function interruption(nature: string): Interruption {
  switch (nature) {
    case 'banc':
      return {
        titre: 'Interrompre la qualification ?',
        texte:
          'La mesure en cours est perdue : tant qu’aucun MJ n’est retenu, la prochaine repart de zéro, pour plus ' +
          'd’une heure. Un MJ déjà retenu reste en place.',
      };
    case 'personnage':
      return {
        titre: 'Interrompre la création ?',
        texte: 'Ce personnage n’est pas encore enregistré : il est perdu.',
      };
    case 'demo':
      return { titre: 'Interrompre la démo ?', texte: 'La prochaine repart du début.' };
    default:
      return {
        titre: 'Interrompre la partie ?',
        texte:
          'Elle est sauvegardée, puis fermée : tu la reprendras où tu l’as laissée. Un combat à pied reprend au ' +
          'début de ton dernier tour ; un combat mené par le MJ ne se garde pas. Si la campagne est encore en préparation, ' +
          'l’étape en cours est à refaire.',
      };
  }
}
