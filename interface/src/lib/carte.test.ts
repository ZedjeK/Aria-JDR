import { describe, expect, it } from 'vitest';
import {
  PALETTES,
  couleurs,
  habillageDe,
  halos,
  liens,
  lireVue,
  nomCourt,
  raisonDeNePasYAller,
  rayon,
  type VueCarte,
} from './carte';

const quartier = (district: string, maitre: string, x: number, y: number, voisins: string[]) => ({
  district,
  maitre,
  controle: 5,
  dispute: false,
  voisins,
  x,
  y,
  visite: false,
  lieux: [],
  pour_y_aller: '',
});

const vue: VueCarte = {
  ici: 'A',
  districts: [
    { nom: 'Nord', quartiers: ['A', 'B'], dominant: 'Rats' },
    { nom: 'Sud', quartiers: ['C'], dominant: null },
  ],
  quartiers: {
    A: quartier('Nord', 'Rats', 10, 20, ['B']),
    B: quartier('Nord', 'Rats', 30, 20, ['A', 'C']),
    C: quartier('Sud', 'Helix', 90, 80, ['B']),
  },
  factions: {
    Rats: { type: 'gang', chef: 'Nour', rivale: 'Helix', reputation: 'neutre', quartiers: 2 },
    Helix: { type: 'corporation', chef: 'Mori', rivale: 'Rats', reputation: 'ami', quartiers: 1 },
  },
  habillage: 'parchemin',
};

describe('la carte de la campagne', () => {
  it('prend l’habillage du réglage, sinon du genre, sinon Néon', () => {
    expect(habillageDe(vue)).toBe('parchemin');
    expect(habillageDe(vue, 'rouille')).toBe('rouille');
    expect(habillageDe(null)).toBe('neon');
    expect(habillageDe({ ...vue, habillage: 'inconnu' })).toBe('neon');
  });

  it('colore les factions dans l’ordre alphabétique de leurs noms', () => {
    const teinte = couleurs(vue, 'neon');
    expect(teinte['Helix']).toBe(PALETTES.neon[0]);
    expect(teinte['Rats']).toBe(PALETTES.neon[1]);
  });

  it('entoure les districts et relie chaque paire de voisins une fois', () => {
    const h = halos(vue, couleurs(vue, 'neon'));
    expect(h.map((x) => [x.nom, x.guerre])).toEqual([
      ['Nord', false],
      ['Sud', true],
    ]);
    expect(h[0]?.x).toBe(20);
    expect(h[0]?.rayon).toBe(17);
    expect(h[1]?.ancre).toBe('end');
    expect(liens(vue).map((l) => l.cle)).toEqual(['A|B', 'B|C']);
  });

  it('dit pourquoi on ne peut pas s’y rendre', () => {
    expect(raisonDeNePasYAller(vue, 'A', true)).toBe('Tu es déjà ici.');
    expect(raisonDeNePasYAller(vue, 'C', true)).toContain("n'est pas un voisin");
    expect(raisonDeNePasYAller(vue, 'B', false)).toContain("n'attend pas");
    expect(raisonDeNePasYAller(vue, 'B', true)).toBe('');
  });

  it('lit une vue et refuse ce qui n’en est pas une', () => {
    expect(lireVue(vue)).toBe(vue);
    expect(lireVue(null)).toBeNull();
    expect(lireVue({ ici: 3 })).toBeNull();
    expect(nomCourt('Le Marché aux poissons', false)).toBe('Le Marché aux …');
    expect(rayon(vue.quartiers['A'] ?? quartier('', '', 0, 0, []))).toBeCloseTo(3.0);
  });
});
