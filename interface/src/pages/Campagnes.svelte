<!--
  Les campagnes : leur univers, le ton, le personnage et où il en est. Une campagne mise à la corbeille n'est pas
  effacée : elle se restaure, jusqu'à ce qu'on vide la corbeille (définitif, après confirmation).
-->
<script lang="ts">
  import { ASavoir, Bouton, Dialogue, Panneau, messageErreur } from 'aria-interface';
  import {
    jeterCampagne,
    listerCampagnes,
    listerCorbeille,
    restaurerCampagne,
    viderCorbeille,
    type DescriptionCampagne,
    type Jetee,
  } from '../api';

  interface Props {
    signaler: (texte: string, erreur?: boolean) => void;
  }

  let { signaler }: Props = $props();

  let campagnes = $state.raw<DescriptionCampagne[] | null>(null);
  let corbeille = $state.raw<Jetee[]>([]);
  let aVider = $state(false);
  let occupe = $state(false);

  const ETATS: Record<string, string> = {
    'en-cours': 'en cours',
    terminee: 'terminée',
    mort: 'personnage mort',
    'a-finir': 'à finir',
  };

  async function rafraichir() {
    try {
      [campagnes, corbeille] = await Promise.all([listerCampagnes(), listerCorbeille()]);
    } catch (e) {
      signaler(messageErreur(e), true);
    }
  }

  $effect(() => {
    void rafraichir();
  });

  async function agir(action: () => Promise<unknown>, reussite: string) {
    occupe = true;
    try {
      await action();
      signaler(reussite);
      await rafraichir();
    } catch (e) {
      signaler(messageErreur(e), true);
    } finally {
      occupe = false;
    }
  }

  const jeter = (nom: string) => agir(() => jeterCampagne(nom), `« ${nom} » est dans la corbeille.`);
  const restaurer = (j: Jetee) => agir(() => restaurerCampagne(j.id), `« ${j.nom} » est restaurée.`);

  async function vider() {
    aVider = false;
    await agir(() => viderCorbeille(true), 'La corbeille est vidée.');
  }
</script>

<div class="page">
  <ASavoir>
    Tes campagnes sont dans le dossier de données du jeu. Mettre une campagne à la corbeille ne l'efface pas : elle
    se restaure tant que la corbeille n'est pas vidée. On commence ou on reprend une campagne dans la page Partie.
  </ASavoir>

  <Panneau titre="Campagnes">
    {#if campagnes === null}
      <p class="note">Lecture des campagnes…</p>
    {:else if campagnes.length === 0}
      <p class="note">Aucune campagne pour l'instant.</p>
    {:else}
      <ul class="liste">
        {#each campagnes as c (c.nom)}
          <li>
            <div>
              <strong>{c.nom}</strong>
              {#if c.lisible}
                <span class="detail">
                  {c.univers} · {c.genre} · {c.ton}{c.magie ? ' · magie' : ''}
                  {#if c.personnage}· {c.personnage.nom} ({c.personnage.parcours}){/if}
                  · {ETATS[c.etat] ?? c.etat} : {c.etape}
                </span>
              {:else}
                <span class="detail erreur">illisible ({c.erreur})</span>
              {/if}
            </div>
            <Bouton genre="discret" petit desactive={occupe} onclick={() => void jeter(c.nom)}>
              Mettre à la corbeille
            </Bouton>
          </li>
        {/each}
      </ul>
    {/if}
  </Panneau>

  <Panneau titre="Corbeille">
    {#if corbeille.length === 0}
      <p class="note">La corbeille est vide.</p>
    {:else}
      <ul class="liste">
        {#each corbeille as j (j.id)}
          <li>
            <div><strong>{j.nom}</strong> <span class="detail">{j.date}</span></div>
            <Bouton petit desactive={occupe} onclick={() => void restaurer(j)}>Restaurer</Bouton>
          </li>
        {/each}
      </ul>
      <Bouton genre="discret" desactive={occupe} onclick={() => (aVider = true)}>Vider la corbeille</Bouton>
    {/if}
  </Panneau>
</div>

{#if aVider}
  <Dialogue titre="Vider la corbeille" fermer={() => (aVider = false)}>
    <p>
      Les {corbeille.length} campagne(s) de la corbeille seront effacées pour de bon : on ne pourra plus les
      restaurer.
    </p>
    {#snippet pied()}
      <Bouton genre="discret" onclick={() => (aVider = false)}>Annuler</Bouton>
      <Bouton genre="principal" onclick={vider}>Vider la corbeille</Bouton>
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
    margin: 0 0 0.75rem;
    padding: 0;
    display: grid;
    gap: 0.5rem;
  }
  .liste li {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 1rem;
    border-bottom: 1px solid var(--ligne);
    padding-bottom: 0.5rem;
  }
  .detail {
    display: block;
    color: var(--texte-2);
    font-size: 0.85rem;
  }
  .erreur {
    color: var(--rouge);
  }
  .note {
    color: var(--texte-2);
  }
</style>
