// Ce que les pages Campagnes et Partie savent d'une campagne, au-delà de sa description. Logique pure, testée par vitest.
import type { DescriptionCampagne } from '../api';

/** Une campagne se reprend si elle se lit, et si ni elle ni son personnage ne sont finis. */
export function seReprend(campagne: Pick<DescriptionCampagne, 'lisible' | 'etat'>): boolean {
  return campagne.lisible && campagne.etat !== 'terminee' && campagne.etat !== 'mort';
}
