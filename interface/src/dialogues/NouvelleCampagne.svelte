<!--
  Nouvelle campagne : son nom, son genre, son cadre (écrit par le joueur, ou proposé par le MJ) et son ton, son type,
  puis le personnage (créé pour la campagne, ou pris parmi les personnages prêts du genre). La partie démarre ensuite
  dans la page Partie : univers, personnage et amorce.
-->
<script lang="ts">
  import { Bouton, Dialogue, messageErreur } from 'aria-interface';
  import { nouvelleCampagne, optionsCreation, type DemandeNouvelle, type OptionsCreation } from '../api';

  interface Props {
    fermer: () => void;
    demarree: () => void;
  }

  let { fermer, demarree }: Props = $props();

  let options = $state.raw<OptionsCreation | null>(null);
  let erreur = $state('');
  let occupe = $state(false);
  let demande = $state<DemandeNouvelle>({
    nom: '',
    genre: 'Cyberpunk',
    univers: '',
    cadre: '',
    annee: null,
    surprendsMoi: false,
    ton: 'standard',
    magie: false,
    type: 'standard',
    personnage: '',
    cran: 'débutant',
  });

  const genre = $derived(options?.genres.find((g) => g.nom === demande.genre));
  const type = $derived(options?.types.find((t) => t.nom === demande.type));

  $effect(() => {
    void (async () => {
      try {
        const o = await optionsCreation();
        options = o;
        const premier = o.genres.find((g) => g.complet) ?? o.genres[0];
        if (premier) choisirGenre(premier.nom);
        choisirType(o.typeStandard);
      } catch (e) {
        erreur = messageErreur(e);
      }
    })();
  });

  function choisirGenre(nom: string) {
    demande.genre = nom;
    const g = options?.genres.find((x) => x.nom === nom);
    if (g) demande.ton = g.ton;
    demande.personnage = '';
  }

  function choisirType(nom: string) {
    demande.type = nom;
    const t = options?.types.find((x) => x.nom === nom);
    if (t) demande.cran = t.cran;
  }

  async function commencer() {
    erreur = '';
    occupe = true;
    try {
      await nouvelleCampagne($state.snapshot(demande));
      demarree();
    } catch (e) {
      erreur = messageErreur(e);
    } finally {
      occupe = false;
    }
  }
</script>

<Dialogue titre="Nouvelle campagne" {fermer}>
  {#if options}
    <form class="formulaire" onsubmit={(e) => (e.preventDefault(), void commencer())}>
      <label>
        Nom de la campagne
        <input type="text" bind:value={demande.nom} required maxlength="40" autocomplete="off" />
      </label>
      <p class="note">Des lettres sans accent, des chiffres et des tirets, 40 caractères au plus.</p>
      <label>
        Genre
        <select value={demande.genre} onchange={(e) => choisirGenre(e.currentTarget.value)}>
          {#each options.genres as g (g.nom)}
            <option value={g.nom}>{g.complet ? g.nom : `${g.nom} (contenu encore léger)`}</option>
          {/each}
        </select>
      </label>
      <label class="ligne">
        <input type="checkbox" bind:checked={demande.surprendsMoi} /> Le MJ propose le nom et le cadre
      </label>
      {#if !demande.surprendsMoi}
        <label>
          Nom de l'univers
          <input type="text" bind:value={demande.univers} autocomplete="off" placeholder="vide : celui du genre" />
        </label>
        <label>Cadre, en une phrase <input type="text" bind:value={demande.cadre} autocomplete="off" /></label>
        <label>
          Année du cadre
          <input type="number" bind:value={demande.annee} placeholder="vide : le MJ la déduit" />
        </label>
      {/if}
      <label>
        Ton
        <select bind:value={demande.ton}>
          {#each options.tons as t (t)}<option value={t}>{t}</option>{/each}
        </select>
      </label>
      {#if genre?.magieAuChoix}
        <label class="ligne"><input type="checkbox" bind:checked={demande.magie} /> Avec de la magie</label>
      {/if}
      <label>
        Type de campagne
        <select value={demande.type} onchange={(e) => choisirType(e.currentTarget.value)}>
          {#each options.types as t (t.nom)}<option value={t.nom}>{t.nom}</option>{/each}
        </select>
      </label>
      {#if type}<p class="note">{type.description}</p>{/if}
      <label>
        Personnage
        <select bind:value={demande.personnage}>
          <option value="">Le créer pour cette campagne</option>
          {#each genre?.personnages ?? [] as p (p.id)}<option value={p.id}>{p.titre}</option>{/each}
        </select>
      </label>
      {#if demande.personnage === ''}
        <label>
          Expérience de départ
          <select bind:value={demande.cran}>
            {#each options.crans as c (c)}<option value={c}>{c}</option>{/each}
          </select>
        </label>
      {/if}
    </form>
  {:else if !erreur}
    <p class="note">Lecture des choix…</p>
  {/if}
  {#if erreur}<p class="erreur" role="status">{erreur}</p>{/if}
  {#snippet pied()}
    <Bouton genre="discret" onclick={fermer}>Annuler</Bouton>
    <Bouton genre="principal" desactive={occupe || !options || !demande.nom.trim()} onclick={() => void commencer()}>
      Commencer
    </Bouton>
  {/snippet}
</Dialogue>

<style>
  .formulaire {
    display: grid;
    gap: 0.5rem;
    min-width: min(32rem, 80vw);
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
  input[type='text'],
  input[type='number'],
  select {
    background: var(--fond);
    color: var(--texte);
    border: 1px solid var(--ligne);
    padding: 0.35rem;
    font: inherit;
  }
  /* Le socle donne aux nombres une largeur de cinq chiffres : le texte d'aide y serait coupé
     (ZedjeK/Aria-Modele#525). */
  input[type='number'] {
    width: 100%;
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
