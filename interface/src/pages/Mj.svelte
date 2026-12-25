<!--
  Le MJ de ce PC : le modèle retenu par la qualification, son budget de réflexion, et si le serveur llama est là.
  Sans MJ qualifié, aucune partie ne démarre.
-->
<script lang="ts">
  import { ASavoir, Bouton, Dialogue, Panneau, messageErreur } from 'aria-interface';
  import { etatMj, qualifierMj, type EtatMj } from '../api';

  interface Props {
    signaler: (texte: string, erreur?: boolean) => void;
    /** Ouvre une autre page du menu. */
    ouvrir: (page: string) => boolean;
  }

  let { signaler, ouvrir }: Props = $props();

  let mj = $state.raw<EtatMj | null>(null);
  let aConfirmer = $state(false);

  async function qualifier() {
    aConfirmer = false;
    try {
      await qualifierMj();
      ouvrir('partie');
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
      {#if mj.moteurPresent}
        <p class="note">Serveur llama : présent ({mj.moteur}).</p>
      {:else}
        <p class="erreur">Serveur llama : introuvable. Range-le ici : {mj.moteur}</p>
      {/if}
      <Bouton genre={mj.qualifie ? 'secondaire' : 'principal'} desactive={!mj.moteurPresent} onclick={() => (aConfirmer = true)}>
        {mj.qualifie ? 'Requalifier le MJ' : 'Qualifier le MJ'}
      </Bouton>
    {/if}
  </Panneau>

  {#if mj}
    <Panneau titre="Les modèles acceptés">
      <p class="note">
        Du meilleur au plus léger. Le jeu ne voit que ces fichiers, sous ce nom exact, dans {mj.dossierModeles}. La
        qualification garde le premier qui tient sur ta carte graphique et passe le banc.
      </p>
      <ul class="modeles">
        {#each mj.modeles as m (m.fichier)}
          <li class:present={m.present}>
            <strong>{m.nom}</strong> <code>{m.fichier}</code> : {m.present ? 'présent' : 'absent'}
          </li>
        {/each}
      </ul>
    </Panneau>
  {/if}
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
  .modeles {
    list-style: none;
    margin: 0.75rem 0 0;
    padding: 0;
    display: grid;
    gap: 0.4rem;
    color: var(--texte-2);
  }
  .modeles .present {
    color: var(--texte);
  }
</style>
