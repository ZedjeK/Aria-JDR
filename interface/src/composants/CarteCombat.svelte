<!--
  La carte du combat à pied, au-dessus du journal pendant un combat : les obstacles, les pions de chaque camp, celui
  dont c'est le tour, en cyan les cases que le joueur peut atteindre, et les destinations du menu « Où vas-tu ? »
  numérotées. Elle ne décide rien : cliquer sur une destination choisit l'option du même numéro dans le menu.
-->
<script lang="ts">
  import {
    MOTS,
    boite,
    cases,
    centre,
    formePion,
    hexagone,
    legende,
    pions,
    type VueCombat,
  } from '../lib/combat';
  import { habillageDe } from '../lib/carte';
  import '../lib/habillages.css';

  interface Props {
    vue: VueCombat;
    /** Le titre du menu qui attend le joueur, s'il y en a un. */
    menuOuvert: string | null;
    /** Répond au menu par le numéro d'une destination. */
    choisir: (numero: number) => void;
    /** L'habillage choisi dans les réglages du jeu (« genre » : celui du genre de la campagne). */
    reglage?: string;
  }

  let { vue, menuOuvert, choisir, reglage = 'genre' }: Props = $props();

  const habillage = $derived(habillageDe(null, reglage === 'genre' ? (vue.habillage ?? 'neon') : reglage));
  const toutes = $derived(cases(vue));
  const tous = $derived(pions(vue.combattants));
  const cliquables = $derived(menuOuvert !== null && menuOuvert === vue.menu);

  function touche(evenement: KeyboardEvent, numero: number) {
    if (evenement.key === 'Enter' || evenement.key === ' ') {
      evenement.preventDefault();
      choisir(numero);
    }
  }
</script>

<div class="combat habillee" data-habillage={habillage}>
  <p class="titre">Round {vue.round} : {vue.lieu || 'combat'} ({vue.decor})</p>
  <!-- Un groupe, pas une image : un lecteur d'écran ne verrait pas les destinations, qui sont des boutons. -->
  <svg viewBox={boite(vue.largeur, vue.hauteur)} role="group" aria-label="La carte du combat">
    {#each toutes as c (c.cle)}
      <polygon
        points={hexagone(c.colonne, c.ligne)}
        class={`hex${c.terrain ? ` hex-${c.terrain}` : ''}`}
        class:hex-atteignable={c.atteignable}
      >
        {#if c.terrain}<title>{MOTS[c.terrain]}</title>{/if}
      </polygon>
    {/each}
    {#each vue.destinations as d (d.numero)}
      {@const [x, y] = centre(d.colonne, d.ligne)}
      {#if cliquables}
        <g
          class="destination cliquable"
          role="button"
          tabindex="0"
          aria-label={`${d.numero}. ${d.libelle}`}
          onclick={() => choisir(d.numero)}
          onkeydown={(e) => touche(e, d.numero)}
        >
          <polygon points={hexagone(d.colonne, d.ligne)} class="hex-destination" />
          <text {x} y={y + 0.32} text-anchor="middle" class="numero">{d.numero}</text>
          <title>{d.numero}. {d.libelle}</title>
        </g>
      {:else}
        <g class="destination">
          <polygon points={hexagone(d.colonne, d.ligne)} class="hex-destination" />
          <text {x} y={y + 0.32} text-anchor="middle" class="numero">{d.numero}</text>
          <title>{d.numero}. {d.libelle}</title>
        </g>
      {/if}
    {/each}
    {#each tous as { cle, repere, combattant: c } (cle)}
      {@const [x, y] = centre(c.colonne, c.ligne)}
      {@const p = formePion(x, y, c.camp, habillage)}
      <g class={`jeton ${c.camp}`} class:a-terre={!c.debout}>
        {#if c.actif}<circle cx={x} cy={y} r="0.9" class="actif" />{/if}
        {#if p.forme === 'polygone'}
          <polygon points={p.points} class="pion" />
        {:else if p.forme === 'rect'}
          <rect x={p.x} y={p.y} width={p.largeur} height={p.hauteur} class="pion" />
        {:else}
          <circle cx={p.x} cy={p.y} r={p.r} class="pion" />
        {/if}
        <text {x} y={y + 0.26} text-anchor="middle" class="initiales">{repere}</text>
        <title>{c.nom} : {c.pv ? `${c.pv} PV, ` : ''}{c.etat}</title>
      </g>
    {/each}
  </svg>
  <ul class="liste">
    {#each tous as { cle, repere, combattant: c } (cle)}
      <li class={c.camp} class:en-jeu={c.actif}><span class="pastille"></span><span>{legende(c, repere)}</span></li>
    {/each}
  </ul>
</div>

<style>
  .combat {
    margin-bottom: 0.75rem;
    font-family: var(--c-police);
  }
  .titre {
    margin: 0 0 0.4rem;
    color: var(--c-texte, var(--texte));
    font-weight: 600;
  }
  svg {
    display: block;
    width: 100%;
    height: auto;
    max-height: 46vh;
    background: var(--c-fond);
    border: 1px solid var(--ligne);
  }
  .hex {
    fill: var(--c-sol);
    stroke: var(--c-trait);
    stroke-width: 0.05;
  }
  .hex-bas {
    fill: var(--c-bas);
  }
  .hex-blinde {
    fill: var(--c-blinde);
  }
  .hex-plein {
    fill: var(--c-plein);
  }
  .hex-difficile {
    fill: var(--c-difficile);
    stroke-dasharray: 0.12 0.12;
  }
  .hex-atteignable {
    fill: var(--c-atteignable);
  }
  .hex-atteignable.hex-difficile {
    fill: var(--c-difficile);
    stroke: var(--c-joueur);
  }
  .hex-destination {
    fill: none;
    stroke: var(--c-destination);
    stroke-width: 0.12;
  }
  .numero {
    fill: var(--c-destination);
    font: 700 0.9px var(--c-police);
    pointer-events: none;
  }
  .destination.cliquable {
    cursor: pointer;
  }
  .destination.cliquable .hex-destination {
    pointer-events: all;
  }
  .destination.cliquable:hover .hex-destination,
  .destination.cliquable:focus-visible .hex-destination {
    fill: var(--c-atteignable);
    stroke-width: 0.2;
  }
  .destination:focus-visible {
    outline: none;
  }
  .pion {
    stroke: var(--c-fond);
    stroke-width: 0.1;
  }
  .jeton.joueur .pion {
    fill: var(--c-joueur);
  }
  .jeton.allie .pion {
    fill: var(--c-allie);
  }
  .jeton.ennemi .pion {
    fill: var(--c-ennemi);
  }
  .jeton.a-terre {
    opacity: 0.45;
  }
  .actif {
    fill: none;
    stroke: var(--c-actif);
    stroke-width: 0.12;
  }
  .initiales {
    fill: var(--c-initiales, var(--c-fond));
    font: 700 0.72px var(--c-police);
    pointer-events: none;
  }
  /* Néon : des pions sombres cernés de leur couleur, les initiales dans cette couleur. */
  .combat[data-habillage='neon'] .pion {
    fill: var(--c-fond);
    stroke-width: 0.14;
  }
  .combat[data-habillage='neon'] .jeton.joueur .pion {
    stroke: var(--c-joueur);
  }
  .combat[data-habillage='neon'] .jeton.allie .pion {
    stroke: var(--c-allie);
  }
  .combat[data-habillage='neon'] .jeton.ennemi .pion {
    stroke: var(--c-ennemi);
  }
  .combat[data-habillage='neon'] .jeton.joueur .initiales {
    fill: var(--c-joueur);
  }
  .combat[data-habillage='neon'] .jeton.allie .initiales {
    fill: var(--c-allie);
  }
  .combat[data-habillage='neon'] .jeton.ennemi .initiales {
    fill: var(--c-ennemi);
  }
  .liste {
    list-style: none;
    margin: 0.4rem 0;
    padding: 0;
    display: flex;
    flex-wrap: wrap;
    gap: 0.25rem 1rem;
    font-size: 0.8rem;
    color: var(--texte-2);
  }
  .liste li {
    display: flex;
    align-items: center;
    gap: 0.4rem;
  }
  .liste li.en-jeu {
    color: var(--texte);
  }
  .pastille {
    display: inline-block;
    width: 0.6rem;
    height: 0.6rem;
    border-radius: 50%;
  }
  .joueur .pastille {
    background: var(--c-joueur);
  }
  .allie .pastille {
    background: var(--c-allie);
  }
  .ennemi .pastille {
    background: var(--c-ennemi);
  }
</style>
