// Le motif du fond animé d'Aria JDR (docs/FICHE.md, « Fond animé ») : un d20 vu de face, réduit à son hexagone et à
// son triangle central, qui roule pendant sa traversée. Le socle décide du reste : combien, à quelle vitesse, et
// quand le fond s'arrête.
import type { MotifFond } from 'aria-interface';

/** Les sommets d'un polygone régulier centré en (0, 0), le premier en haut. */
export function sommets(rayon: number, cotes: number): [number, number][] {
  return Array.from({ length: cotes }, (_, i) => {
    const angle = -Math.PI / 2 + (i * 2 * Math.PI) / cotes;
    return [rayon * Math.cos(angle), rayon * Math.sin(angle)];
  });
}

/** Trace le contour fermé qui passe par les points. */
function tracer(contexte: CanvasRenderingContext2D, points: [number, number][]): void {
  points.forEach(([x, y], i) => (i === 0 ? contexte.moveTo(x, y) : contexte.lineTo(x, y)));
  contexte.closePath();
}

export const motifD20: MotifFond = ({ contexte, x, y, taille, avance, couleur, ratio, hasard }) => {
  const rayon = taille * 4;
  contexte.translate(x, y);
  contexte.rotate(hasard.angle + hasard.sens * avance * Math.PI * 4);
  contexte.globalAlpha = 0.5;
  contexte.strokeStyle = couleur;
  contexte.lineWidth = ratio;
  contexte.lineJoin = 'round';
  contexte.beginPath();
  tracer(contexte, sommets(rayon, 6));
  tracer(contexte, sommets(rayon / 2, 3));
  contexte.stroke();
};
