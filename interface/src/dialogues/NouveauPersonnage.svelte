<!--
  Nouveau personnage prêt : son genre et son expérience. La création se joue ensuite dans la page Partie ; le
  personnage rangé se choisit en lançant une nouvelle campagne du même genre.
-->
<script lang="ts">
  import { Bouton, Dialogue, messageErreur } from 'aria-interface';
  import { nouveauPersonnage, optionsCreation, type OptionsCreation } from '../api';

  interface Props {
    fermer: () => void;
    demarree: () => void;
  }

  let { fermer, demarree }: Props = $props();

  let options = $state.raw<OptionsCreation | null>(null);
  let genre = $state('Cyberpunk');
  let cran = $state('débutant');
  let avecMj = $state(false);
  let erreur = $state('');
  let occupe = $state(false);

  $effect(() => {
    void (async () => {
      try {
        const o = await optionsCreation();
        options = o;
        genre = (o.genres.find((g) => g.complet) ?? o.genres[0])?.nom ?? genre;
        cran = o.crans[0] ?? cran;
      } catch (e) {
        erreur = messageErreur(e);
      }
    })();
  });

  async function creer() {
    erreur = '';
    occupe = true;
    try {
      await nouveauPersonnage(genre, cran, avecMj);
      demarree();
    } catch (e) {
      erreur = messageErreur(e);
    } finally {
      occupe = false;
    }
  }
</script>

<Dialogue titre="Nouveau personnage" {fermer}>
  {#if options}
    <form class="formulaire" onsubmit={(e) => (e.preventDefault(), void creer())}>
      <label>
        Genre
        <select bind:value={genre}>
          {#each options.genres as g (g.nom)}
            <option value={g.nom}>{g.complet ? g.nom : `${g.nom} (contenu encore léger)`}</option>
          {/each}
        </select>
      </label>
      <label>
        Expérience de départ
        <select bind:value={cran}>
          {#each options.crans as c (c)}<option value={c}>{c}</option>{/each}
        </select>
      </label>
      <label class="ligne">
        <input type="checkbox" bind:checked={avecMj} /> Le MJ propose le nom et la personnalité (charge le MJ)
      </label>
      <p class="note">
        {avecMj ? 'Le MJ propose' : 'Tu donnes'} son nom et sa personnalité, puis tu choisis ses compétences et son
        équipement.
      </p>
    </form>
  {:else if !erreur}
    <p class="note">Lecture des choix…</p>
  {/if}
  {#if erreur}<p class="erreur" role="status">{erreur}</p>{/if}
  {#snippet pied()}
    <Bouton genre="discret" onclick={fermer}>Annuler</Bouton>
    <Bouton genre="principal" desactive={occupe || !options} onclick={() => void creer()}>Créer</Bouton>
  {/snippet}
</Dialogue>

<style>
  .formulaire {
    display: grid;
    gap: 0.5rem;
    min-width: min(28rem, 80vw);
  }
  label {
    display: grid;
    gap: 0.2rem;
  }
  label.ligne {
    display: flex;
    gap: 0.5rem;
    align-items: center;
  }
  select {
    background: var(--fond);
    color: var(--texte);
    border: 1px solid var(--ligne);
    padding: 0.35rem;
    font: inherit;
  }
  .note {
    color: var(--texte-2);
    margin: 0;
    font-size: 0.85rem;
  }
  .erreur {
    color: var(--rouge);
  }
</style>
