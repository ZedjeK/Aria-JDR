<!--
  La fenêtre d'Aria JDR : le socle (Fenetre) apporte le menu latéral, le décor, la barre de titre, le bandeau
  de mise à jour, le Journal et les Paramètres ; l'appli donne son logo, ses familles de pages, ses pastilles d'état
  et ses pages.
-->
<script lang="ts">
  import { Fenetre, type Famille, type Pastille } from 'aria-interface';
  import { etatMj, etatPartie, type EtatMj, type EtatPartie } from './api';
  import { motifD20 } from './lib/fond';
  import logo from './logo.svg';
  import Accueil from './pages/Accueil.svelte';
  import Campagnes from './pages/Campagnes.svelte';
  import Carte from './pages/Carte.svelte';
  import Mj from './pages/Mj.svelte';
  import Partie from './pages/Partie.svelte';
  import Personnages from './pages/Personnages.svelte';
  import ReglagesJeu from './pages/ReglagesJeu.svelte';

  // Les familles des pages du jeu ; l'accueil s'ouvre d'abord.
  const familles: Famille[] = [
    {
      titre: 'Jeu',
      pages: [
        { id: 'accueil', titre: 'Accueil' },
        { id: 'campagnes', titre: 'Campagnes' },
        { id: 'personnages', titre: 'Personnages' },
        { id: 'partie', titre: 'Partie' },
        { id: 'carte', titre: 'Carte' },
      ],
    },
    {
      titre: 'Le MJ',
      pages: [
        { id: 'mj', titre: 'MJ de ce PC' },
        { id: 'reglages-jeu', titre: 'Réglages du jeu' },
      ],
    },
  ];

  let mj = $state.raw<EtatMj | null>(null);
  let partie = $state.raw<EtatPartie | null>(null);

  // Le MJ se relit de temps en temps (une qualification peut finir), la partie plus souvent : deux lectures
  // légères, sans disque pour la partie.
  $effect(() => {
    let vivant = true;
    let tour = 0;
    const lire = async () => {
      try {
        partie = await etatPartie();
        if (tour % 12 === 0) mj = await etatMj();
      } catch {
        // la page concernée dit l'erreur ; les pastilles gardent leur dernier état
      }
      tour += 1;
    };
    void lire();
    const minuteur = setInterval(() => {
      if (vivant && document.visibilityState === 'visible') void lire();
    }, 5000);
    return () => {
      vivant = false;
      clearInterval(minuteur);
    };
  });

  const pastilles: Pastille[] = $derived([
    {
      nom: 'MJ',
      detail: mj === null ? 'lecture…' : mj.qualifie ? mj.modele : mj.moteurPresent ? 'à qualifier' : 'serveur absent',
      ton: mj === null ? 'repos' : mj.qualifie ? 'actif' : 'attention',
    },
    {
      nom: 'Partie',
      detail: partie?.actif ? (partie.attend !== null ? 'à toi' : 'le jeu travaille') : 'aucune',
      ton: partie?.actif ? (partie.attend !== null ? 'information' : 'actif') : 'repos',
    },
  ]);
</script>

<Fenetre {logo} {familles} {pastilles} motif={motifD20}>
  {#snippet contenu(page, outils)}
    {#if page === 'campagnes'}
      <Campagnes signaler={outils.signaler} ouvrir={outils.ouvrir} />
    {:else if page === 'personnages'}
      <Personnages signaler={outils.signaler} ouvrir={outils.ouvrir} />
    {:else if page === 'partie'}
      <Partie signaler={outils.signaler} />
    {:else if page === 'carte'}
      <Carte signaler={outils.signaler} ouvrir={outils.ouvrir} />
    {:else if page === 'mj'}
      <Mj signaler={outils.signaler} ouvrir={outils.ouvrir} />
    {:else if page === 'reglages-jeu'}
      <ReglagesJeu signaler={outils.signaler} />
    {:else if page === 'accueil'}
      <Accueil identite={outils.identite} signaler={outils.signaler} ouvrir={outils.ouvrir} />
    {/if}
  {/snippet}
</Fenetre>
