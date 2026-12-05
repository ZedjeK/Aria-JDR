<!--
  L'accueil : la promesse du jeu, le MJ de ce PC, par où commencer, et la démo sans MJ (le seul départ qui marche
  sans carte graphique).
-->
<script lang="ts">
  import { ASavoir, Bouton, Panneau, messageErreur, type Identite } from 'aria-interface';
  import { etatMj, jouerDemo, type EtatMj } from '../api';

  interface Props {
    identite: Identite | null;
    signaler: (texte: string, erreur?: boolean) => void;
  }

  let { identite, signaler }: Props = $props();

  let mj = $state.raw<EtatMj | null>(null);
  let occupe = $state(false);

  $effect(() => {
    void (async () => {
      try {
        mj = await etatMj();
      } catch (e) {
        signaler(messageErreur(e), true);
      }
    })();
  });

  async function demo() {
    occupe = true;
    try {
      await jouerDemo();
      signaler('La démo a commencé : elle se joue dans la page Partie.');
    } catch (e) {
      signaler(messageErreur(e), true);
    } finally {
      occupe = false;
    }
  }
</script>

<h1>Aria JDR</h1>
{#if identite}<p class="sous-titre">{identite.promesse}</p>{/if}

<ASavoir>
  Commence ou reprends une campagne dans la page Partie, prépare un personnage dans Personnages. Le MJ se qualifie
  une fois par PC, dans « MJ de ce PC ».
</ASavoir>

<Panneau titre="Le MJ de ce PC" accentue={mj?.qualifie ?? false}>
  {#if mj === null}
    <p class="discret">Lecture du profil du MJ…</p>
  {:else if mj.qualifie}
    <p>MJ retenu sur ce PC : <strong>{mj.modele}</strong>, réflexion {mj.budgetReflexion} jetons.</p>
  {:else if mj.moteurPresent}
    <p>Pas encore de MJ qualifié sur ce PC : aucune campagne ne démarre sans lui. Qualifie-le dans « MJ de ce PC ».</p>
  {:else}
    <p>Le serveur du MJ est introuvable ({mj.moteur}) : sans lui, seule la démo se joue.</p>
  {/if}
</Panneau>

<Panneau titre="La démo, sans MJ">
  <p class="discret">
    Une ruelle de Néo-Tokyo : tu joues Kaito, le Netrunner, contre deux gangers. Les dés sont vraiment aléatoires,
    chaque partie est différente. Elle se joue dans la page Partie.
  </p>
  <div class="actions">
    <Bouton desactive={occupe} onclick={() => void demo()}>Jouer la démo</Bouton>
  </div>
</Panneau>

<style>
  .actions {
    display: flex;
    justify-content: flex-end;
    margin-top: 16px;
  }
</style>
