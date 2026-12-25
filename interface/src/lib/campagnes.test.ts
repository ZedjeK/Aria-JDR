import { describe, expect, it } from 'vitest';
import { seReprend } from './campagnes';

describe('reprendre une campagne', () => {
  it('propose celles qui continuent, même pas finies de créer', () => {
    expect(seReprend({ lisible: true, etat: 'en-cours' })).toBe(true);
    expect(seReprend({ lisible: true, etat: 'a-finir' })).toBe(true);
  });

  it('ne propose ni une campagne finie, ni un personnage mort, ni une campagne illisible', () => {
    expect(seReprend({ lisible: true, etat: 'terminee' })).toBe(false);
    expect(seReprend({ lisible: true, etat: 'mort' })).toBe(false);
    expect(seReprend({ lisible: false, etat: 'en-cours' })).toBe(false);
  });
});
