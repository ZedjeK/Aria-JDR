<!--
  La carte de la campagne en cours : un point par quartier, coloré par la faction qui le tient, les districts en
  halo, un anneau cyan là où est le joueur, un anneau orange sur les quartiers disputés. Un clic donne la fiche du
  quartier, et « S'y rendre » écrit à la place du joueur « Je me rends à… » dans la partie, pour un quartier voisin.
  Rien de ce que le MJ ou le joueur ont écrit n'entre dans du HTML : du texte seulement.
-->
<script lang="ts">
  import { ASavoir, Bouton, Panneau, messageErreur } from 'aria-interface';
  import { cartePartie, etatPartie, lireReglagesJeu, repondrePartie } from '../api';
  import {
    SANS_COULEUR,
    couleurs,
    habillageDe,
    halos,
    liens,
    lireVue,
    nomCourt,
    raisonDeNePasYAller,
    rayon,
    type VueCarte,
  } from '../lib/carte';
  import '../lib/habillages.css';

  interface Props {
    signaler: (texte: string, erreur?: boolean) => void;
    /** Ouvre une autre page du menu. */
    ouvrir: (page: string) => boolean;
  }

  let { signaler, ouvrir }: Props = $props();

  let vue = $state.raw<VueCarte | null>(null);
  let choisi = $state('');
  let peutEcrire = $state(false);
  let visible = $state(!document.hidden);

  $effect(() => {
    const surVisibilite = () => (visible = !document.hidden);
    document.addEventListener('visibilitychange', surVisibilite);
    return () => document.removeEventListener('visibilitychange', surVisibilite);
  });

  /** L'habillage choisi dans les réglages du jeu (« genre » : celui du genre de la campagne). */
  let reglage = $state('genre');
  const habillage = $derived(habillageDe(vue, reglage));
  const teinte = $derived(vue ? couleurs(vue, habillage) : {});
  const lesHalos = $derived(vue ? halos(vue, teinte) : []);
  const lesLiens = $derived(vue ? liens(vue) : []);
  const quartiers = $derived(vue ? Object.entries(vue.quartiers) : []);
  const factions = $derived(vue ? Object.entries(vue.factions).sort(([a], [b]) => a.localeCompare(b)) : []);
  const fiche = $derived(vue?.quartiers[choisi]);
  const raison = $derived(vue && fiche ? raisonDeNePasYAller(vue, choisi, peutEcrire) : '');

  // La carte suit la partie : relue toutes les deux secondes tant que la page est ouverte.
  $effect(() => {
    let vivant = true;
    const lire = async () => {
      try {
        const nouvelle = lireVue(await cartePartie());
        const etat = await etatPartie();
        if (!vivant) return;
        peutEcrire = etat.actif && etat.attend !== null && etat.attend.trim() === '>';
        if (JSON.stringify(nouvelle) !== JSON.stringify(vue)) {
          const iciAvant = vue?.ici;
          vue = nouvelle;
          // Le joueur a bougé : la carte le suit.
          if (nouvelle && (nouvelle.ici !== iciAvant || !nouvelle.quartiers[choisi])) choisi = nouvelle.ici;
        }
      } catch {
        // La carte attend la prochaine lecture.
      }
    };
    void lireReglagesJeu()
      .then((r) => {
        if (vivant) reglage = r.cartes.habillage;
      })
      .catch(() => {});
    void lire();
    const minuteur = setInterval(() => {
      if (!document.hidden) void lire();
    }, 2000);
    return () => {
      vivant = false;
      clearInterval(minuteur);
    };
  });

  function choisir(nom: string) {
    choisi = nom;
  }

  function touche(evenement: KeyboardEvent, nom: string) {
    if (evenement.key === 'Enter' || evenement.key === ' ') {
      evenement.preventDefault();
      choisir(nom);
    }
  }

  async function syRendre() {
    if (!fiche || raison) return;
    try {
      await repondrePartie(`Je me rends ${fiche.pour_y_aller}.`);
      ouvrir('partie');
    } catch (e) {
      signaler(messageErreur(e), true);
    }
  }
</script>

<div class="page">
  <ASavoir>
    La carte montre ce que ton personnage sait : qui tient quoi, les chefs, sa réputation, et les lieux des quartiers
    qu'il a visités. C'est le MJ qui joue le déplacement, avec le temps et les rencontres qui vont avec.
  </ASavoir>

  {#if vue === null}
    <Panneau titre="Carte">
      <p class="note">Pas de carte : aucune campagne n'est ouverte, ou cette campagne n'a pas de monde.</p>
    </Panneau>
  {:else}
    <div class="corps habillee" class:cachee={!visible} data-habillage={habillage}>
      <!-- Un groupe, pas une image : un lecteur d'écran ne verrait pas les quartiers, qui sont des boutons. -->
      <svg viewBox="0 0 100 100" role="group" aria-label="La carte de la campagne">
        {#each lesHalos as h (h.nom)}
          <circle
            cx={h.x}
            cy={h.y}
            r={h.rayon}
            fill={h.couleur}
            fill-opacity="0.07"
            stroke={h.couleur}
            stroke-opacity="0.35"
            stroke-dasharray="1.5 1.5"
            stroke-width="0.3"
          />
          <text x={h.xNom} y={h.yNom} class="district" class:guerre={h.guerre} text-anchor={h.ancre}>{h.nom}</text>
        {/each}
        {#each lesLiens as l (l.cle)}
          <line x1={l.x1} y1={l.y1} x2={l.x2} y2={l.y2} class="lien" />
        {/each}
        {#each quartiers as [nom, q] (nom)}
          {@const r = rayon(q)}
          <g
            class="quartier"
            class:choisi={nom === choisi}
            role="button"
            tabindex="0"
            aria-label={`${nom}, tenu par ${q.maitre}${q.dispute ? ', disputé' : ''}${nom === vue.ici ? ', tu es ici' : ''}`}
            onclick={() => choisir(nom)}
            onkeydown={(e) => touche(e, nom)}
          >
            {#if nom === vue.ici}<circle cx={q.x} cy={q.y} r={r + 2.3} class="ici" />{/if}
            {#if q.dispute}<circle cx={q.x} cy={q.y} r={r + 1.2} class="dispute" />{/if}
            <circle cx={q.x} cy={q.y} {r} fill={teinte[q.maitre] ?? SANS_COULEUR} class="point" />
            <text x={q.x} y={q.y + r + 3.2} class="nom" text-anchor="middle">{nomCourt(nom, nom === choisi)}</text>
            <title>{nom} : {q.maitre}</title>
          </g>
        {/each}
      </svg>

      <div class="cote">
        <Panneau titre="Les factions">
          <ul class="factions">
            {#each factions as [nom, f] (nom)}
              <li>
                <span class="pastille" style:background={teinte[nom]}></span>
                <span>{nom} ({f.type}, {f.quartiers} quartier{f.quartiers > 1 ? 's' : ''}) : {f.reputation}</span>
              </li>
            {/each}
          </ul>
        </Panneau>

        {#if fiche}
          {@const f = vue.factions[fiche.maitre]}
          <Panneau titre={choisi} accentue>
            <p>{fiche.district}{choisi === vue.ici ? ' — tu es ici' : ''}</p>
            <p>
              Tenu par {fiche.maitre}{f ? ` (${f.type}), chef : ${f.chef}` : ''}. Contrôle {fiche.controle}/10{fiche.dispute
                ? ', disputé'
                : ''}.
            </p>
            {#if f}<p>Toi : {f.reputation}.</p>{/if}
            <p>Voisins : {fiche.voisins.join(', ')}.</p>
            {#if fiche.visite}
              <p>
                {fiche.lieux.length
                  ? `Lieux : ${fiche.lieux.map((l) => `${l.nom} (${l.tenancier})`).join(', ')}.`
                  : 'Aucun lieu connu ici.'}
              </p>
            {:else}
              <p class="note">Tu n'es pas encore passé par là.</p>
            {/if}
            <Bouton genre="principal" desactive={!!raison} onclick={syRendre}>S'y rendre</Bouton>
            {#if raison}<p class="note">{raison}</p>{/if}
          </Panneau>
        {/if}
      </div>
    </div>
  {/if}
</div>

<style>
  .page {
    display: grid;
    gap: 1rem;
  }
  .corps {
    display: grid;
    grid-template-columns: minmax(0, 1.4fr) minmax(220px, 1fr);
    gap: 1rem;
  }
  svg {
    width: 100%;
    height: auto;
    aspect-ratio: 1;
    background: var(--k-fond);
    border: 1px solid var(--ligne);
    font-family: var(--k-police);
  }
  .cote {
    display: grid;
    gap: 1rem;
    align-content: start;
  }
  .lien {
    stroke: var(--k-lien);
    stroke-width: 0.45;
  }
  .district {
    fill: var(--k-district);
    font-size: 2.6px;
    letter-spacing: 0.08em;
    text-transform: uppercase;
  }
  .district.guerre {
    fill: var(--k-guerre);
  }
  .nom {
    fill: var(--k-nom);
    font-size: 2.4px;
    paint-order: stroke;
    stroke: var(--k-fond);
    stroke-width: 0.7px;
  }
  .quartier {
    cursor: pointer;
  }
  .quartier:hover .point,
  .quartier.choisi .point {
    stroke: var(--k-nom);
    stroke-width: 0.5;
  }
  .quartier:focus-visible {
    outline: none;
  }
  .quartier:focus-visible .point {
    stroke: var(--ambre);
    stroke-width: 0.8;
  }
  .ici {
    fill: none;
    stroke: var(--k-ici);
    stroke-width: 0.5;
  }
  .dispute {
    fill: none;
    stroke: var(--k-dispute);
    stroke-width: 0.5;
    stroke-dasharray: 1 0.8;
    animation: tourne 6s linear infinite;
  }
  @keyframes tourne {
    to {
      stroke-dashoffset: -7.2;
    }
  }
  .cachee .dispute {
    animation-play-state: paused;
  }
  @media (prefers-reduced-motion: reduce) {
    .dispute {
      animation: none;
    }
  }
  .factions {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 0.25rem;
  }
  .factions li {
    display: flex;
    align-items: baseline;
    gap: 0.5rem;
  }
  .pastille {
    display: inline-block;
    width: 0.7rem;
    height: 0.7rem;
    border-radius: 50%;
  }
  .note {
    color: var(--texte-2);
  }
  @media (max-width: 760px) {
    .corps {
      grid-template-columns: 1fr;
    }
  }
</style>
