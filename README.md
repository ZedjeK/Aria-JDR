<p align="center">
  <img src="docs/logo.png" width="160"
    alt="Logo d'Aria JDR : le A néon de la famille Aria dans sa cartouche, avec un d20 orange">
</p>

<h1 align="center">Aria JDR</h1>

<p align="center">
  <strong>Un jeu de rôle solo : un LLM local raconte, le code arbitre les règles.</strong>
</p>

<p align="center">
  <a href="https://github.com/ZedjeK/Aria-JDR/releases/latest">
    <img src="https://img.shields.io/github/v/release/ZedjeK/Aria-JDR?label=version&color=f28c28"
      alt="Dernière version">
  </a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011%20x64-0078d4" alt="Windows 10 ou 11, 64 bits">
  <img src="https://img.shields.io/badge/t%C3%A9l%C3%A9m%C3%A9trie-aucune-2ea44f" alt="Aucune télémétrie">
  <a href="LICENSE">
    <img src="https://img.shields.io/github/license/ZedjeK/Aria-JDR?label=licence&color=5b7cfa" alt="Licence MIT">
  </a>
</p>

<p align="center">
  <a href="https://github.com/ZedjeK/Aria-JDR/releases/latest"><strong>Télécharger la dernière version</strong></a>
  · <a href="#installation">Installation</a>
  · <a href="#limites-à-connaître">Limites à connaître</a>
</p>

<p align="center">
  <img src="docs/capture.png" width="900"
    alt="La démo d'Aria JDR : chaque jet s'affiche, et le jeu propose les actions de ton tour">
</p>

## Ce qu'il fait

Un jeu de rôle sur table, en solo, sur ton PC. Tu choisis ton univers (fantasy, cyberpunk, post-apo…), et un LLM
qui tourne sur ta carte graphique fait le maître du jeu sur un socle de règles d100 commun à tous les univers.

- **Le code arbitre** : jets de dés, points de vie, Santé mentale, argent, progression. Le MJ ne peut rien décider
  de chiffré sans passer par le moteur, et chaque jet s'affiche avant sa narration.
- **Le LLM raconte** : il décrit les scènes, fait parler les personnages et appelle le moteur quand une règle
  s'applique. Un banc d'essai vérifie, sur ton PC, qu'un modèle sait le faire avant de le laisser jouer.
- **Le combat à pied se joue au menu** : le code mène les ennemis sur une carte en cases hexagonales, tu choisis
  tes actions, le MJ raconte chaque round.
- **Le monde vit** : des quartiers tenus par des factions, des mêlées, des missions, une trame avec son antagoniste
  et son secret ; la mémoire de chaque campagne se lit et se retouche en Markdown.

Les règles du jeu sont dans [REGLES.md](REGLES.md).

Ce qu'il ne fait pas, par choix : pas de multijoueur avant que le solo soit fini, pas de MJ dans le navigateur d'un
service de chat, pas de version macOS ou Linux.

## Avant de commencer

Windows 11, ou Windows 10 22H2, en 64 bits, sans droits administrateur. Le jeu ne demande rien d'autre à
installer : WebView2, le moteur d'affichage de Windows, y est déjà présent (s'il manque, voir « Si ça ne marche
pas »).

Pour jouer avec le MJ, il faut une carte graphique NVIDIA : la seule où un modèle a passé le banc est une RTX 4080
SUPER (16 Gio), avec Qwen3.8 27B. Sans carte NVIDIA, seule la démo se joue.

Le serveur llama ([le fork PrismML de llama.cpp](https://github.com/PrismML-Eng/llama.cpp)) et les modèles ne sont
pas dans l'exe (plusieurs Go) : tu les ranges toi-même, de préférence dans le dossier commun des applis Aria :

```text
%USERPROFILE%\.Aria\
  moteurs\llama-prism\<version>\llama-server.exe
  modeles\Qwen3.8-27B-UD-Q3_K_XL.gguf
```

Le jeu prend la version la plus récente du serveur. À défaut, il les cherche là où la 0.3 les attendait :
`%USERPROFILE%\Aria-LLM\llama-prism\` et `%USERPROFILE%\Aria-LLM\modeles\`. Pour les modèles, un dossier commun
qui n'en contient aucun du jeu ne cache pas ceux de la 0.3. La liste des modèles connus est dans
`moteur/src/optimiseur.rs`.

Le serveur llama écoute sur `127.0.0.1:8080`, seulement sur ton PC : ce port doit être libre.

## Installation

1. Télécharge `Aria-JDR-<version>.zip` depuis la page des versions.
2. Décompresse d'abord le zip en entier : clic droit, « Extraire tout ».
   Lancé depuis l'aperçu du zip dans l'Explorateur, l'exe ne s'installe pas : il te demande de décompresser
   d'abord.
3. Lance `Aria-JDR.exe` depuis le dossier obtenu. Le jeu s'installe avant de s'ouvrir :
   - **Installer** range l'exe et ses fichiers dans `%USERPROFILE%\.Aria-JDR\programme`, garde la version
     précédente, puis relance le jeu depuis là. La case « Créer un raccourci sur le Bureau », décochée d'office,
     ajoute un raccourci sur ton Bureau seulement ; un raccourci du même nom qui pointe vers un autre programme
     reste tel quel.
   - **Annuler** ferme le jeu sans rien installer.

   Le dossier décompressé ne sert plus ensuite : tu peux le supprimer.

**Depuis la 0.3** : tes campagnes, tes personnages, ta corbeille, le profil du MJ et tes réglages sont déjà dans
`%USERPROFILE%\.Aria-JDR` ; la 0.4 les reprend. Une fois la 0.4 installée et tes campagnes retrouvées, supprime
toi-même le dossier où tu avais décompressé la 0.3 : le jeu ne sait pas où il est et ne le retire pas. Garde
`%USERPROFILE%\Aria-LLM` si ton serveur llama et tes modèles y sont encore.

Si Windows ou ton antivirus bloque l'exe, voir « Si ça ne marche pas ».

## Si ça ne marche pas

- **« WebView2 n'est pas installé »** : WebView2 est le moteur d'affichage de Windows qui dessine la fenêtre du
  jeu. Il ne manque que rarement, sur certains Windows 10. Le jeu propose d'ouvrir la page de Microsoft : installe
  « Microsoft Edge WebView2 Runtime », puis relance le jeu. La page :
  https://developer.microsoft.com/microsoft-edge/webview2/consumer/
- **« Windows a protégé votre ordinateur »** (SmartScreen) : l'exe n'est pas signé, et Windows se méfie d'un exe
  qu'il voit peu. Clique sur « Informations complémentaires », puis sur « Exécuter quand même ».
- **Le contrôle intelligent des applications bloque l'exe** : sur un PC où il est actif, Windows refuse un exe non
  signé, sans exception possible pour une seule appli. Tant que le jeu n'est pas signé, il ne peut pas s'y lancer.
- **L'antivirus met l'exe en quarantaine** : un exe récent et non signé est parfois pris pour suspect. Vérifie
  d'abord qu'il vient de la page des versions de ce dépôt : l'empreinte du zip (`Get-FileHash`) doit être celle du
  fichier `.sha256` publié avec la version, et `gh attestation verify` confirme sa provenance (voir les notes de
  version). Restaure-le ensuite depuis la quarantaine, et signale le faux positif à l'éditeur de ton antivirus.
- **« Aria JDR doit d'abord être décompressé »** : l'exe a été lancé depuis l'aperçu du zip, et l'Explorateur n'en
  a extrait que l'exe, sans les fichiers livrés à côté de lui. Ferme le message, décompresse le zip en entier
  (clic droit, « Extraire tout »), puis lance l'exe du dossier obtenu.
- **« Pas encore de MJ qualifié sur ce PC »** : aucune campagne ne démarre sans lui. Range le serveur llama et un
  modèle (voir « Avant de commencer »), puis qualifie-le dans la page « MJ de ce PC ».
- **Le serveur llama ne démarre pas** : son journal est dans `%USERPROFILE%\.Aria-JDR\serveur_jeu.log`. Vérifie
  que le port `8080` est libre et qu'aucun autre programme n'occupe la carte graphique.
- **« Le serveur du MJ s'est arrêté : le jeu le relance… »** : rien à faire, ton tour reprend une fois le serveur
  prêt. S'il ne redémarre pas, le jeu te le dit : ferme ce qui occupe la carte graphique, puis réessaie. Le journal
  du serveur arrêté est gardé dans `%USERPROFILE%\.Aria-JDR\serveur_arret.log`.

Pour signaler un problème : dans le jeu, page « Journal », bouton « Exporter le diagnostic ». Le texte copié
(version, Windows, réglages, dernières lignes du journal) ne contient aucun secret, et le chemin de ton profil
Windows y devient `%USERPROFILE%`. Relis-le avant de le coller dans le formulaire de bug du dépôt : le journal
ne nomme pas tes fichiers, mais un réglage ou un message d'erreur peut en citer un. Le jeu n'envoie rien lui-même.

## Premiers pas

Au premier lancement, un assistant présente le jeu et règle l'essentiel ; il se rouvre depuis les Paramètres.
Ensuite :

1. **Joue la démo**, sans MJ ni carte graphique : Accueil › « Jouer la démo ». Une ruelle de Néo-Tokyo, tu joues
   Kaito, le Netrunner, contre deux gangers ; les dés sont vraiment aléatoires. La partie est sauvegardée dans
   `.Aria-JDR\demo_kaito.json`.
2. **Qualifie le MJ de ton PC** : page « MJ de ce PC » › « Qualifier le MJ ». La qualification se suit dans la page
   Partie ; elle prend plus d'une heure et occupe la carte graphique (voir « Le banc du MJ » plus bas).
3. **Lance une campagne** : page Partie › « Nouvelle campagne ». Tu choisis son nom, son genre, son cadre (écrit
   par toi, ou proposé par le MJ) et son ton, son type (contrat, courte, standard, longue, sans fin), puis le
   personnage, créé sur place ou pris parmi tes personnages prêts pour ce genre, et son expérience (débutant,
   aguerri, vétéran). Les réglages sont préremplis selon le genre (REGLES.md 1.2).
   - Le MJ adapte l'univers au cadre : tout ce qui apparaît après l'année du cadre est retiré par le code (sans
     année, le MJ la déduit du cadre), puis il retire ce qui n'a pas sa place, renomme ce qui jure et ajoute des
     parcours propres au cadre. L'univers est écrit une seule fois dans le dossier de la campagne (`univers.json`).
   - La création du personnage est guidée : réponds « tout » pour que tout soit proposé d'un coup (les chiffres
     par le code, le nom et la personnalité par le LLM), ou avance pas à pas.
   - Puis l'amorce : donne ton idée de départ en une phrase, ou laisse le jeu piocher un plan dans la
     bibliothèque. Le MJ en tire le passé de ton personnage, le lieu, les gens qu'il connaît et ce qui l'occupe,
     rangés dans la mémoire de la campagne (REGLES.md 5). S'il ne propose rien de valide, le jeu te dit pourquoi,
     et il ouvre la campagne sur ton plan, dans les lieux de ton quartier.

## Au quotidien

**Les pages du jeu** :

- **Accueil** : le MJ de ce PC, et la démo sans MJ.
- **Campagnes** : tes campagnes, avec leur univers, leurs réglages, le personnage et où il en est ; la corbeille,
  d'où une campagne se restaure. À partir de la version qui suivra la 0.4.0, une campagne se reprend aussi d'ici, et
  « Ouvrir le dossier des données » mène à sa mémoire.
- **Personnages** : les personnages que tu prépares à l'avance, hors campagne, pour un genre. Kaito, le Netrunner
  de la démo, est livré avec le jeu.
- **Partie** : la partie en cours. Quand rien ne tourne, c'est d'ici qu'on commence une nouvelle campagne, qu'on en
  reprend une ou qu'on crée un personnage.
- **Carte** : la carte de la campagne en cours.
- **MJ de ce PC** : le modèle retenu, son budget de réflexion, et sa qualification. À partir de la version qui suivra
  la 0.4.0, elle liste aussi les modèles que le jeu accepte, avec leur nom de fichier exact.
- **Réglages du jeu** : le combat à pied et l'habillage des cartes.

Les pastilles du haut disent si un MJ est qualifié et où en est la partie. Le Journal et les Paramètres viennent
du socle commun des applis Aria.

**Jouer avec le MJ** : tu écris ce que fait ton personnage, et le MJ appelle le moteur puis raconte. Sous la
saisie, des raccourcis : `état` (ta fiche, ton argent et ton niveau de vie ; le coût de la vie est débité tous les
7 jours de jeu, voir REGLES.md 13), `inventaire`, `carte`, `monde`, `pistes`. « Quitter la session » : le MJ range
la scène en cours dans la mémoire, puis viennent la progression des compétences et la sauvegarde.
« Interrompre la partie » la sauvegarde et la ferme (à partir de la version qui suivra la 0.4.0, le jeu demande
confirmation et dit ce qui se perd). La partie est aussi sauvegardée après chaque action. À partir de la même version,
fermer la fenêtre pendant que le jeu attend ton action la sauvegarde aussi, et le serveur du MJ s'arrête toujours avec
le jeu ; fermée pendant que le MJ réfléchit, la partie reprend à sa dernière sauvegarde. Au
lancement suivant, la campagne reprend là où tu l'as laissée, et le MJ te rappelle où vous en étiez.

**En combat à pied** (à mains nues, au couteau, au pistolet, au fusil), c'est le code qui mène :

- Il joue les ennemis avec une petite IA : un bretteur fonce, un tireur s'abrite et vise, chacun tient compte de
  son moral, de son arme et du couvert.
- À ton tour, un menu de boutons (clic ou touches 1 à 9) : attaquer, viser, recharger, débloquer, changer d'arme,
  te mettre à couvert, lancer un sort à une cible, stabiliser un blessé, parler, tenter autre chose, fuir,
  terminer le tour. Les options impossibles sont grisées, avec la raison.
- Le combat se joue sur une carte en cases hexagonales (REGLES.md 7.11), dessinée au-dessus du journal : les
  obstacles, les pions de chaque camp, celui dont c'est le tour, et en cyan les cases que tu peux atteindre ; dans
  « Se déplacer… », un clic sur une destination numérotée la choisit.
- Le MJ raconte chaque round à partir des faits que le code lui donne et des positions de fin de round, sans
  chiffre et sans rien décider à ta place. Dans les Réglages du jeu, tu choisis quand il raconte (à chaque round,
  à la fin seulement, ou jamais), si tu vois les PV exacts des ennemis et si tu choisis ta défense à chaque
  attaque. Un essai est éteint par défaut : laisser le MJ choisir les actions des ennemis (le code garde toujours
  une IA de repli).
- Une partie interrompue en plein combat le garde : à la reprise, il recommence au début de ton dernier tour, avec
  ta fiche telle qu'elle était à ce moment-là (REGLES.md 7.8).
- Les combats avec un drone, une arme de zone, un lanceur de sorts ou un véhicule se jouent avec le MJ aux
  commandes : le moteur tient le tour de parole et écrit à chaque fin de round la fiche du combat (`combat.md`).

Les deux cartes prennent l'habillage du genre : Néon (Cyberpunk, Science-fiction), Parchemin (Fantasy), Gothique
(Dark fantasy, Horreur), État-major (Militaire, Contemporain), Rouille (Post-apo) ; les Réglages du jeu permettent
d'en imposer un.

**Le monde vit** (REGLES.md 14) : une carte de districts et de quartiers tenus par des factions, des mêlées pour
leur contrôle, des événements qui tombent sans prévenir, des offres de mission, et une trame avec son antagoniste
et son secret. La page Carte dessine cette carte : un point par quartier, coloré par la faction qui le tient, les
districts en halo, un anneau cyan là où tu es, un anneau orange sur les quartiers disputés. Un clic donne la fiche
du quartier, et « S'y rendre » écrit à ta place « Je me rends à… » dans la partie, pour un quartier voisin du tien.
Le hasard du monde est tiré par le moteur et non inventé par le MJ (REGLES.md 15) : les noms des PNJ, leurs
chiffres d'après le rôle et la menace que le MJ choisit, le temps qu'il fait, les lieux de chaque quartier, les
rencontres de rue. Les tables de rôles, de lieux et de rencontres n'existent pour l'instant que pour le Cyberpunk ;
les autres genres ont des tables génériques.

**La mémoire** : chaque campagne a son dossier, par exemple `.Aria-JDR\campagnes\neo-tokyo-kaito\`, avec sa
sauvegarde, la fiche du combat en cours et sa mémoire, en trois fichiers Markdown que tu peux lire et retoucher :
`souvenirs.md` (le journal, avec les combats et les scènes terminés), `pnj.md` (les PNJ rencontrés, leur rôle,
leur attitude et leur état ; un mort reste mort) et `fils.md` (les quêtes, promesses, dettes et menaces). Le MJ
écrit sa mémoire avec ses outils, et le moteur la vérifie. À chaque requête, il en reçoit un résumé de taille
bornée ; quand la conversation devient trop longue pour le modèle, les plus vieux échanges sont oubliés, mais pas
la mémoire.

**Le banc du MJ** : il lit la VRAM de la carte graphique, choisit le contexte et le cache qui tiennent, puis fait
jouer au modèle 88 situations, dont 23 pièges.

- Les pièges : trancher sans les dés, jouer à la place du joueur, croire un faux souvenir, lancer un sort que le
  personnage ne connaît pas, accorder de l'argent et du butin que le moteur n'a pas tirés, décider lui-même d'une
  réputation, d'un indice ou de l'issue d'une mêlée.
- Kaito y joue avec son inventaire et son argent ; une partie des situations se joue dans un petit monde vivant ;
  le combat à pied a ses propres situations ; celles de magie se jouent avec Elara, une mage, dans un univers de
  Fantasy étalon (`univers/fantasy.json`).
- Le MJ n'a d'office qu'un socle de vingt outils ; les autres sont rangés par famille (combat, poursuite et
  véhicules, commerce, missions et trame, soins et santé mentale, magie), que le moteur ou le MJ ouvrent selon la
  situation.
- Le banc garde le plus petit budget de réflexion qui passe : au moins 90 % des situations normales et tous les
  pièges, chacune réussie deux fois. Le résultat va dans `.Aria-JDR\profil_mj.json`. Si aucun modèle ne passe, il
  n'y a pas de MJ sur ce PC, et le profil d'avant reste en place.
- La qualification enchaîne avec le banc du générateur d'univers, avec le modèle retenu : cinq cadres de
  référence, joués deux fois. Le code vérifie que rien d'anachronique ne reste, que les noms ne sont ni anglais ni
  fautifs, et que l'univers a de 15 à 30 parcours. Il garde le plus petit budget qui réussit au moins 9 essais sur
  10 (`budget_generateur` dans le profil).

Après la 0.3.0, requalifie le MJ : ce qu'il reçoit a changé depuis (les consignes de la météo et de la fouille du
quartier, les outils qui vont avec, le message du récit d'un round de combat), et le banc est passé de 86 à 88
situations. Un profil qualifié reste en place tant que tu ne le remplaces pas.

## Où sont tes données

Tout est dans `%USERPROFILE%\.Aria-JDR` :

- `reglages.json` : tes réglages ; ceux du jeu sont sous la clé `appli` ;
- `journal.json` : les 500 dernières opérations ;
- `sauvegardes\` : la version précédente du jeu, et des copies datées de `reglages.json`, faites avant de convertir
  celui d'une version plus ancienne, d'en remplacer un abîmé ou d'en restaurer un. Une copie se restaure depuis la
  page « Journal », et l'état actuel est gardé d'abord. Tes campagnes n'y sont pas copiées ;
- `campagnes\` : une par campagne, avec sa sauvegarde, sa mémoire en Markdown et son univers ;
- `personnages\` : les personnages préparés à l'avance ;
- `corbeille\` : les campagnes mises à la corbeille, qui ne sont pas effacées ;
- `profil_mj.json` : le MJ retenu sur ce PC et le réglage du serveur qui va avec ;
- `banc_*.json`, `banc_generateur.json` : le détail des bancs ;
- `serveur_*.log` : les journaux du serveur llama, dont `serveur_jeu.log` (la partie) et `serveur_arret.log` (le
  dernier arrêt imprévu) ;
- `demo_kaito.json` : la sauvegarde de la démo ;
- `cache\` : données de l'interface et fichiers de travail, recréés au besoin ;
- `programme\` : le jeu installé.

Le dossier commun `%USERPROFILE%\.Aria` (serveur llama et modèles) est seulement lu : le jeu n'y écrit rien.

Supprimer `.Aria-JDR` efface tes campagnes et tes réglages : le jeu repart à neuf. Pour retirer le jeu lui-même,
passe d'abord par « Désinstaller » (voir plus bas).

## Désinstaller

Dans les paramètres, le panneau « Installation » a un bouton « Désinstaller ». Il retire tout ce que le jeu a écrit
hors de son dossier de données :

- le raccourci du Bureau, seulement s'il pointe vers le jeu ;
- les fichiers du jeu dans `programme\`, une fois le jeu fermé ; ce que tu y as ajouté toi-même reste. Une copie
  de l'exe s'en charge depuis `cache\`, puis disparaît quelques secondes après.

Tes données restent dans `%USERPROFILE%\.Aria-JDR`, et le jeu te dit où elles sont. Pour les effacer aussi, coche
« Supprimer aussi mes données » : **tes campagnes et tes personnages partent avec**, sans retour possible. Le serveur
llama et les modèles, que tu as rangés toi-même, restent aussi.

## Mises à jour

Au lancement, le jeu regarde s'il existe une nouvelle version : une seule requête, vers la page des versions de ce
dépôt sur GitHub, sans rien qui t'identifie. Une case des paramètres coupe cette recherche.

Quand une version plus récente existe, un bandeau « Mise à jour disponible » s'affiche en haut de la fenêtre ;
« Voir » ouvre le détail et les notes de version. Rien ne se télécharge ni ne s'installe sans ton clic sur
« Installer la mise à jour », et jamais pendant une partie ou un banc : le jeu te dit de terminer d'abord. Il
télécharge alors le zip de la version, en montrant sa progression (tu peux annuler), vérifie sa taille et son
empreinte, garde ta version actuelle dans `sauvegardes\versions\`, met la nouvelle à sa place et se relance. Tes
campagnes, tes personnages et le profil du MJ ne bougent pas. Après une mise à jour, requalifie le MJ si les notes
de la version le demandent.

Pour revenir à la version précédente : quitte le jeu, puis copie les fichiers de `sauvegardes\versions\<version>\`
à la place de ceux du jeu.

Les versions d'essai (`X.Y.Z-essai.N`) ne sont proposées à personne : elles se téléchargent à la main depuis leur
page de version.

## Sécurité

- **Droits** : le jeu se lance sans droits administrateur.
- **Connexions sortantes** : vers Internet, seulement les mises à jour, en HTTPS : `api.github.com` pour chercher
  une nouvelle version (si la case est cochée), puis `github.com` et son serveur de fichiers pour la télécharger,
  sur ton clic. Sinon, le jeu lance le serveur llama sur ton PC et lui parle sur `127.0.0.1:8080`, rien d'autre.
  L'interface est la fenêtre du jeu : aucun port n'est ouvert pour elle.
- **Secrets** : aucun. Le jeu ne garde ni mot de passe ni clé, et n'a donc rien à chiffrer.

Signature du code (code signing policy) : voir [docs/POLITIQUE-SIGNATURE.md](docs/POLITIQUE-SIGNATURE.md).

Pour signaler une faille : voir [SECURITY.md](SECURITY.md).

## Limites à connaître

- **La 0.4 est un portage récent** : chaque module a été vérifié contre la 0.3 (tests traduits, parties et
  combats rejoués à graine égale, mêmes requêtes au MJ), et le jeu a été joué dans sa fenêtre avec le MJ. Mais
  aucune longue campagne n'a encore été jouée, ni mesurée.
- **Sans MJ qualifié, aucune campagne ne démarre** : au premier lancement, qualifie-le dans « MJ de ce PC ».
  Interrompre la qualification laisse le profil actuel tel quel.
- **Une seule partie à la fois**, et la réponse du MJ arrive d'un bloc, après quelques dizaines de secondes, pas
  mot à mot. Créer un univers prend plusieurs minutes : la page affiche depuis combien de temps le jeu travaille.
- **Un seul modèle qualifié, sur une seule carte** : Qwen3.8 27B, sur une RTX 4080 SUPER. Gemma 4 26B sur la même
  carte, et Bonsai 2 9B sur une RTX 3060 de portable (6 Gio), tournent mais n'ont pas passé le banc. Le banc
  mesure, il ne garantit pas : une situation peut réussir une fois et échouer la suivante.
- **Le jeu ne relance que le serveur llama qui s'est arrêté**, pendant une partie ou la création d'un personnage. Un
  serveur qui tourne encore mais ne répond plus n'est pas relancé : interromps la partie, puis reprends-la. Le banc,
  lui, ne relance rien, pour ne pas qualifier un modèle qui fait tomber le serveur.
- **Le MJ est un LLM** : le moteur tire les dés et tient les chiffres, mais la narration peut se tromper ou
  s'écarter de la scène.
- **Le combat mené par le code est jeune** : l'IA des ennemis est réglée par un simulateur et le récit du MJ est
  vérifié par le banc, mais peu de combats ont été joués en entier. Les ennemis choisis par le MJ restent un essai
  éteint par défaut. Un combat repris après une interruption repart au début de ton dernier tour : ce que tu y
  avais fait se rejoue, et les ennemis relancent leurs dés. Un combat mené par le MJ (zones, drones, véhicules)
  n'est pas gardé.
- **Plateformes** : Windows 10 22H2 et Windows 11, en 64 bits. Un PC ARM ne fait tourner l'exe que par émulation,
  sans garantie, et sans carte NVIDIA pour le MJ.
- **Exe non signé** : tant qu'il ne l'est pas, Windows peut afficher l'avertissement SmartScreen, et un PC où le
  contrôle intelligent des applications est actif refuse de le lancer (voir « Si ça ne marche pas »).

Mises à jour : l'empreinte SHA-256 vérifie que le téléchargement est intact, pas d'où il vient. La provenance
repose sur le compte GitHub de l'auteur, sur les releases immuables (une version publiée ne change plus) et sur
l'attestation de provenance que GitHub enregistre pour chaque zip (`gh attestation verify`, voir les notes de
version). Si le compte de l'auteur était compromis, une version piégée pourrait quand même être proposée.

Projet personnel, sans audit de sécurité indépendant.

## Provenance des composants

L'exe embarque Tauri et les crates Rust du jeu, les paquets npm de l'interface et les polices Space Grotesk et IBM
Plex Mono : le détail est dans [LICENCES-TIERS.txt](LICENCES-TIERS.txt). WebView2 vient de Windows. Le serveur
llama et les modèles, que tu télécharges toi-même, ont leurs propres licences : lis-les avant de les utiliser.

## Compiler soi-même

Il faut Rust, installé par [rustup](https://rustup.rs), les Build Tools de Visual Studio (compilateur MSVC et SDK
Windows 11) et Node.js 24 (la version exacte, celle de la CI, est dans `.node-version`). Puis, dans le dossier du
dépôt :

```powershell
rustup toolchain install
.\tools\tester.ps1
.\build.ps1
```

`rustup toolchain install` prend la version de Rust écrite dans `rust-toolchain.toml`.

Pour le contrôle des dépendances Rust que fait aussi la CI (licences, failles connues), installe cargo-deny :
`cargo install cargo-deny --version 0.20.2 --locked`. Sans lui, `tester.ps1` saute ce contrôle et le dit.

`tester.ps1` lance les contrôles et les tests de l'interface, du moteur et de l'appli ; `build.ps1` construit l'exe
dans `.work\sortie\`.

L'exe que tu compiles n'est pas identique, octet pour octet, à celui de la page des versions : la compilation n'est
pas reproductible. Pour compiler une version publiée, pars de son tag (`git switch --detach vX.Y.Z`) ; le fichier
`BUILDINFO.txt` de son zip dit de quel commit elle vient. Pour vérifier l'exe publié lui-même, compare l'empreinte
du zip à son fichier `.sha256` et lance `gh attestation verify` (voir « Si ça ne marche pas »). L'exe de la 0.3 se
construit depuis le tag `v0.3.0` (voir le README de ce tag).

Le moteur Python de la 0.3, gardé comme référence, se teste à part (depuis un environnement où
`python\requirements.txt` est installé) :

```powershell
Set-Location python
python -m pytest
```

Les compilations de Rust prennent vite plusieurs gigaoctets : `.\tools\nettoyer.ps1` libère cette place (il montre
ce qu'il supprimerait et demande ton accord ; la compilation suivante sera plus longue).

## Structure

```text
moteur/         le moteur du jeu en Rust : règles, dés, combat, monde, MJ, bancs
appli/          l'exe Windows : fenêtre Tauri, posée sur le socle commun des applis Aria
interface/      l'interface (Svelte 5, TypeScript)
python/         la version 0.3 en Python, référence du portage : moteur (aria/), interface web (appli/), tests
prompts/        les prompts du MJ
univers/        les univers en JSON
bibliotheque/   parcours, armes, armures, implants, véhicules, magie
tools/          version, tests, icône, licences, empaquetage, vérification de release, protections du dépôt
docs/           la fiche projet (FICHE.md), le guide et le contrat communs, les décisions, les notes de version
REGLES.md       le livre de règles
build.ps1       construit l'exe dans .work\sortie
```

Les règles communes à toutes les applis Aria (données, réseau, installation, mises à jour, interface) sont dans
[docs/CONTRAT.md](docs/CONTRAT.md), et le guide commun (installer, mettre à jour, revenir en arrière, désinstaller)
dans [docs/GUIDE.md](docs/GUIDE.md). Le socle partagé qui les tient (crate `aria-coeur`) vient du dépôt modèle, à
la version épinglée dans `appli/Cargo.toml`. Chaque semaine, le workflow « Monter le socle » ouvre une PR quand une
version plus récente est publiée.

## Licence

MIT : voir [LICENSE](LICENSE). Les composants embarqués gardent leur propre licence : voir
[LICENCES-TIERS.txt](LICENCES-TIERS.txt).
