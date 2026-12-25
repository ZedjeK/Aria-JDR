// La carte du combat à pied, côté page : la vue que publie le moteur (moteur\src\vue_combat.rs) et la géométrie des
// cases hexagonales, « pointe en haut », une ligne sur deux décalée d'une demi-case vers la droite (REGLES.md 7.11).
// Elle ne décide rien : cliquer sur une destination numérotée revient à choisir l'option du même numéro du menu.

export type Camp = 'joueur' | 'allie' | 'ennemi';
export type Terrain = 'bas' | 'blinde' | 'plein' | 'difficile';

export interface CombattantVue {
  nom: string;
  camp: Camp;
  colonne: number;
  ligne: number;
  etat: string;
  pv: string | null;
  debout: boolean;
  actif: boolean;
}

export interface DestinationVue {
  numero: number;
  libelle: string;
  colonne: number;
  ligne: number;
}

export interface VueCombat {
  lieu: string;
  decor: string;
  round: number;
  largeur: number;
  hauteur: number;
  terrain: [number, number, Terrain][];
  combattants: CombattantVue[];
  atteignables: [number, number][];
  menu: string | null;
  destinations: DestinationVue[];
  habillage?: string;
}

/** Le rayon d'une case. */
export const R = 1;
/** Sa largeur. */
export const L = Math.sqrt(3) * R;
const COINS = [30, 90, 150, 210, 270, 330].map((a) => [
  R * Math.cos((a * Math.PI) / 180),
  R * Math.sin((a * Math.PI) / 180),
]);

/** Le centre d'une case. */
export const centre = (colonne: number, ligne: number): [number, number] => [
  L * (colonne + 0.5 + (ligne & 1) / 2),
  R + 1.5 * R * ligne,
];

/** Les coins d'une case, pour un `polygon`. */
export function hexagone(colonne: number, ligne: number): string {
  const [x, y] = centre(colonne, ligne);
  return COINS.map(([dx = 0, dy = 0]) => `${(x + dx).toFixed(3)},${(y + dy).toFixed(3)}`).join(' ');
}

/** La boîte du dessin. */
export const boite = (largeur: number, hauteur: number): string =>
  `-0.2 -0.2 ${(L * (largeur + 0.5) + 0.4).toFixed(3)} ${(R * (1.5 * hauteur + 0.5) + 0.4).toFixed(3)}`;

/** Les initiales d'un nom : deux lettres au plus, « ? » sans nom. */
export const initiales = (nom: string): string =>
  nom
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((m) => m[0] ?? '')
    .join('')
    .toUpperCase() || '?';

/** Un combattant et ce qui le distingue des autres : deux hommes d'une même faction portent le même nom. */
export interface Pion {
  /** Sa clé dans la liste, unique même quand un nom se répète. */
  cle: string;
  /** Ce qui s'écrit sur son pion : ses initiales, ou « U1 », « U2 » quand son nom se répète. */
  repere: string;
  combattant: CombattantVue;
}

/** Les combattants, distingués : un nom qui se répète est numéroté dans l'ordre de la liste. */
export function pions(combattants: CombattantVue[]): Pion[] {
  const total = new Map<string, number>();
  for (const c of combattants) total.set(c.nom, (total.get(c.nom) ?? 0) + 1);
  const vus = new Map<string, number>();
  return combattants.map((combattant) => {
    const { nom } = combattant;
    const numero = (vus.get(nom) ?? 0) + 1;
    vus.set(nom, numero);
    const seul = total.get(nom) === 1;
    return {
      cle: `${nom}#${numero}`,
      repere: seul ? initiales(nom) : `${initiales(nom).slice(0, 1)}${numero}`,
      combattant,
    };
  });
}

export const MOTS: Record<Terrain, string> = {
  bas: 'obstacle bas (couvert partiel)',
  blinde: 'obstacle blindé (couvert lourd)',
  plein: 'obstacle plein (bloque la ligne de tir)',
  difficile: 'terrain difficile (2 cases par case)',
};

export interface CaseVue {
  cle: string;
  colonne: number;
  ligne: number;
  terrain: Terrain | null;
  atteignable: boolean;
}

/** Toutes les cases de la carte, avec leur terrain et si le joueur peut y aller. */
export function cases(vue: VueCombat): CaseVue[] {
  const terrain = new Map(vue.terrain.map(([c, l, t]) => [`${c},${l}`, t]));
  const atteignables = new Set(vue.atteignables.map(([c, l]) => `${c},${l}`));
  const resultat: CaseVue[] = [];
  for (let ligne = 0; ligne < vue.hauteur; ligne++) {
    for (let colonne = 0; colonne < vue.largeur; colonne++) {
      const cle = `${colonne},${ligne}`;
      resultat.push({ cle, colonne, ligne, terrain: terrain.get(cle) ?? null, atteignable: atteignables.has(cle) });
    }
  }
  return resultat;
}

/** Les coins d'un polygone régulier autour d'un point. */
export const polygone = (x: number, y: number, rayon: number, angles: number[]): string =>
  angles
    .map(
      (a) =>
        `${(x + rayon * Math.cos((a * Math.PI) / 180)).toFixed(3)},${(y + rayon * Math.sin((a * Math.PI) / 180)).toFixed(3)}`,
    )
    .join(' ');

export type FormePion =
  | { forme: 'polygone'; points: string }
  | { forme: 'rect'; x: number; y: number; largeur: number; hauteur: number }
  | { forme: 'rond'; x: number; y: number; r: number };

/** La forme d'un pion selon l'habillage : un hexagone en Néon ; en État-major, les amis en rectangle et les ennemis
 * en losange, comme sur une carte militaire ; un rond ailleurs. */
export function formePion(x: number, y: number, camp: Camp, habillage: string): FormePion {
  if (habillage === 'neon') return { forme: 'polygone', points: polygone(x, y, 0.78, [30, 90, 150, 210, 270, 330]) };
  if (habillage === 'etat-major' && camp === 'ennemi') {
    return { forme: 'polygone', points: polygone(x, y, 0.84, [0, 90, 180, 270]) };
  }
  if (habillage === 'etat-major') return { forme: 'rect', x: x - 0.72, y: y - 0.52, largeur: 1.44, hauteur: 1.04 };
  return { forme: 'rond', x, y, r: 0.74 };
}

const QUI: Record<Camp, string> = { joueur: 'toi', allie: 'allié', ennemi: 'ennemi' };

/** La ligne de la légende d'un combattant. */
export const legende = (c: CombattantVue, repere = initiales(c.nom)): string =>
  `${c.actif ? '→ ' : ''}${repere} : ${c.nom} (${QUI[c.camp]}), ${c.pv ? `${c.pv} PV, ` : ''}${c.etat}`;

const estObjet = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null;

/** La vue a la forme que publie le moteur (champs de tête vérifiés : le moteur est local). */
function estVue(d: unknown): d is VueCombat {
  return (
    estObjet(d) &&
    typeof d['largeur'] === 'number' &&
    typeof d['hauteur'] === 'number' &&
    Array.isArray(d['terrain']) &&
    Array.isArray(d['combattants']) &&
    Array.isArray(d['atteignables']) &&
    Array.isArray(d['destinations'])
  );
}

/** Lit la vue publiée par le moteur ; `null` hors combat. */
export const lireVue = (donnees: unknown): VueCombat | null => (estVue(donnees) ? donnees : null);
