<!--
  Les réglages du jeu : le combat à pied (quand le MJ raconte, les PV des ennemis, le choix de sa défense, les
  ennemis choisis par le LLM) et l'habillage des cartes. Le fond animé et les mises à jour sont dans Paramètres.
-->
<script lang="ts">
  import { ASavoir, Bouton, Panneau, messageErreur } from 'aria-interface';
  import { enregistrerReglagesJeu, lireReglagesJeu, type ReglagesJeu } from '../api';

  interface Props {
    signaler: (texte: string, erreur?: boolean) => void;
  }

  let { signaler }: Props = $props();

  const RECITS = [
    { valeur: 'round', titre: 'À chaque round' },
    { valeur: 'fin', titre: 'À la fin du combat seulement' },
    { valeur: 'aucun', titre: 'Jamais' },
  ];
  const HABILLAGES = [
    { valeur: 'genre', titre: 'Celui du genre de la campagne' },
    { valeur: 'neon', titre: 'Néon' },
    { valeur: 'parchemin', titre: 'Parchemin' },
    { valeur: 'gothique', titre: 'Gothique' },
    { valeur: 'etat-major', titre: 'État-major' },
    { valeur: 'rouille', titre: 'Rouille' },
  ];

  let reglages = $state<ReglagesJeu | null>(null);
  let occupe = $state(false);

  $effect(() => {
    void (async () => {
      try {
        reglages = await lireReglagesJeu();
      } catch (e) {
        signaler(messageErreur(e), true);
      }
    })();
  });

  async function enregistrer(evenement: SubmitEvent) {
    evenement.preventDefault();
    if (!reglages) return;
    occupe = true;
    try {
      reglages = await enregistrerReglagesJeu($state.snapshot(reglages));
      signaler('Réglages du jeu enregistrés.');
    } catch (e) {
      signaler(messageErreur(e), true);
    } finally {
      occupe = false;
    }
  }
</script>

<div class="page">
  <ASavoir>
    Ces réglages valent pour toutes tes campagnes. Le combat à pied est mené par le code ; le MJ ne fait que le
    raconter, quand tu le veux.
  </ASavoir>

  {#if reglages}
    <form onsubmit={enregistrer}>
      <Panneau titre="Combat à pied" accentue>
        <fieldset>
          <legend>Le MJ raconte le combat</legend>
          {#each RECITS as r (r.valeur)}
            <label><input type="radio" bind:group={reglages.combat.recit} value={r.valeur} /> {r.titre}</label>
          {/each}
        </fieldset>
        <label><input type="checkbox" bind:checked={reglages.combat.pvExacts} /> Voir les PV exacts des ennemis</label>
        <label>
          <input type="checkbox" bind:checked={reglages.combat.choisirSaDefense} /> Choisir ma défense à chaque attaque
        </label>
        <label>
          <input type="checkbox" bind:checked={reglages.combat.pnjParLeLlm} /> Laisser le MJ choisir les actions des
          ennemis (essai, plus lent ; le code garde son IA en repli)
        </label>
      </Panneau>

      <Panneau titre="Cartes">
        <label>
          Habillage des cartes
          <select bind:value={reglages.cartes.habillage}>
            {#each HABILLAGES as h (h.valeur)}
              <option value={h.valeur}>{h.titre}</option>
            {/each}
          </select>
        </label>
      </Panneau>

      <div class="actions">
        <Bouton genre="principal" type="submit" desactive={occupe}>Enregistrer</Bouton>
      </div>
    </form>
  {:else}
    <p class="note">Lecture des réglages…</p>
  {/if}
</div>

<style>
  .page,
  form {
    display: grid;
    gap: 1rem;
  }
  fieldset {
    border: none;
    padding: 0;
    margin: 0 0 0.75rem;
    display: grid;
    gap: 0.25rem;
  }
  legend {
    color: var(--cyan);
    margin-bottom: 0.25rem;
  }
  label {
    display: block;
    margin: 0.25rem 0;
  }
  select {
    margin-left: 0.5rem;
    background: var(--fond);
    color: var(--texte);
    border: 1px solid var(--ligne);
    padding: 0.25rem;
    font: inherit;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
  }
  .note {
    color: var(--texte-2);
  }
</style>
