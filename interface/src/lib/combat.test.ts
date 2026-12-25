import { describe, expect, it } from 'vitest';
import {
  boite,
  cases,
  centre,
  formePion,
  hexagone,
  initiales,
  legende,
  lireVue,
  pions,
  type CombattantVue,
  type VueCombat,
} from './combat';

const vue: VueCombat = {
  lieu: 'ruelle',
  decor: 'encombré',
  round: 2,
  largeur: 3,
  hauteur: 2,
  terrain: [[1, 0, 'bas']],
  combattants: [
    { nom: 'Kaito', camp: 'joueur', colonne: 0, ligne: 0, etat: 'indemne', pv: '8/8', debout: true, actif: true },
    { nom: 'Ganger au couteau', camp: 'ennemi', colonne: 2, ligne: 1, etat: 'blessé', pv: null, debout: true, actif: false },
  ],
  atteignables: [[0, 1]],
  menu: null,
  destinations: [],
};

describe('la carte du combat', () => {
  it('place les cases pointe en haut, une ligne sur deux décalée', () => {
    expect(centre(0, 0)).toEqual([Math.sqrt(3) / 2, 1]);
    expect(centre(0, 1)[0]).toBeCloseTo(Math.sqrt(3));
    expect(centre(0, 1)[1]).toBe(2.5);
    expect(hexagone(0, 0).split(' ')).toHaveLength(6);
    expect(boite(3, 2)).toBe(`-0.2 -0.2 ${(Math.sqrt(3) * 3.5 + 0.4).toFixed(3)} 3.900`);
  });

  it('distingue deux combattants du même nom, comme les hommes d’une mêlée de factions', () => {
    const homme = (colonne: number): CombattantVue => ({
      nom: 'Un homme de Rats',
      camp: 'ennemi',
      colonne,
      ligne: 0,
      etat: 'indemne',
      pv: null,
      debout: true,
      actif: false,
    });
    const tous = pions([...vue.combattants, homme(1), homme(2)]);
    expect(new Set(tous.map((p) => p.cle)).size).toBe(4);
    expect(tous.map((p) => p.repere)).toEqual(['K', 'GA', 'U1', 'U2']);
    expect(legende(homme(1), 'U1')).toBe('U1 : Un homme de Rats (ennemi), indemne');
  });

  it('donne toutes les cases avec leur terrain et ce qui est atteignable', () => {
    const toutes = cases(vue);
    expect(toutes).toHaveLength(6);
    expect(toutes.find((c) => c.cle === '1,0')?.terrain).toBe('bas');
    expect(toutes.find((c) => c.cle === '0,1')?.atteignable).toBe(true);
  });

  it('dessine les pions selon l’habillage et écrit la légende', () => {
    expect(formePion(0, 0, 'joueur', 'neon').forme).toBe('polygone');
    expect(formePion(0, 0, 'allie', 'etat-major').forme).toBe('rect');
    expect(formePion(0, 0, 'ennemi', 'parchemin').forme).toBe('rond');
    expect(initiales('Ganger au couteau')).toBe('GA');
    expect(initiales('')).toBe('?');
    const [kaito, ganger] = vue.combattants;
    expect(kaito && legende(kaito)).toBe('→ K : Kaito (toi), 8/8 PV, indemne');
    expect(ganger && legende(ganger)).toBe('GA : Ganger au couteau (ennemi), blessé');
  });

  it('lit la vue et refuse ce qui n’en est pas une', () => {
    expect(lireVue(vue)).toBe(vue);
    expect(lireVue(null)).toBeNull();
    expect(lireVue({ largeur: 3 })).toBeNull();
  });
});
