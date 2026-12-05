<!--
  Le MJ de ce PC : le modèle retenu par la qualification, son budget de réflexion, et si le serveur llama est là.
  Sans MJ qualifié, aucune partie ne démarre.
-->
<script lang="ts">
  import { ASavoir, Bouton, Dialogue, Panneau, messageErreur } from 'aria-interface';
  import { etatMj, qualifierMj, type EtatMj } from '../api';

  interface Props {
    signaler: (texte: string, erreur?: boolean) => void;
  }

  let { signaler }: Props = $props();

  let mj = $state.raw<EtatMj | null>(null);
  let aConfirmer = $state(false);

  async function qualifier() {
    aConfirmer = false;
    try {
      await qualifierMj();
      signaler('La qualification a commencé : suis-la dans la page Partie.');
    } catch (e) {
      signaler(messageErreur(e), true);
    }
  }

  $effect(() => {
    void (async () => {
      try {
        mj = await etatMj();
      } catch (e) {
        signaler(messageErreur(e), true);
      }
    })();
  });
</script>

<div class="page">
  <ASavoir>
    Le MJ est un LLM qui tourne sur ta carte graphique, avec le serveur llama (le fork PrismML de llama.cpp). La
    qualification fait jouer au modèle les situations du banc et garde le plus petit budget de réflexion qui passe.
  </ASavoir>

  <Panneau titre="Le MJ de ce PC" accentue={mj?.qualifie ?? false}>
    {#if mj === null}
      <p class="note">Lecture du profil du MJ…</p>
    {:else}
      {#if mj.qualifie}
        <p>Modèle : <strong>{mj.modele}</strong> ({mj.fichier})</p>
        <p>Réflexion : {mj.budgetReflexion} jetons par action ; {mj.budgetGenerateur} pour créer un univers.</p>
      {:else}
        <p>Pas encore de MJ qualifié sur ce PC.</p>
      {/if}
      <p class:note={mj.moteurPresent} class:erreur={!mj.moteurPresent}>
        Serveur llama : {mj.moteurPresent ? 'présent' : 'introuvable'} ({mj.moteur}).
      </p>
      <Bouton genre={mj.qualifie ? 'secondaire' : 'principal'} desactive={!mj.moteurPresent} onclick={() => (aConfirmer = true)}>
        {mj.qualifie ? 'Requalifier le MJ' : 'Qualifier le MJ'}
      </Bouton>
    {/if}
  </Panneau>
</div>

{#if aConfirmer}
  <Dialogue titre="Qualifier le MJ" fermer={() => (aConfirmer = false)}>
    <p>
      Qualifier le MJ prend plus d'une heure et occupe la carte graphique : ne lance rien de lourd pendant ce temps. Le
      MJ actuel reste en place si aucun modèle ne passe, ou si tu interromps la qualification.
    </p>
    {#snippet pied()}
      <Bouton genre="discret" onclick={() => (aConfirmer = false)}>Annuler</Bouton>
      <Bouton genre="principal" onclick={() => void qualifier()}>Qualifier</Bouton>
    {/snippet}
  </Dialogue>
{/if}

<style>
  .page {
    display: grid;
    gap: 1rem;
  }
  .note {
    color: var(--texte-2);
  }
  .erreur {
    color: var(--rouge);
  }
</style>
