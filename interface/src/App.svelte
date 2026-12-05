<!--
  La fenêtre d'Aria JDR : le socle (Fenetre) apporte le menu latéral, le décor, la barre de titre, le bandeau
  de mise à jour, le Journal et les Paramètres ; l'appli donne son logo, ses familles de pages, ses pastilles d'état
  et ses pages.
-->
<script lang="ts">
  import { Fenetre, type Famille, type Pastille } from 'aria-interface';
  import logo from './logo.svg';
  import Accueil from './pages/Accueil.svelte';
  import Campagnes from './pages/Campagnes.svelte';
  import Carte from './pages/Carte.svelte';
  import Mj from './pages/Mj.svelte';
  import Partie from './pages/Partie.svelte';
  import Personnages from './pages/Personnages.svelte';
  import ReglagesJeu from './pages/ReglagesJeu.svelte';

  // Les familles des pages du travail de l'appli. À adapter.
  const familles: Famille[] = [
    {
      titre: 'Jeu',
      pages: [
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
        { id: 'accueil', titre: 'Accueil' },
      ],
    },
  ];

  /** Part libre du disque, mesurée par la page d'accueil ; null tant que rien n'est mesuré. */
  let fraction = $state<number | null>(null);
  let mesure = $state('');

  const pastilles: Pastille[] = $derived([
    {
      nom: 'Disque',
      detail: fraction === null ? 'à tester' : `${Math.round(fraction * 100)} % libre`,
      ton: fraction === null ? 'repos' : fraction < 0.1 ? 'attention' : 'actif',
    },
  ]);
</script>

<Fenetre {logo} {familles} {pastilles}>
  {#snippet contenu(page, outils)}
    {#if page === 'campagnes'}
      <Campagnes signaler={outils.signaler} />
    {:else if page === 'personnages'}
      <Personnages signaler={outils.signaler} />
    {:else if page === 'partie'}
      <Partie signaler={outils.signaler} />
    {:else if page === 'carte'}
      <Carte signaler={outils.signaler} />
    {:else if page === 'mj'}
      <Mj signaler={outils.signaler} />
    {:else if page === 'reglages-jeu'}
      <ReglagesJeu signaler={outils.signaler} />
    {:else if page === 'accueil'}
      <Accueil identite={outils.identite} bind:fraction bind:mesure signaler={outils.signaler} />
    {/if}
  {/snippet}
</Fenetre>
