import { describe, expect, it } from 'vitest';
import { motifD20, sommets } from './fond';

describe('le motif d20 du fond', () => {
  it('place le premier sommet en haut et les autres à la même distance', () => {
    const points = sommets(10, 6);
    expect(points).toHaveLength(6);
    expect(points[0]![0]).toBeCloseTo(0);
    expect(points[0]![1]).toBeCloseTo(-10);
    for (const [x, y] of points) expect(Math.hypot(x, y)).toBeCloseTo(10);
  });

  it('dessine un hexagone et son triangle, tournés selon l’avancée', () => {
    const appels: string[] = [];
    let rotation = 0;
    const noter = (nom: string) => () => appels.push(nom);
    const contexte = {
      translate: noter('translate'),
      rotate: (a: number) => (rotation = a),
      beginPath: noter('beginPath'),
      moveTo: noter('moveTo'),
      lineTo: noter('lineTo'),
      closePath: noter('closePath'),
      stroke: noter('stroke'),
    } as unknown as CanvasRenderingContext2D;
    motifD20({
      contexte,
      x: 0,
      y: 0,
      taille: 2,
      avance: 0.5,
      couleur: '#7DF9FF',
      ratio: 1,
      largeur: 100,
      hauteur: 100,
      hasard: { ligne: 0, retard: 0, angle: 1, sens: -1, valeurs: [0, 0, 0] },
    });
    expect(rotation).toBeCloseTo(1 - Math.PI * 2);
    expect(appels.filter((a) => a === 'moveTo')).toHaveLength(2);
    expect(appels.filter((a) => a === 'lineTo')).toHaveLength(7);
    expect(appels.at(-1)).toBe('stroke');
  });
});
