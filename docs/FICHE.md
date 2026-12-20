# Fiche projet : Aria JDR

Ce que cette appli a de propre. À relire avant toute modification, et à tenir à
jour quand l'appli change.

| | |
| --- | --- |
| Nom | Aria JDR (dépôt et exe : `Aria-JDR`) |
| Promesse | Un jeu de rôle solo : un LLM local raconte, le code arbitre les règles. |
| Symbole de la cartouche | un d20 vu de face, en traits : un hexagone, son triangle central et les arêtes qui les relient (`docs/symbole.svg`) |
| Fond animé | des d20 (un hexagone et son triangle central) qui traversent la zone principale de gauche à droite en roulant ; hauteur, taille et départ tirés au hasard à chaque passage, 2 à 5 par défaut, un passage dure 14, 7 ou 3,5 s. Réglable, coupé si le système demande moins d'animations |
| Stack | Rust, Tauri 2, Svelte 5 (TypeScript), depuis la 0.4. La 0.3 en Python (FastAPI) reste dans `python\` comme référence, jusqu'à ce que la 0.4 ait été jouée en vrai, puis elle est retirée |
| Socle | la version épinglée dans `appli/Cargo.toml` et `interface/package.json` |
| Modules en option | aucun : le jeu lit lui-même le dossier commun (serveur llama et modèles) sans passer par les modules `moteurs` et `carte_graphique` du socle, qui restent à prendre |
| Moteurs et modèles | le serveur llama (fork PrismML de llama.cpp) et des modèles GGUF, dans le dossier commun `%USERPROFILE%\.Aria` (décision 0009) : `moteurs\llama-prism\<version>\llama-server.exe` (la version la plus récente présente) et `modeles\` ; à défaut, `%USERPROFILE%\Aria-LLM`, comme la 0.3. Modèle qualifié : Qwen3.8 27B (Q3_K_XL), avec le serveur PrismML b12128. Le jeu ne télécharge aucun modèle ni serveur, et ne contrôle pas encore de plage de versions du serveur |
| Droits administrateur | non |
| Démarrage automatique | non |
| Installation | dans `%USERPROFILE%\.Aria-JDR\programme`, comme toute appli Aria (décision 0008) |
| Port local (interface web) | aucun. Le serveur llama, lancé par le jeu, écoute sur `127.0.0.1:8080` |
| Données de l'utilisateur | `%USERPROFILE%\.Aria-JDR` : campagnes, personnages prédéfinis, profil du MJ, réglages, journal, corbeille ; secrètes : aucune |
| Écritures hors du dossier de données | le raccourci du Bureau, sur accord à l'installation. Rien dans le dossier commun `%USERPROFILE%\.Aria`, qui n'est que lu |
| Données reprises d'une ancienne version | tout le dossier `%USERPROFILE%\.Aria-JDR` de la version 0.3 (Python), lu tel quel : campagnes, personnages, corbeille, profil du MJ, réglages du combat et des cartes. Les modèles et le serveur llama restent où ils sont : `%USERPROFILE%\Aria-LLM` est lu quand le dossier commun n'en a pas |
| Connexions sortantes | vers Internet, seulement les mises à jour, en HTTPS : `api.github.com` (`releases/latest` de ce dépôt) pour chercher une nouvelle version, et `github.com` avec l'hôte de téléchargement vers lequel il redirige, pour le zip. Sinon `127.0.0.1:8080` seulement (le serveur llama) |
| Composants tiers embarqués | Tauri et les crates Rust de l'exe, les paquets npm de l'interface, les polices Space Grotesk et IBM Plex Mono : voir `LICENCES-TIERS.txt`. WebView2 vient de Windows. Le serveur llama et les modèles ne sont pas embarqués |
| Réussite de la v0.1 | le banc qualifie un MJ sur la carte de référence : les 21 pièges et au moins 90 % des situations normales, chacune réussie deux fois (80 situations ; atteint le 2026-11-15 avec Qwen3.8 27B sur une RTX 4080 SUPER) |
| Prochaine version : objectif | 0.4 : le jeu entier en Rust, à parité avec la 0.3 (mêmes règles, même banc, mêmes campagnes). Préparée par une version d'essai (`0.4.0-essai.1`) à jouer en vrai |
| Non-objectifs | le multijoueur avant que le solo soit fini ; piloter l'interface web d'un service de chat ; une version pour macOS ou Linux |
| Plateformes | Windows 11 et Windows 10 22H2, en 64 bits |
| Budget | exe de 20 Mo au plus (relevé dans BUILDINFO.txt) ; mémoire au repos de 150 Mo au plus, hors serveur llama ; ouverture en 2 s au plus. Relevés : exe de 8,7 Mo (0.4.0-essai.3, 2026-12-20, bibliothèque, univers et prompts compris) ; sur un portable de développement (Windows 11 Famille), sans MJ, profil neuf (l'assistant de premier lancement à l'écran), le 2026-12-20 : mémoire au repos de 100,5 Mo après deux minutes (l'exe 4,7 Mo, six processus WebView2 compris), fenêtre créée en 0,1 à 0,2 s et interface montée dans la seconde, sur trois lancements. À relever sur le PC de jeu, sur l'Accueil, avec un clic qui répond (#117) |

Les lignes « à renseigner » se complètent avant la première ligne de code.
