# Journal des versions

Un bloc par version, le plus récent en haut. Les notes complètes d'une version
sont dans `docs/releases/`.

## Non publié

### Ajouté

- Les Paramètres montrent le chemin du dossier des données et l'ouvrent dans l'Explorateur.

### Corrigé

- Une page dont l'affichage échoue le dit et se recharge : elle se vidait sans un mot.
- Le journal ne perd plus de ligne quand une mise à jour relance le jeu, dès que les deux versions ont ce correctif.
- « Ouvrir le dossier des données » marche aussi quand son chemin a une virgule, et dit si le dossier a disparu.

## 0.4.1

### Ajouté

- La page « MJ de ce PC » liste les modèles que le jeu accepte, avec leur nom de fichier exact, et dit lesquels sont présents.

### Modifié

- « Désinstaller » nomme tes campagnes et tes personnages parmi ce que « Supprimer aussi mes données » efface.

### Corrigé

- Une partie ou une qualification démarre bien plus vite : le jeu relisait sans cesse le début du modèle avant de lancer le serveur du MJ, près d'une minute sur un portable.
- Fermer le jeu pendant une partie ou une qualification arrête aussi le serveur du MJ : il restait ouvert, avec la mémoire de la carte graphique. S'il attendait ton action, la partie est sauvegardée d'abord, combat à pied compris.
- Une mêlée de factions ne fait plus planter la carte du combat : deux adversaires du même nom y sont maintenant numérotés.
- Nouvelle campagne : le cadre et l'année que tu écris comptent même sans nom d'univers. Ils étaient ignorés sans un mot.
- Une création arrêtée avant son univers ne bloque plus le nom de la campagne.
- Un personnage mort qui a encore un point de destin se reprend : sa campagne était affichée comme perdue.
- Les quartiers de la carte et les destinations d'un combat se lisent et s'activent avec un lecteur d'écran.
- Après « Interrompre », la page Partie dit que l'arrêt est demandé, et ce qu'il attend.
- « Interrompre la partie » demande confirmation, comme dans la 0.3, et dit ce qui se garde ou se perd : un clic de travers pouvait arrêter une qualification de plus d'une heure.
- La démo, la qualification, la création d'un personnage et « S'y rendre » ouvrent la page Partie, comme dans la 0.3.
- La page Partie dit tout de suite qu'une qualification tourne : elle affichait « Aucune partie n'est ouverte » le temps de charger le modèle.
- Une campagne se reprend aussi depuis la page Campagnes, comme dans la 0.3.
- « Ouvrir le dossier des données », perdu depuis la 0.3, revient dans la page Campagnes : la mémoire de tes campagnes s'y lit et s'y retouche.
- Sans serveur du MJ, le jeu montre où le ranger, dans le dossier commun, au lieu de l'emplacement de la 0.3.
- Nouvelle campagne : le champ de l'année n'est plus trop étroit pour son texte d'aide.
- Personnages : la ligne d'un personnage ne répète plus son nom, son genre et « livré avec le jeu ».

## 0.4.0

### Ajouté

- Le Journal note quand la réflexion du MJ a été coupée par son budget et sa narration redemandée : une fuite de son raisonnement dans le texte se comprend ainsi après la partie.
- `tools\proteger-depot.ps1`, repris du dépôt modèle : il pose et relit les protections GitHub du dépôt (fusion en squash, rulesets de la branche par défaut et des tags `v*`, check `tests` exigé, règle CodeQL, signalement privé, alertes et correctifs Dependabot, secret scanning, releases immuables, actions épinglées par SHA), après avoir enregistré l'état d'avant dans `.work\`.
- `.github/release.yml` : les notes générées par GitHub rangent les PR par label de type (Nouveautés, Corrections, Sécurité, Dépendances, Documentation, CI et outils du dépôt, Autres changements).
- Le modèle de PR (`.github/pull_request_template.md`) et les formulaires d'issue (`.github/ISSUE_TEMPLATE/` : bug, idée ; les failles passent par le signalement privé), repris du dépôt modèle.
- `tools\proteger-depot.ps1` crée aussi les labels de type qui manquent (repris du dépôt modèle).
- `.github/release-notes.md`, le modèle des notes de version auquel renvoyaient `docs/releases/LISEZ-MOI.md` et `tools/verifier-release.ps1` sans qu'il existe.

### Modifié

- **Le jeu est réécrit en Rust**, sur la stack commune des applis Aria (Rust, Tauri 2, Svelte 5) et le socle du dépôt modèle : le moteur dans `moteur\` (règles, dés, combat et son IA, monde vivant, aléatoire, économie, univers et générateur, création, amorce, mémoire, MJ et ses outils, bancs, démo, simulateur), l'exe dans `appli\`, l'interface dans `interface\`. Les règles, le banc, les prompts et le format des campagnes sont ceux de la 0.3 : les tests de la 0.3 sont traduits, et à graine égale les deux moteurs tirent les mêmes dés, envoient au MJ les mêmes requêtes et écrivent les mêmes sauvegardes (vérifié sur des mondes, des combats menés par le code ou par le menu, les 88 situations du banc et trois parties complètes).
- **Le jeu s'ouvre dans sa fenêtre**, et non plus dans le navigateur : plus de serveur web local (`127.0.0.1:8420`), ni de jeton d'instance. Il s'installe dans `%USERPROFILE%\.Aria-JDR\programme`, se met à jour et se désinstalle comme toute appli Aria (`docs/GUIDE.md`) ; le Journal, les Paramètres, l'export du diagnostic et la restauration des sauvegardes viennent du socle.
- Les pages : Accueil (le MJ de ce PC, la démo sans MJ), Campagnes (et la corbeille), Personnages, Partie (d'où l'on commence une campagne, en reprend une ou crée un personnage), Carte, MJ de ce PC (et sa qualification), Réglages du jeu (le combat à pied, l'habillage des cartes). Les pastilles du haut disent si un MJ est qualifié et où en est la partie.
- Le serveur llama et les modèles se rangent de préférence dans le dossier commun des applis Aria, `%USERPROFILE%\.Aria\moteurs\llama-prism\<version>\` et `%USERPROFILE%\.Aria\modeles\` (décision 0009) ; `%USERPROFILE%\Aria-LLM` reste lu à défaut.
- Arrêter une partie (« Interrompre la partie ») la sauvegarde avant de la fermer ; la 0.3 ne sauvegardait qu'après chaque action.
- La météo chiffre ce qui restait une consigne au MJ (REGLES.md 15.3) : suivre une piste −20 sous la pluie et +10 dans la neige (case `piste` de `test_competence`) ; 1 point de dégâts par période passée dehors sans armure sous la pluie acide (case `dehors` d'`avancer_temps`) ; −10 à chacun de ceux qui courent dans une poursuite à pied sous la neige (case `dehors` de `debut_poursuite`) ; un repos pris dehors pendant la canicule ne rend rien (case `dehors` de `repos`).
- Un lieu caché ne se révèle plus sur n'importe quelle Investigation réussie : il faut que le personnage fouille le quartier pour y trouver un lieu, une personne ou une rumeur (case `fouille_quartier` de `test_competence`, REGLES.md 15.4).
- Un véhicule tout-terrain ou blindé qui rate son test devant un barrage force le passage : il n'est pas bloqué, mais prend −20 au jet opposé (REGLES.md 12.3).
- Le prompt du MJ dit quand cocher ces cases. Au banc, deux situations de plus (suivre une piste sous la pluie, ratisser un quartier) : 88 situations dont 23 pièges.
- Interrompre la partie pendant un combat à pied ne le fait plus disparaître : à la reprise, il recommence au début de ton dernier tour, avec ta fiche telle qu'elle était à ce moment-là (REGLES.md 7.8). Le combat classique, mené par le MJ, reste perdu à l'interruption, comme avant.
- Depuis les premiers essais de la 0.4, le socle des applis Aria passe de la 2.3.0 à la 2.21.0, avec son contrat, ses scripts et ses workflows. Lancer l'exe d'un zip pendant que le jeu est ouvert demande de le quitter d'abord ; « Annuler » à la proposition d'installation ne laisse plus de dossier derrière lui ; une mise à jour montre sa progression et s'annule, et une mise à jour ratée ne fait plus perdre la version gardée ; les réglages ne reviennent plus à leur valeur d'origine quand un autre programme tient leur fichier ; le bilan de la désinstallation nomme les dossiers que le jeu garde ; le fond montre une image immobile quand Windows demande moins d'animations ; le Journal ne note plus le nom d'un fichier restauré ; dans une petite fenêtre, le titre et les boutons d'un dialogue restent en vue.
- Nouveau logo : la cartouche de la famille Aria, avec un d20 en symbole.
- Le fond animé fait rouler des d20, comme le dit la fiche.
- La 0.3 en Python passe dans `python\` (moteur, interface web, tests), où elle reste la référence ; ses tests tournent dans un workflow à part (`python.yml`). Les prompts du MJ passent dans `prompts\`, à la racine, à côté des univers et de la bibliothèque, communs aux deux moteurs.

### Corrigé

- Une mise à jour ne s'installe plus pendant une partie ou un banc.
- Si le serveur du MJ s'arrête en pleine partie, le jeu le relance et reprend le tour, au lieu de répondre « Réessaie » à chaque fois. S'il ne redémarre pas, le jeu le dit. Le journal du serveur arrêté reste dans `serveur_arret.log`.
- Une question « Entrée pour… » de la page Partie se valide avec un champ vide : il fallait taper un mot pour valider son personnage ou garder une proposition.
- Le MJ qualifié n'est plus dit « non qualifié » quand le dossier commun des applis Aria contient d'autres modèles que ceux du jeu.
- Quand le MJ ne propose pas de début de campagne valide, il ouvre la campagne avec ton plan, ton quartier, ses lieux et qui les tient, et la consigne de ne nommer aucun autre lieu. Avant, il ne recevait rien et inventait des lieux et des PNJ absents de la campagne. Le jeu te dit aussi pourquoi sa proposition a été refusée, ou que le MJ n'a pas répondu.
- Quand la réflexion du MJ est coupée par son budget, sa réponse est redemandée sans réflexion, pour que son raisonnement ne déborde plus dans le texte de la partie.
- Pendant un combat, le MJ reçoit les positions de fin de round, en mots, avec la consigne de s'y tenir et de ne jamais raconter une blessure plus grave que l'état que donne le moteur.
- Quand plusieurs versions du serveur llama sont rangées dans le dossier commun, le jeu lance la plus récente : il comparait leurs numéros comme du texte et pouvait préférer `b9999` à `b12128`.
- Les réglages du combat à pied et l'habillage des cartes de la 0.3 passent dans la 0.4 : ils revenaient à leur valeur d'origine dès la fermeture de l'assistant du premier lancement. Si un essai de la 0.4 les a déjà perdus, restaure la plus ancienne copie de `reglages.json` dans la page « Journal » (« Sauvegardes »), puis relance le jeu : ils reviennent, et l'assistant du premier lancement se rouvre une fois.
- Requalifier le MJ seul (`python -m aria.banc`) effaçait du profil le budget du générateur, mesuré par son propre banc : le jeu créait alors univers, personnages et amorces avec le budget du MJ, sans mesure. Le budget du générateur est désormais gardé quand le modèle et la carte graphique ne changent pas, et le banc dit sinon de relancer celui du générateur.

### Retiré

- Le menu en console (`python -m aria`) et les options de la ligne de commande (`aria.jeu --campagne…`, `aria.banc --tous`, `--budgets`) : tout se fait dans la fenêtre. Ils restent dans `python\` pour la 0.3.
- L'exe PyInstaller, qui se décompressait dans `cache\` à chaque lancement.

## 0.3.0

### Ajouté

- La carte de la campagne dans l'interface (onglet Carte) : les quartiers placés par le moteur (`aria/carte.py`), colorés par faction, avec les districts, le quartier du joueur, les quartiers disputés, une fiche au clic (contrôle, réputation, lieux connus) et « S'y rendre » pour un quartier voisin. Route `GET /api/carte`.
- Le moteur de la carte de combat en cases hexagonales (`aria/grille.py`, REGLES.md 7.11) : distances, déplacements (obstacles, terrain difficile, alliés traversables), ligne de tir et couvert, portées en cases. Un `Combat` peut porter une carte : la portée, le contact, la ligne de tir et le couvert y sont vérifiés, « repousser » fait reculer d'une case.
- Le générateur des cartes de combat (`aria/carte_combat.py`) : six lieux (ruelle, entrepôt, bar, toit, parking, couloir), la densité d'obstacles selon le décor (blindés en fortifié), un peu de terrain difficile, les deux camps posés à leur distance de départ (12 cases, 8 dans un lieu exigu, 6 en embuscade) et reliés à pied, les renforts par leur bord.
- Le combat à pied se joue sur la carte (REGLES.md 7.11) : `debut_combat` prend le lieu et le décor (ruelle encombrée par défaut) et dessine la carte avec des dés à part ; l'IA se déplace (le bretteur va au contact, le tireur se poste à couvert à portée, le fuyard gagne le bord) ; le menu du joueur propose « Se déplacer… », grise les cibles hors de portée avec leur raison, et la fuite mène vers le bord ; l'écran et le journal donnent les positions en mots ; un sort à une cible porte 20 cases avec la ligne de tir et le couvert de la carte ; le simulateur joue sur des cartes générées.
- La carte du combat dans l'interface (onglet Partie, au-dessus du journal) : les cases hexagonales, les obstacles selon leur type, les pions de chaque camp, celui dont c'est le tour, les cases que le joueur peut atteindre ; dans « Se déplacer… », les destinations du menu numérotées sur la carte, qu'un clic choisit. Les PV des ennemis n'y figurent que si le réglage « PV exacts » est coché. Route `GET /api/combat`.
- Cinq habillages des cartes, selon le genre de la campagne (`aria/habillages.py`) : Néon (Cyberpunk, Science-fiction), Parchemin (Fantasy), Gothique (Dark fantasy, Horreur), État-major (Militaire, Contemporain), Rouille (Post-apo). Chacun a ses couleurs, sa police et la forme de ses pions, sur la carte de la campagne comme sur celle du combat. Le réglage « Habillage » des cartes en impose un (`cartes.habillage` dans `reglages.json`). Parchemin et Gothique utilisent Georgia, Rouille Segoe Print : des polices livrées avec Windows, rien n'est embarqué.
- Au banc, trois situations sur le lieu et le décor d'un combat à pied (un bar, un toit nu, un parking barricadé de fourgons blindés) : 86 situations dont 23 pièges.
- Les mises à jour intégrées (`appli/mises_a_jour.py`, reprises de la stack `python-fastapi` du modèle) : au lancement, l'exe cherche une nouvelle version sur la page des versions du dépôt (case « Chercher une nouvelle version au lancement », cochée par défaut, et bouton « Rechercher maintenant » dans les Réglages) ; un bandeau la propose ; sur le clic « Installer la mise à jour », jamais pendant une partie ou un banc, le jeu télécharge le zip, vérifie sa taille et son empreinte SHA-256, garde la version en cours dans `sauvegardes\versions\`, remplace ses fichiers là où il tourne et se relance. Routes `GET /api/mise-a-jour`, `POST /api/mise-a-jour/chercher` et `POST /api/mise-a-jour/installer`.

### Modifié

- Le jeu se connecte à Internet pour ses mises à jour, et seulement pour elles : `api.github.com` au lancement (le réglage le coupe), `github.com` pour le zip sur le clic d'installation. La fiche et le README le disent ; ils ne promettent plus qu'aucune version ne sortira avant les mises à jour intégrées.
- Le message de fin (Quitter, mise à jour installée) prend toute la largeur de la page.
- Le prompt du MJ lui demande de donner à `debut_combat` le lieu le plus proche de la scène et le décor (dégagé, encombré, fortifié) : le code en dessine la carte du combat.

## 0.2.0

### Ajouté

- Le combat à pied mené par le code (REGLES.md 7.8) : le moteur choisit l'action des ennemis avec une IA par profil (bretteur, tireur) qui tient compte du moral, de l'arme, du couvert et du nombre d'attaquants par cible ; le MJ ne tire plus leurs dés.
- Le menu du joueur en combat : attaquer, viser, recharger, débloquer, changer d'arme, se mettre à couvert, lancer un sort à une cible, stabiliser, parler, autre action, fuir, terminer le tour. Dans la page, des boutons (clic ou touches 1 à 9), les options impossibles grisées avec leur raison ; dans la console, un menu numéroté.
- Le récit du combat par le MJ, sans outils et à partir des faits du code (sans chiffre, sans fait inventé, sans rien décider à la place du joueur), à chaque round, à la fin seulement ou jamais ; à la fin, `fin_combat` avec les moments forts, et un repli du code si le MJ se tait.
- Les réactions du joueur : choisir sa défense à chaque attaque et le bonus d'une réussite majeure, selon le réglage.
- Les réglages de combat dans la page : moment du récit, PV exacts des ennemis, choix de sa défense, ennemis choisis par le MJ.
- Un essai, éteint par défaut : le plan du round par le MJ (une requête par round, intentions fermées, 25 secondes au plus, repli sur l'IA du code).
- Un simulateur de combats (`aria/simulateur_combat.py`, sept scénarios) et un mini-banc du plan (`python -m aria.banc_plan`).
- Au banc, dix situations de combat à pied (récits, « Parler », « Autre action », fuite, déclenchement) : 83 situations dont 23 pièges.

### Modifié

- Le prompt du MJ allège sa section combat quand le code mène ; les combats avec drone, arme de zone, lanceur de sorts ou véhicule restent menés par le MJ comme avant (`aria/prompts/combat_classique.md`).
- En combat à pied, le MJ n'a que les outils dont il a besoin (état, jets, choc, destin, PNJ, inventaire, fin du combat) ; appeler un outil de combat renvoie une erreur qui le dit.
- Fuir : le MJ clôt le combat puis ouvre la poursuite.
- Les réglages de l'interface se fusionnent avec l'existant au lieu de l'écraser.
- Le banc compare les récits sans tenir compte de l'apostrophe typographique du modèle.

## 0.1.0

### Ajouté

- Première version d'Aria JDR.
- Le dépôt suit le modèle des applis Aria : fiche projet, licences des composants, sécurité, interface commune des scripts (`build.ps1`, `tools\tester.ps1`, `tools\version.ps1`) et chaîne de release.
- Le logo d'Aria JDR (le A glitché néon de la famille Aria, avec un d20 orange entre les jambages) et l'icône de l'exe, en plusieurs tailles.
- L'interface web locale d'Aria JDR, sur le squelette `python-fastapi` du modèle : serveur sur `127.0.0.1:8420` gardé par un jeton, réglages (dont le fond animé de d20), journal, sauvegardes, instance unique.
- La gestion dans l'interface : les campagnes (avec l'étape où en est chacune), la corbeille (restaurer, vider), les personnages prêts, le MJ retenu sur ce PC et le dossier des données.
- La qualification du MJ dans l'interface (Réglages) : le banc, puis celui du générateur d'univers, avec la progression à l'écran et la possibilité de l'interrompre sans toucher au profil actuel.
- La partie dans l'interface : reprendre une campagne, en commencer une nouvelle (formulaire), créer un personnage, jouer avec le MJ (saisie, boutons d'état, d'inventaire, de carte, de monde et de pistes), interrompre. Le moteur tourne dans un fil du serveur ; la page relit le fil de la partie si on la recharge.

### Modifié

- L'exe ouvre l'interface web dans le navigateur au lieu du menu en console, qui reste disponible depuis les sources (`python -m aria`). 
- Pendant que le jeu travaille, la page dit depuis combien de temps, et le moteur annonce la création de l'univers (plusieurs minutes) avant qu'elle commence, au lieu de se taire.
- L'exe se décompresse dans `cache\` du dossier de données et non plus dans `%TEMP%`.
- `construire.ps1` devient `build.ps1` ; l'exe est construit dans `.work\sortie\` et non plus dans `dist\`.
- `jeu.lancer`, `jeu.mj_charge`, `personnages.creer` (nouveau, repris du menu console) et `banc_generateur.lancer` (nouveau, repris de sa ligne de commande) acceptent l'entrée et la sortie qu'on leur donne ; la console reste leur valeur par défaut.
