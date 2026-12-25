import { describe, expect, it } from 'vitest';
import {
  accepteLeVide,
  ajouter,
  arretDemande,
  attendUneAction,
  duree,
  etatDeLaPartie,
  interruption,
  lireMenu,
  type Journal,
} from './partie';

const vide: Journal = { lignes: [], menu: null };

describe('la partie côté page', () => {
  it('lit un menu et refuse ce qui n’en est pas un', () => {
    const menu = lireMenu('{"titre":"Ton tour","options":[{"libelle":"Attaquer","raison":""},{"libelle":"Viser"}]}');
    expect(menu).toEqual({
      titre: 'Ton tour',
      options: [
        { libelle: 'Attaquer', raison: '' },
        { libelle: 'Viser', raison: '' },
      ],
    });
    expect(lireMenu('pas du JSON')).toBeNull();
    expect(lireMenu('{"titre":3,"options":[]}')).toBeNull();
    expect(lireMenu('{"titre":"x","options":[{"raison":"y"}]}')).toBeNull();
  });

  it('écrit le journal comme la 0.3 et une réponse tranche le menu', () => {
    let j = ajouter(vide, [
      { n: 1, type: 'texte', texte: 'La ruelle.' },
      { n: 2, type: 'invite', texte: '> ' },
      { n: 3, type: 'joueur', texte: 'Je regarde' },
      { n: 4, type: 'menu', texte: '{"titre":"Ton tour","options":[{"libelle":"Attaquer","raison":""}]}' },
    ]);
    expect(j.lignes.map((l) => l.texte)).toEqual(['La ruelle.', '> Je regarde', 'Ton tour']);
    expect(j.menu?.titre).toBe('Ton tour');
    j = ajouter(j, [{ n: 5, type: 'joueur', texte: 'Attaquer' }]);
    expect(j.menu).toBeNull();
    expect(j.lignes.at(-1)?.genre).toBe('joueur');
  });

  it('dit avant d’interrompre ce qui se garde et ce qui se perd', () => {
    expect(interruption('campagne').texte).toContain('sauvegardée');
    expect(interruption('banc').titre).toContain('qualification');
    expect(interruption('banc').texte).toContain('perdu');
    expect(interruption('personnage').texte).toContain('perdu');
    // Une nature inconnue se traite comme une partie.
    expect(interruption('')).toEqual(interruption('campagne'));
  });

  it('dit que l’arrêt est demandé, et ce qu’il attend', () => {
    expect(arretDemande('banc')).toContain('situation en cours');
    expect(arretDemande('campagne')).toContain('le MJ');
  });

  it('laisse valider une question du moteur qui dit « Entrée pour… » sans rien écrire', () => {
    // Les questions de création, tirées du moteur : Entrée garde, valide ou laisse le hasard.
    expect(accepteLeVide('Entrée pour valider, « p » pour reprendre pas à pas : ')).toBe(true);
    expect(accepteLeVide('« tout » pour tout proposer d’un coup, Entrée pour y aller pas à pas : ')).toBe(true);
    expect(accepteLeVide('Ton idée de départ en une phrase, ou Entrée pour que je pioche un plan : ')).toBe(true);
    expect(accepteLeVide('Une femme ou un homme ? (f / h, Entrée pour laisser le hasard) : ')).toBe(true);
    // Une action libre, une question qui veut un texte, ou rien à répondre : le champ vide reste refusé.
    expect(accepteLeVide('> ')).toBe(false);
    expect(accepteLeVide('Ton nom ?')).toBe(false);
    expect(accepteLeVide(null)).toBe(false);
  });

  it('dit les durées et l’état de la partie', () => {
    expect(duree(42_000)).toBe('42 s');
    expect(duree(187_000)).toBe('3 min 07 s');
    expect(attendUneAction('> ', null)).toBe(true);
    expect(attendUneAction('Ton nom ?', null)).toBe(false);
    expect(etatDeLaPartie(false, null, null, 'campagne', 0)).toBe("Aucune partie n'est ouverte.");
    expect(etatDeLaPartie(false, null, null, 'campagne', 9)).toBe('Partie terminée.');
    expect(etatDeLaPartie(true, '> ', null, 'campagne', 9)).toBe('À toi de jouer.');
    expect(etatDeLaPartie(true, null, null, 'banc', 9)).toContain('qualification');
  });
});
