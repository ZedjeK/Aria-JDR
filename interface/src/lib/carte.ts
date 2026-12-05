// La carte de la campagne, côté page : la forme de la vue que publie le moteur (moteur\src\carte.rs, plus son
// habillage), et ce que la page en dessine. Logique pure, testée par vitest ; la page (pages\Carte.svelte) dessine.

export type Habillage = 'neon' | 'parchemin' | 'gothique' | 'etat-major' | 'rouille';

export interface QuartierVue {
  district: string;
  maitre: string;
  controle: number;
  dispute: boolean;
  voisins: string[];
  x: number;
  y: number;
  visite: boolean;
  lieux: { nom: string; type: string; tenancier: string }[];
  pour_y_aller: string;
}

export interface DistrictVue {
  nom: string;
  quartiers: string[];
  dominant: string | null;
}

export interface FactionVue {
  type: string;
  chef: string;
  rivale: string;
  reputation: string;
  quartiers: number;
}

export interface VueCarte {
  ici: string;
  districts: DistrictVue[];
  quartiers: Record<string, QuartierVue>;
  factions: Record<string, FactionVue>;
  habillage?: string;
}

/** Les couleurs des factions, par habillage (le reste est dans habillages.css). */
export const PALETTES: Record<Habillage, string[]> = {
  neon: ['#7df9ff', '#5c8bff', '#ff8a1f', '#ff5c7a', '#ffd166', '#b48cff', '#5df0a8', '#ff9ecb'],
  parchemin: ['#9b2d20', '#2f5d8a', '#3f7d3a', '#b8860b', '#6b3fa0', '#a0522d', '#2a7f7f', '#8b3a62'],
  gothique: ['#c0392b', '#8e7cc3', '#c9a227', '#6aa17a', '#c27c4e', '#7aa7c7', '#b85c8a', '#a3a3a3'],
  'etat-major': ['#2f5da8', '#b3261e', '#2e7d32', '#b08900', '#6a1b9a', '#00838f', '#ad1457', '#4e342e'],
  rouille: ['#d4442a', '#2b7a9b', '#e0a526', '#6b8e23', '#8b4a9c', '#d77a3a', '#2a2a2a', '#c2527a'],
};

/** La couleur d'un quartier sans maître connu, ou d'un district en guerre ouverte. */
export const SANS_COULEUR = '#93a8c8';

const HABILLAGES: readonly string[] = Object.keys(PALETTES);

/** L'habillage de la carte : celui que le réglage impose, sinon celui du genre, sinon Néon. */
export function habillageDe(vue: VueCarte | null, reglage = 'genre'): Habillage {
  const voulu = reglage !== 'genre' ? reglage : (vue?.habillage ?? 'neon');
  return estHabillage(voulu) ? voulu : 'neon';
}

function estHabillage(v: string): v is Habillage {
  return HABILLAGES.includes(v);
}

/** Une couleur par faction, dans l'ordre alphabétique de leurs noms, comme la 0.3. */
export function couleurs(vue: VueCarte, habillage: Habillage): Record<string, string> {
  const palette = PALETTES[habillage];
  const noms = Object.keys(vue.factions).sort();
  return Object.fromEntries(noms.map((nom, i) => [nom, palette[i % palette.length] ?? SANS_COULEUR]));
}

export interface Halo {
  nom: string;
  x: number;
  y: number;
  rayon: number;
  couleur: string;
  guerre: boolean;
  /** Où écrire le nom du district : au bord pour ceux qui touchent le côté du carré. */
  ancre: 'start' | 'middle' | 'end';
  xNom: number;
  yNom: number;
}

/** Le halo de chaque district : le cercle qui entoure ses quartiers, et la place de son nom. */
export function halos(vue: VueCarte, teinte: Record<string, string>): Halo[] {
  const resultat: Halo[] = [];
  for (const district of vue.districts) {
    const points = district.quartiers.map((q) => vue.quartiers[q]).filter((p) => p !== undefined);
    if (points.length === 0) continue;
    const x = points.reduce((s, p) => s + p.x, 0) / points.length;
    const y = points.reduce((s, p) => s + p.y, 0) / points.length;
    const rayon = Math.max(...points.map((p) => Math.hypot(p.x - x, p.y - y))) + 7;
    const couleur = district.dominant ? (teinte[district.dominant] ?? SANS_COULEUR) : SANS_COULEUR;
    const ancre = x < 22 ? 'start' : x > 78 ? 'end' : 'middle';
    resultat.push({
      nom: district.nom,
      x,
      y,
      rayon,
      couleur,
      guerre: !district.dominant,
      ancre,
      xNom: ancre === 'start' ? 1 : ancre === 'end' ? 99 : x,
      yNom: Math.max(3, y - rayon - 0.8),
    });
  }
  return resultat;
}

export interface Lien {
  cle: string;
  x1: number;
  y1: number;
  x2: number;
  y2: number;
}

/** Un trait par paire de voisins, une seule fois. */
export function liens(vue: VueCarte): Lien[] {
  const vus = new Set<string>();
  const resultat: Lien[] = [];
  for (const [nom, q] of Object.entries(vue.quartiers)) {
    for (const voisin of q.voisins) {
      const cle = [nom, voisin].sort().join('|');
      const v = vue.quartiers[voisin];
      if (vus.has(cle) || !v) continue;
      vus.add(cle);
      resultat.push({ cle, x1: q.x, y1: q.y, x2: v.x, y2: v.y });
    }
  }
  return resultat;
}

/** Le rayon du point d'un quartier : plus il est tenu, plus il est gros. */
export const rayon = (q: QuartierVue): number => 2.4 + q.controle * 0.12;

/** Le nom d'un quartier sur la carte : coupé au-delà de 15 lettres, sauf pour le quartier choisi. */
export const nomCourt = (nom: string, choisi: boolean): string =>
  nom.length > 15 && !choisi ? `${nom.slice(0, 14)}…` : nom;

/** Pourquoi « S'y rendre » ne se peut pas ; vide si on peut. */
export function raisonDeNePasYAller(vue: VueCarte, choisi: string, peutEcrire: boolean): string {
  if (choisi === vue.ici) return 'Tu es déjà ici.';
  if (!vue.quartiers[vue.ici]?.voisins.includes(choisi)) {
    return "Ce n'est pas un voisin : passe par un quartier voisin.";
  }
  if (!peutEcrire) return "Le jeu n'attend pas d'action pour l'instant.";
  return '';
}

const estObjet = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null;

/** La vue a la forme que publie le moteur (seuls les champs de tête sont vérifiés : le moteur est local). */
function estVue(d: unknown): d is VueCarte {
  return (
    estObjet(d) &&
    typeof d['ici'] === 'string' &&
    Array.isArray(d['districts']) &&
    estObjet(d['quartiers']) &&
    estObjet(d['factions'])
  );
}

/** Lit la vue publiée par le moteur ; `null` si elle manque ou n'a pas la bonne forme. */
export const lireVue = (donnees: unknown): VueCarte | null => (estVue(donnees) ? donnees : null);
