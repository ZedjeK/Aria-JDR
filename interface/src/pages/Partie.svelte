<!--
  La partie en cours : le journal du MJ et des dés, la saisie du joueur, ou les boutons d'un choix quand le moteur
  en pose un (touches 1 à 9). La page lit les événements de la partie au fil de l'eau ; rien de ce que le MJ ou le
  joueur ont écrit n'entre dans du HTML : du texte seulement.
-->
<script lang="ts">
  import { ASavoir, Bouton, Dialogue, Panneau, messageErreur } from 'aria-interface';
  import {
    arreterPartie,
    combatPartie,
    etatPartie,
    evenementsPartie,
    lireReglagesJeu,
    listerCampagnes,
    repondrePartie,
    reprendreCampagne,
    type DescriptionCampagne,
  } from '../api';
  import CarteCombat from '../composants/CarteCombat.svelte';
  import NouveauPersonnage from '../dialogues/NouveauPersonnage.svelte';
  import NouvelleCampagne from '../dialogues/NouvelleCampagne.svelte';
  import { seReprend } from '../lib/campagnes';
  import { lireVue as lireCombat, type VueCombat } from '../lib/combat';
  import {
    accepteLeVide,
    ajouter,
    arretDemande,
    attendUneAction,
    duree,
    etatDeLaPartie,
    interruption,
    type Journal,
    type OptionMenu,
  } from '../lib/partie';

  interface Props {
    signaler: (texte: string, erreur?: boolean) => void;
  }

  let { signaler }: Props = $props();

  /** Les raccourcis de la 0.3 : ce que le joueur tape le plus souvent. */
  const commandes = ['état', 'inventaire', 'carte', 'monde', 'pistes'];

  let journal = $state.raw<Journal>({ lignes: [], menu: null });
  let titre = $state('');
  let nature = $state('');
  let actif = $state(false);
  let attend = $state<string | null>(null);
  let dernier = $state(0);
  let depuis = $state(Date.now());
  let maintenant = $state(Date.now());
  let saisie = $state('');
  let zone = $state<HTMLDivElement | undefined>();
  let combat = $state.raw<VueCombat | null>(null);
  let habillage = $state('genre');
  let dialogue = $state<'campagne' | 'personnage' | null>(null);
  let campagnes = $state.raw<DescriptionCampagne[]>([]);
  let occupe = $state(false);
  let aInterrompre = $state(false);
  /** L'arrêt est demandé : le jeu finit ce qu'il fait. */
  let arret = $state(false);

  const menu = $derived(attend !== null ? journal.menu : null);
  const libre = $derived(attend !== null && menu === null);
  /** « Entrée pour… » : on peut répondre sans rien écrire. */
  const videPermis = $derived(libre && accepteLeVide(attend));
  const etat = $derived(etatDeLaPartie(actif, attend, menu, nature, dernier));
  const question = $derived(interruption(nature));
  const travaille = $derived(actif && attend === null);
  const indication = $derived(
    attend === null || menu ? '' : attend.trim() === '>' ? 'Écris ce que fait ton personnage' : attend.trim(),
  );

  /** On ne ramène pas en bas celui qui relit plus haut. */
  function defiler(avant: boolean) {
    const z = zone;
    if (z && avant) requestAnimationFrame(() => (z.scrollTop = z.scrollHeight));
  }

  // Le fil de la partie : on relit tout au montage, puis on attend les nouveaux événements tant que la page vit.
  $effect(() => {
    let vivant = true;
    void (async () => {
      try {
        habillage = (await lireReglagesJeu()).cartes.habillage;
        const e = await etatPartie();
        if (!vivant) return;
        titre = e.titre;
        nature = e.nature;
        // Sans attendre le premier message : une qualification ne dit rien le temps de charger le modèle.
        actif = e.actif;
        arret = e.actif && e.arret;
        while (vivant) {
          const lot = await evenementsPartie(dernier, 20_000);
          if (!vivant) break;
          const z = zone;
          const enBas = !z || z.scrollHeight - z.scrollTop - z.clientHeight < 40;
          if (lot.evenements.length) {
            journal = ajouter(journal, lot.evenements);
            depuis = Date.now();
          }
          dernier = lot.dernier;
          actif = lot.actif;
          attend = lot.attend;
          // La carte du combat suit la partie, tant qu'un combat à pied se joue.
          combat = lot.actif ? lireCombat(await combatPartie()) : null;
          defiler(enBas);
          if (!lot.actif) {
            // Finie pendant que la question était posée : elle ne vaut pas pour la suivante.
            aInterrompre = false;
            arret = false;
            // Pas de partie : on regarde de temps en temps si une autre a démarré.
            await new Promise((r) => setTimeout(r, 2000));
            const e2 = await etatPartie();
            // Une autre partie a démarré : ses événements repartent de zéro.
            if (e2.actif && (e2.titre !== titre || e2.dernier < dernier)) {
              journal = { lignes: [], menu: null };
              dernier = 0;
            }
            titre = e2.titre;
            nature = e2.nature;
          }
        }
      } catch (e) {
        if (vivant) signaler(`Connexion perdue avec la partie : ${messageErreur(e)}`, true);
      }
    })();
    return () => {
      vivant = false;
    };
  });

  // Le temps écoulé pendant que le jeu travaille.
  $effect(() => {
    if (!travaille) return;
    const minuteur = setInterval(() => (maintenant = Date.now()), 1000);
    return () => clearInterval(minuteur);
  });

  async function envoyer(texte: string) {
    attend = null;
    try {
      await repondrePartie(texte);
    } catch (e) {
      signaler(messageErreur(e), true);
    }
  }

  async function valider(evenement: SubmitEvent) {
    evenement.preventDefault();
    const texte = saisie.trim();
    if (!libre || (!texte && !videPermis)) return;
    saisie = '';
    await envoyer(texte);
  }

  function choisir(i: number, option: OptionMenu) {
    if (option.raison) return;
    void envoyer(String(i + 1));
  }

  /** Une destination cliquée sur la carte du combat : l'option du même numéro dans le menu. */
  function choisirSurLaCarte(numero: number) {
    const option = menu?.options[numero - 1];
    if (option) choisir(numero - 1, option);
  }

  function touche(evenement: KeyboardEvent) {
    // Un dialogue ouvert garde le clavier : un chiffre ne joue pas le tour derrière lui.
    if (!menu || aInterrompre || evenement.altKey || evenement.ctrlKey || evenement.metaKey) return;
    const n = Number.parseInt(evenement.key, 10);
    const option = Number.isInteger(n) ? menu.options[n - 1] : undefined;
    if (option) {
      evenement.preventDefault();
      choisir(n - 1, option);
    }
  }

  // Les campagnes à reprendre, quand aucune partie ne tourne.
  $effect(() => {
    if (actif) return;
    void (async () => {
      try {
        campagnes = (await listerCampagnes()).filter(seReprend);
      } catch (e) {
        signaler(messageErreur(e), true);
      }
    })();
  });

  /** Une partie vient de démarrer depuis cette page : on repart d'un journal vide. */
  async function demarree() {
    dialogue = null;
    arret = false;
    journal = { lignes: [], menu: null };
    dernier = 0;
    depuis = Date.now();
    try {
      const e = await etatPartie();
      titre = e.titre;
      nature = e.nature;
      actif = e.actif;
    } catch (e) {
      signaler(messageErreur(e), true);
    }
  }

  async function reprendre(nom: string) {
    occupe = true;
    try {
      await reprendreCampagne(nom);
      await demarree();
    } catch (e) {
      signaler(messageErreur(e), true);
    } finally {
      occupe = false;
    }
  }

  async function interrompre() {
    aInterrompre = false;
    arret = true;
    try {
      await arreterPartie();
    } catch (e) {
      arret = false;
      signaler(messageErreur(e), true);
    }
  }
</script>

<svelte:window onkeydown={touche} />

<div class="partie">
  <ASavoir>
    Le code arbitre : chaque jet s'affiche avant la narration du MJ. En combat à pied, le code te propose ses options ;
    une option grisée dit pourquoi elle ne se choisit pas.
  </ASavoir>

  <Panneau titre={titre || 'Partie'} accentue={actif}>
    {#if combat}
      <CarteCombat vue={combat} menuOuvert={menu?.titre ?? null} choisir={choisirSurLaCarte} reglage={habillage} />
    {/if}
    <div class="journal" class:en-combat={combat !== null} bind:this={zone} aria-live="polite">
      {#each journal.lignes as ligne (ligne.n)}
        <p class={ligne.genre}>{ligne.texte}</p>
      {:else}
        <p class="vide">
          {actif ? 'Ça démarre…' : "Aucune partie n'est ouverte : commence ou reprends une campagne."}
        </p>
      {/each}
    </div>

    {#if !actif}
      <div class="depart">
        <Bouton genre="principal" desactive={occupe} onclick={() => (dialogue = 'campagne')}>Nouvelle campagne</Bouton>
        <Bouton desactive={occupe} onclick={() => (dialogue = 'personnage')}>Nouveau personnage</Bouton>
      </div>
      {#if campagnes.length}
        <ul class="reprendre">
          {#each campagnes as c (c.nom)}
            <li>
              <span><strong>{c.nom}</strong> <span class="vide">{c.univers} · {c.etape}</span></span>
              <Bouton petit desactive={occupe} onclick={() => void reprendre(c.nom)}>Reprendre</Bouton>
            </li>
          {/each}
        </ul>
      {/if}
    {/if}

    {#if menu}
      <div class="choix" role="group" aria-label={menu.titre}>
        {#each menu.options as option, i (`${i}-${option.libelle}`)}
          <button type="button" disabled={!!option.raison} title={option.raison} onclick={() => choisir(i, option)}>
            {i + 1}. {option.libelle}
            {#if option.raison}<span class="raison">(impossible : {option.raison})</span>{/if}
          </button>
        {/each}
      </div>
    {:else}
      <form class="saisie" onsubmit={valider}>
        <label class="masque" for="saisie">Ce que fait ton personnage</label>
        <input id="saisie" bind:value={saisie} disabled={!libre} placeholder={indication} autocomplete="off" />
        <Bouton genre="principal" type="submit" desactive={!libre || (!saisie.trim() && !videPermis)}>
          {videPermis && !saisie.trim() ? 'Valider' : 'Envoyer'}
        </Bouton>
      </form>
    {/if}

    {#if actif && attendUneAction(attend, menu) && nature === 'campagne'}
      <div class="commandes">
        {#each commandes as commande (commande)}
          <Bouton petit onclick={() => void envoyer(commande)}>{commande}</Bouton>
        {/each}
        <Bouton petit onclick={() => void envoyer('quitter')}>Quitter la session</Bouton>
      </div>
    {/if}

    <p class="etat">
      {arret ? arretDemande(nature) : etat}{#if travaille}&nbsp;Depuis {duree(maintenant - depuis)}.{/if}
    </p>
    {#if actif}
      <Bouton genre="discret" desactive={arret} onclick={() => (aInterrompre = true)}>
        {nature === 'banc' ? 'Interrompre la qualification' : 'Interrompre la partie'}
      </Bouton>
    {/if}
  </Panneau>
</div>

{#if aInterrompre && actif}
  <Dialogue titre={question.titre} fermer={() => (aInterrompre = false)}>
    <p>{question.texte}</p>
    {#snippet pied()}
      <Bouton genre="discret" onclick={() => (aInterrompre = false)}>Continuer</Bouton>
      <Bouton genre="principal" onclick={() => void interrompre()}>Interrompre</Bouton>
    {/snippet}
  </Dialogue>
{/if}

{#if dialogue === 'campagne'}
  <NouvelleCampagne fermer={() => (dialogue = null)} demarree={() => void demarree()} />
{:else if dialogue === 'personnage'}
  <NouveauPersonnage fermer={() => (dialogue = null)} demarree={() => void demarree()} />
{/if}

<style>
  .partie {
    display: grid;
    gap: 1rem;
  }
  .journal {
    max-height: 55vh;
    overflow-y: auto;
    font-family: var(--police-code);
    font-size: 0.9rem;
    line-height: 1.5;
    white-space: pre-wrap;
    padding-right: 0.5rem;
  }
  .journal.en-combat {
    max-height: 30vh;
  }
  .journal p {
    margin: 0 0 0.4rem;
  }
  .joueur {
    color: var(--cyan);
  }
  .invite,
  .vide {
    color: var(--texte-2);
  }
  .choix {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin-top: 0.75rem;
  }
  .choix button {
    background: var(--panneau);
    color: var(--texte);
    border: 1px solid var(--cyan);
    padding: 0.4rem 0.8rem;
    cursor: pointer;
    font: inherit;
  }
  .choix button:disabled {
    border-color: var(--ligne);
    color: var(--texte-2);
    cursor: not-allowed;
  }
  .raison {
    margin-left: 0.4rem;
    font-size: 0.8rem;
  }
  .saisie {
    display: flex;
    gap: 0.5rem;
    margin-top: 0.75rem;
  }
  .saisie input {
    flex: 1;
    background: var(--fond);
    color: var(--texte);
    border: 1px solid var(--ligne);
    padding: 0.5rem;
    font: inherit;
  }
  .depart {
    display: flex;
    gap: 0.5rem;
    margin-top: 0.75rem;
  }
  .reprendre {
    list-style: none;
    padding: 0;
    margin: 0.75rem 0 0;
    display: grid;
    gap: 0.4rem;
  }
  .reprendre li {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem;
  }
  .commandes {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
    margin-top: 0.5rem;
  }
  .etat {
    color: var(--texte-2);
    margin: 0.75rem 0 0.5rem;
  }
  .masque {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
</style>
