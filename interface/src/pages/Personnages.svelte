<!--
  Les personnages préparés à l'avance, hors campagne : on les prend en commençant une campagne du même genre. Celui
  qui vient avec le jeu ne se supprime pas ; supprimer un autre est définitif, après confirmation.
-->
<script lang="ts">
  import { ASavoir, Bouton, Dialogue, Panneau, messageErreur } from 'aria-interface';
  import { listerPersonnages, supprimerPersonnage, type DescriptionPersonnage } from '../api';
  import NouveauPersonnage from '../dialogues/NouveauPersonnage.svelte';

  interface Props {
    signaler: (texte: string, erreur?: boolean) => void;
    /** Ouvre une autre page du menu. */
    ouvrir: (page: string) => boolean;
  }

  let { signaler, ouvrir }: Props = $props();

  let personnages = $state.raw<DescriptionPersonnage[] | null>(null);
  let aSupprimer = $state<DescriptionPersonnage | null>(null);
  let creation = $state(false);
  let occupe = $state(false);

  async function rafraichir() {
    try {
      personnages = await listerPersonnages();
    } catch (e) {
      signaler(messageErreur(e), true);
    }
  }

  $effect(() => {
    void rafraichir();
  });

  async function supprimer() {
    const p = aSupprimer;
    aSupprimer = null;
    if (!p) return;
    occupe = true;
    try {
      const nom = await supprimerPersonnage(p.id);
      signaler(`${nom} est supprimé.`);
      await rafraichir();
    } catch (e) {
      signaler(messageErreur(e), true);
    } finally {
      occupe = false;
    }
  }

  function creee() {
    creation = false;
    ouvrir('partie');
  }
</script>

<div class="page">
  <ASavoir>
    Les personnages préparés à l'avance, hors campagne : tu les prends en commençant une campagne du même genre.
  </ASavoir>

  <Panneau titre="Personnages">
    {#if personnages === null}
      <p class="note">Lecture des personnages…</p>
    {:else}
      <ul class="liste">
        {#each personnages as p (p.id)}
          <li>
            <div>
              <strong>{p.nom}</strong>
              <span class="detail">{p.parcours} · {p.genre} · {p.cran}{p.livre ? ' · livré avec le jeu' : ''}</span>
            </div>
            {#if !p.livre}
              <Bouton genre="discret" petit desactive={occupe} onclick={() => (aSupprimer = p)}>Supprimer</Bouton>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    <Bouton genre="principal" desactive={occupe} onclick={() => (creation = true)}>Créer un personnage</Bouton>
  </Panneau>
</div>

{#if creation}
  <NouveauPersonnage fermer={() => (creation = false)} demarree={creee} />
{/if}

{#if aSupprimer}
  <Dialogue titre="Supprimer un personnage" fermer={() => (aSupprimer = null)}>
    <p>Supprimer {aSupprimer.nom} pour de bon ? C'est définitif.</p>
    {#snippet pied()}
      <Bouton genre="discret" onclick={() => (aSupprimer = null)}>Annuler</Bouton>
      <Bouton genre="principal" onclick={() => void supprimer()}>Supprimer</Bouton>
    {/snippet}
  </Dialogue>
{/if}

<style>
  .page {
    display: grid;
    gap: 1rem;
  }
  .liste {
    list-style: none;
    padding: 0;
    margin: 0 0 0.75rem;
    display: grid;
    gap: 0.5rem;
  }
  .liste li {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
  }
  .detail,
  .note {
    color: var(--texte-2);
    margin-left: 0.4rem;
  }
</style>
