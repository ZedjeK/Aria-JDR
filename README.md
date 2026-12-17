<p align="center">
  <img src="docs/logo.png" width="160" alt="Logo d'Aria JDR : le A de la famille Aria dans sa cartouche, avec un d20 orange">
</p>

<h1 align="center">Aria JDR</h1>

<p align="center">
  Un jeu de rôle solo : un LLM local raconte, le code arbitre les règles.
</p>

[![Tests](https://github.com/ZedjeK/Aria-JDR/actions/workflows/tests.yml/badge.svg)](https://github.com/ZedjeK/Aria-JDR/actions/workflows/tests.yml)

Application de jeu de rôle solo : on choisit son univers (fantasy, cyberpunk, post-apo…), et un LLM local fait le maître du jeu sur un socle de règles d100 commun à tous les univers.

Les règles du jeu sont dans [REGLES.md](REGLES.md). Ce qui est commun à toutes les applis Aria (installer, mettre à jour, revenir en arrière, désinstaller) est dans [docs/GUIDE.md](docs/GUIDE.md).

> **Version 0.4 : le jeu passe à Rust.** Le jeu est réécrit en Rust, avec une fenêtre Tauri, sur le socle commun des applis Aria. Les règles, le banc, les prompts et le format des campagnes sont ceux de la 0.3 : les deux moteurs, à graine égale, tirent les mêmes dés et écrivent les mêmes sauvegardes. La 0.3 en Python reste dans `python\` comme référence, jusqu'à ce que la 0.4 ait été jouée en vrai.

## Avant de commencer

Windows 11, ou Windows 10 22H2, en 64 bits, sans droits administrateur. Une carte graphique NVIDIA fait tourner le MJ : la seule essayée est une RTX 4080 SUPER (16 Gio), avec Qwen3.8 27B.

Le serveur llama ([le fork PrismML de llama.cpp](https://github.com/PrismML-Eng/llama.cpp)) et les modèles ne sont pas dans l'exe (plusieurs Go) : tu les ranges toi-même, de préférence dans le dossier commun des applis Aria :

```
%USERPROFILE%\.Aria\
  moteurs\llama-prism\<version>\llama-server.exe
  modeles\Qwen3.8-27B-UD-Q3_K_XL.gguf
```

Le jeu prend la version la plus récente du serveur. À défaut, il les cherche là où la 0.3 les attendait : `%USERPROFILE%\Aria-LLM\llama-prism\` et `%USERPROFILE%\Aria-LLM\modeles\`. Pour les modèles, un dossier commun qui n'en contient aucun du jeu ne cache pas ceux de la 0.3. La liste des modèles connus est dans `moteur/src/optimiseur.rs`.

Hors des mises à jour (une requête vers GitHub au lancement, qu'une case des Paramètres coupe), le jeu n'ouvre aucune connexion vers Internet.

## Installation

Comme toute appli Aria (voir [docs/GUIDE.md](docs/GUIDE.md)) :

1. Télécharge `Aria-JDR-<version>.zip` depuis la page des versions.
2. Décompresse d'abord le zip en entier : clic droit, « Extraire tout ». Lancé depuis l'aperçu du zip dans l'Explorateur, l'exe ne s'installe pas.
3. Lance `Aria-JDR.exe` et choisis « Installer » : le jeu se range dans `%USERPROFILE%\.Aria-JDR\programme` et se relance de là.

L'exe n'est pas signé : Windows peut afficher « Windows a protégé votre ordinateur ». Clique sur « Informations complémentaires », puis sur « Exécuter quand même ».

**Depuis la 0.3** : tes campagnes, tes personnages, ta corbeille et le profil du MJ sont déjà dans `%USERPROFILE%\.Aria-JDR` ; la 0.4 les relit tels quels. Le dossier où tournait l'exe de la 0.3 peut être supprimé une fois la 0.4 installée.

## Principe

- **Le code arbitre** : jets de dés, points de vie, Santé mentale, progression. C'est le moteur, dans le dossier `moteur/`.
- **Le LLM raconte** : il décrit les scènes, fait parler les personnages et appelle le moteur quand une règle s'applique.
- **Les univers** sont des fichiers JSON dans le dossier `univers/` : réglages, noms des compétences, parcours et armurerie. Le moteur les vérifie au chargement.
- **La bibliothèque** (dossier `bibliotheque/`) range une seule fois tout ce qui peut exister dans une partie : les parcours des 8 genres, les armes, les armures, les modifications, les fabricants, les implants, les véhicules et les drones, les domaines de magie. Chaque entrée dit dans quels genres elle a sa place ; une campagne ne garde que ce qui a droit à son genre et à sa magie. Le moteur vérifie toute la bibliothèque au chargement, avec les règles du jeu.

## Les pages du jeu

- **Accueil** : le MJ de ce PC, et la démo sans MJ.
- **Campagnes** : tes campagnes, avec leur univers, leurs réglages, le personnage et où il en est ; la corbeille, d'où une campagne se restaure.
- **Personnages** : les personnages que tu prépares à l'avance, hors campagne, pour un genre. Kaito, le Netrunner de la démo, est livré avec le jeu.
- **Partie** : la partie en cours. Quand rien ne tourne, c'est d'ici qu'on commence une nouvelle campagne, qu'on en reprend une ou qu'on crée un personnage.
- **Carte** : la carte de la campagne en cours.
- **MJ de ce PC** : le modèle retenu, son budget de réflexion, et sa qualification.
- **Réglages du jeu** : le combat à pied et l'habillage des cartes.

Les pastilles du haut disent si un MJ est qualifié et où en est la partie. Le Journal et les Paramètres viennent du socle commun.

## Jouer la démo

Une ruelle de Néo-Tokyo : tu joues Kaito, le Netrunner, contre deux gangers. Les dés sont vraiment aléatoires, chaque partie est différente. Accueil › « Jouer la démo » : elle se joue dans la page Partie, sans MJ ni carte graphique. La partie est sauvegardée dans `.Aria-JDR\demo_kaito.json`.

## Le MJ : le qualifier sur son PC

Page « MJ de ce PC » › « Qualifier le MJ ». La qualification se suit dans la page Partie ; elle prend plus d'une heure et occupe la carte graphique.

Le banc lit la VRAM de la carte graphique, choisit le contexte et le cache qui tiennent, puis fait jouer au modèle 88 situations, dont 23 pièges où il serait tenté de trancher sans les dés, de jouer à la place du joueur, de croire un faux souvenir, de lancer un sort que le personnage ne connaît pas, d'accorder de l'argent et du butin que le moteur n'a pas tirés, ou de décider lui-même d'une réputation, d'un indice ou de l'issue d'une mêlée. Kaito y joue avec son inventaire et son argent ; une partie des situations se joue dans un petit monde vivant, avec ses quartiers, ses factions et l'aléatoire du monde ; le combat à pied, que le code mène pendant que le MJ le raconte, a ses propres situations. Le MJ n'a d'office qu'un socle de vingt outils ; les autres sont rangés par famille (combat, poursuite et véhicules, commerce, missions et trame, soins et santé mentale, magie), que le moteur ou le MJ ouvrent selon la situation. Les situations de magie se jouent avec Elara, une mage, dans un univers de Fantasy étalon (`univers/fantasy.json`). Le banc garde le plus petit budget de réflexion qui passe : au moins 90 % des situations normales et tous les pièges, chacune réussie deux fois. Le résultat va dans `.Aria-JDR\profil_mj.json`. Si aucun modèle ne passe, il n'y a pas de MJ sur ce PC, et le profil d'avant reste en place.

La qualification enchaîne avec le banc du générateur d'univers, avec le modèle retenu : cinq cadres de référence (Osaka 2091, Arkham 1925, le Mékong en 1968, un royaume médiéval, Lyon en 2061), joués deux fois. Le code vérifie que rien d'anachronique ne reste, que les noms ne sont ni anglais ni fautifs, et que l'univers a de 15 à 30 parcours. Il garde le plus petit budget qui réussit au moins 9 essais sur 10 (`budget_generateur` dans le profil).

Un profil qualifié par la 0.3 reste valable : la 0.4 envoie au MJ le même prompt et les mêmes outils.

## Jouer avec le MJ

Tu écris ce que fait ton personnage, et le MJ retenu par le banc appelle le moteur puis raconte. Chaque jet s'affiche avant la narration, pour que tu voies toujours ce que disent les dés. Sous la saisie, des raccourcis : `état` (ta fiche, ton argent et ton niveau de vie ; le coût de la vie est débité tous les 7 jours de jeu, voir REGLES.md 13), `inventaire`, `carte`, `monde`, `pistes`, et « Quitter la session » : le MJ range la scène en cours dans la mémoire, puis viennent la progression des compétences et la sauvegarde. La partie est aussi sauvegardée après chaque action. Au lancement suivant, la campagne reprend là où tu l'as laissée, et le MJ te rappelle où vous en étiez.

**Une nouvelle campagne** (page Partie › « Nouvelle campagne ») : son nom, son genre, son cadre (écrit par toi, ou proposé par le MJ) et son ton, son type (contrat, courte, standard, longue, sans fin), puis le personnage, créé sur place ou pris parmi tes personnages prêts pour ce genre, et son expérience (débutant, aguerri, vétéran). Les réglages sont préremplis selon le genre (REGLES.md 1.2). Le MJ adapte l'univers au cadre : tout ce qui apparaît après l'année du cadre est retiré par le code (sans année, le MJ la déduit du cadre), puis il retire ce qui n'a pas sa place, renomme ce qui jure et ajoute des parcours propres au cadre. L'univers est écrit une seule fois dans le dossier de la campagne (`univers.json`) et ne change plus ensuite. Vient la création du personnage, guidée : réponds « tout » pour que tout soit proposé d'un coup (les chiffres par le code, le nom et la personnalité par le LLM), ou avance pas à pas. Puis l'amorce : donne ton idée de départ en une phrase, ou laisse le jeu piocher un plan dans la bibliothèque ; le MJ en tire le passé de ton personnage, le lieu, les gens qu'il connaît et ce qui l'occupe, rangés dans la mémoire de la campagne (REGLES.md 5).

**Le monde vit** (REGLES.md 14) : une carte de districts et de quartiers tenus par des factions, des mêlées pour leur contrôle, des événements qui tombent sans prévenir, des offres de mission, et une trame avec son antagoniste et son secret. La page Carte dessine cette carte : un point par quartier, coloré par la faction qui le tient, les districts en halo, un anneau cyan là où tu es, un anneau orange sur les quartiers disputés. Un clic donne la fiche du quartier et « S'y rendre » écrit à ta place « Je me rends à… » dans la partie, pour un quartier voisin du tien. Le hasard du monde est tiré par le moteur et non inventé par le MJ (REGLES.md 15) : les noms des PNJ, leurs chiffres d'après le rôle et la menace que le MJ choisit, le temps qu'il fait, les lieux de chaque quartier, les rencontres de rue. Les tables de rôles, de lieux et de rencontres n'existent pour l'instant que pour le Cyberpunk ; les autres genres ont des tables génériques.

**En combat à pied** (à mains nues, au couteau, au pistolet, au fusil), c'est le code qui mène : il joue les ennemis avec une petite IA (un bretteur fonce, un tireur s'abrite et vise ; chacun tient compte de son moral, de son arme et du couvert), et à ton tour il t'offre un menu de boutons (clic ou touches 1 à 9) : attaquer, viser, recharger, débloquer, changer d'arme, te mettre à couvert, lancer un sort à une cible, stabiliser un blessé, parler, tenter autre chose, fuir, terminer le tour. Les options impossibles sont grisées, avec la raison. Le combat se joue sur une carte en cases hexagonales (REGLES.md 7.11), dessinée au-dessus du journal : les obstacles, les pions de chaque camp, celui dont c'est le tour, et en cyan les cases que tu peux atteindre ; dans « Se déplacer… », un clic sur une destination numérotée la choisit. Les deux cartes prennent l'habillage du genre : Néon (Cyberpunk, Science-fiction), Parchemin (Fantasy), Gothique (Dark fantasy, Horreur), État-major (Militaire, Contemporain), Rouille (Post-apo) ; les Réglages du jeu permettent d'en imposer un. Le MJ raconte chaque round à partir des faits que le code lui donne, sans chiffre et sans rien décider à ta place. Dans les Réglages du jeu, tu choisis quand il raconte (à chaque round, à la fin seulement, ou jamais), si tu vois les PV exacts des ennemis et si tu choisis ta défense à chaque attaque. Un essai est éteint par défaut : laisser le MJ choisir les actions des ennemis (le code garde toujours une IA de repli). Les combats avec un drone, une arme de zone, un lanceur de sorts ou un véhicule se jouent avec le MJ aux commandes : le moteur tient le tour de parole et écrit à chaque fin de round la fiche du combat (`combat.md`).

**La mémoire** : chaque campagne a son dossier, par exemple `.Aria-JDR\campagnes\neo-tokyo-kaito\`, avec sa sauvegarde, la fiche du combat en cours et sa mémoire, en trois fichiers Markdown que tu peux lire et retoucher : `souvenirs.md` (le journal, avec les combats et les scènes terminés), `pnj.md` (les PNJ rencontrés, leur rôle, leur attitude et leur état ; un mort reste mort) et `fils.md` (les quêtes, promesses, dettes et menaces). Le MJ écrit sa mémoire avec ses outils, et le moteur la vérifie. À chaque requête, il en reçoit un résumé de taille bornée ; quand la conversation devient trop longue pour le modèle, les plus vieux échanges sont oubliés, mais pas la mémoire.

## Où sont tes données

Tout est dans `%USERPROFILE%\.Aria-JDR` (le tableau commun est dans [docs/GUIDE.md](docs/GUIDE.md)). En plus de ce que gardent toutes les applis Aria :

- `campagnes\` : une par campagne, avec sa sauvegarde, sa mémoire en Markdown et son univers ;
- `personnages\` : les personnages préparés à l'avance ;
- `corbeille\` : les campagnes mises à la corbeille, qui ne sont pas effacées ;
- `profil_mj.json` : le MJ retenu sur ce PC et le réglage du serveur qui va avec ;
- `banc_*.json`, `banc_generateur.json` : le détail des bancs ;
- `serveur_*.log`, `serveur_jeu.log` : les journaux du serveur llama ;
- `demo_kaito.json` : la sauvegarde de la démo.

Aucun mot de passe ni clé n'y est gardé. Les réglages du jeu sont dans `reglages.json`, sous la clé `appli`.

## Mises à jour

Comme toute appli Aria (voir [docs/GUIDE.md](docs/GUIDE.md)) : au lancement, si la case des Paramètres le permet, une requête vers la page des versions de ce dépôt ; rien ne s'installe sans ton clic. Tes campagnes, tes personnages et le profil du MJ ne bougent pas. Après une mise à jour, requalifie le MJ si les notes de la version le demandent (le prompt du MJ peut avoir changé).

## Sécurité

- **Droits** : le jeu se lance sans droits administrateur.
- **Connexions sortantes** : vers Internet, seulement les mises à jour, en HTTPS : `api.github.com` au lancement (la case des Paramètres la coupe), et `github.com`, qui redirige vers son hôte de téléchargement, pour le zip sur ton clic. Sinon, le jeu lance le serveur llama sur ton PC et lui parle sur `127.0.0.1:8080`, rien d'autre. L'interface est la fenêtre du jeu : aucun port n'est ouvert pour elle.
- **Secrets** : aucun.

Pour signaler une faille : voir [SECURITY.md](SECURITY.md).

## Limites à connaître

- **La 0.4 est un portage tout neuf** : chaque module a été vérifié contre la 0.3 (tests traduits, parties et combats rejoués à graine égale, mêmes requêtes au MJ), et le moteur a joué une courte partie réelle avec Qwen3.8 27B (univers, amorce, trois actions, sauvegarde). Mais le jeu n'a pas encore été joué dans sa fenêtre, ni sur une longue partie.
- **Sans MJ qualifié, aucune campagne ne démarre** : au premier lancement, qualifie-le dans « MJ de ce PC ». Interrompre la qualification laisse le profil actuel tel quel.
- **Une seule partie à la fois**, et la réponse du MJ arrive d'un bloc, après quelques dizaines de secondes, pas mot à mot. Créer un univers prend plusieurs minutes : la page affiche depuis combien de temps le jeu travaille. Pour arrêter une partie, « Interrompre la partie » (elle est sauvegardée) ou « Quitter la session ».
- **Un seul matériel essayé, un seul modèle qualifié** : une RTX 4080 SUPER, Qwen3.8 27B (Gemma 4 26B tourne mais n'a pas passé le banc). Le banc mesure, il ne garantit pas : une situation peut réussir une fois et échouer la suivante.
- **Le MJ est un LLM** : le moteur tire les dés et tient les chiffres, mais la narration peut se tromper ou s'écarter de la scène.
- **Le combat mené par le code est jeune** : l'IA des ennemis est réglée par un simulateur et le récit du MJ est vérifié par le banc, mais peu de combats ont été joués en entier. Les ennemis choisis par le MJ restent un essai éteint par défaut.
- **Aucune partie longue n'a été mesurée** : les mesures viennent du banc, pas de campagnes jouées.

Mises à jour : l'empreinte SHA-256 vérifie que le téléchargement est intact, pas d'où il vient. La provenance repose sur le compte GitHub de l'auteur, sur les releases immuables et sur l'attestation jointe à chaque zip. Si le compte de l'auteur était compromis, une version piégée pourrait quand même être proposée.

Projet personnel, sans audit de sécurité indépendant.

## Provenance des composants

L'exe embarque Tauri et les crates Rust de l'appli, les paquets npm de l'interface et les polices Space Grotesk et IBM Plex Mono : le détail est dans [LICENCES-TIERS.txt](LICENCES-TIERS.txt). WebView2 vient de Windows. Le serveur llama et les modèles, que tu télécharges toi-même, ont leurs propres licences : lis-les avant de les utiliser.

## Compiler soi-même

Il faut Rust (installé par rustup, à la version de `rust-toolchain.toml`), les Build Tools de Visual Studio (compilateur MSVC et SDK Windows 11) et Node.js (version de `.node-version`). Puis :

```powershell
.\build.ps1
```

L'exe est dans `.work\sortie\Aria-JDR.exe`. `.\tools\empaqueter.ps1` en fait le zip de la version et son empreinte dans `.work\release\`. La reproductibilité à l'octet n'a pas été vérifiée : pour une version publiée, compare avec l'attestation (`gh attestation verify <zip> --repo ZedjeK/Aria-JDR`). L'exe de la 0.3 se construit depuis le tag `v0.3.0` (voir le README de ce tag).

## Structure

```
moteur/         le moteur du jeu en Rust : règles, dés, combat, monde, MJ, bancs
appli/          l'exe Windows : fenêtre Tauri, posée sur le socle commun des applis Aria
interface/      l'interface (Svelte 5, TypeScript)
python/         la version 0.3 en Python, référence du portage : moteur (aria/), interface web (appli/), tests (tests/)
prompts/        les prompts du MJ
univers/        les univers en JSON
bibliotheque/   parcours, armes, armures, implants, véhicules, magie
tools/          version, tests, icône, licences, empaquetage, vérification de release, protections du dépôt
docs/           la fiche projet (FICHE.md), le guide et le contrat communs, les décisions, les notes de version
REGLES.md       le livre de règles
build.ps1       construit l'exe dans .work\sortie
```

## Lancer les tests

L'appli Rust, le moteur et l'interface :

```powershell
.\tools\tester.ps1
```

Le moteur Python de référence (depuis un environnement où `python\requirements.txt` est installé) :

```powershell
Set-Location python
python -m pytest
```

## Licence

Code et règles sous licence [MIT](LICENSE).
