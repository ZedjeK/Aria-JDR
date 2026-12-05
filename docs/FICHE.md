# Fiche projet : Aria JDR

Ce que cette appli a de propre. À relire avant toute modification, et à tenir à
jour quand l'appli change.

| | |
| --- | --- |
| Nom | Aria JDR (dépôt et exe : `Aria-JDR`) |
| Promesse | Un jeu de rôle solo : un LLM local raconte, le code arbitre les règles. |
| Élément orange du logo | un d20 vu de face (un icosaèdre, dix faces visibles), posé entre les jambages du A |
| Fond animé | des d20 (un hexagone et son triangle central) qui traversent la zone principale de gauche à droite en roulant ; hauteur, taille et départ tirés au hasard à chaque passage, 2 à 5 par défaut, un passage dure 14, 7 ou 3,5 s. Réglable, coupé si le système demande moins d'animations |
| Stack | Rust, Tauri 2, Svelte 5 (TypeScript). Portage en cours depuis la version 0.3 en Python (FastAPI) : le moteur Python reste dans `python\` comme référence jusqu'à la fin du portage, puis il est retiré |
| Socle | la version épinglée dans `appli/Cargo.toml` et `interface/package.json` |
| Modules en option | aucun pour l'instant ; le MJ prendra les moteurs locaux partagés (`moteurs`) et la carte graphique (`carte_graphique`) |
| Moteurs et modèles | le serveur llama (fork PrismML de llama.cpp) et des modèles GGUF, dans le dossier commun `%USERPROFILE%\.Aria` (décision 0009). Modèle qualifié : Qwen3.8 27B (Q3_K_XL). Le jeu ne télécharge aucun modèle : il les cherche là où l'utilisateur les a rangés. Plage de versions du serveur : à fixer avec le portage du MJ |
| Droits administrateur | non |
| Démarrage automatique | non |
| Installation | dans `%USERPROFILE%\.Aria-JDR\programme`, comme toute appli Aria (décision 0008) |
| Port local (interface web) | aucun. Le serveur llama, lancé par le jeu, écoute sur `127.0.0.1:8080` |
| Données de l'utilisateur | `%USERPROFILE%\.Aria-JDR` : campagnes, personnages prédéfinis, profil du MJ, réglages, journal, corbeille ; secrètes : aucune |
| Écritures hors du dossier de données | le raccourci du Bureau, sur accord à l'installation ; le registre du dossier commun `%USERPROFILE%\.Aria` (quelle appli utilise quel modèle et quel moteur) |
| Données reprises d'une ancienne version | tout le dossier `%USERPROFILE%\.Aria-JDR` de la version 0.3 (Python), lu tel quel : campagnes, personnages, corbeille, profil du MJ. Les modèles et le serveur llama de `%USERPROFILE%\Aria-LLM` sont proposés au déplacement vers `%USERPROFILE%\.Aria` |
| Connexions sortantes | vers Internet, seulement les mises à jour, en HTTPS : `api.github.com` (`releases/latest` de ce dépôt) pour chercher une nouvelle version, et `github.com` avec l'hôte de téléchargement vers lequel il redirige, pour le zip. Sinon `127.0.0.1:8080` seulement (le serveur llama) |
| Composants tiers embarqués | Tauri et les crates Rust de l'exe, les paquets npm de l'interface, les polices Space Grotesk et IBM Plex Mono : voir `LICENCES-TIERS.txt`. WebView2 vient de Windows. Le serveur llama et les modèles ne sont pas embarqués |
| Réussite de la v0.1 | le banc qualifie un MJ sur la carte de référence : les 21 pièges et au moins 90 % des situations normales, chacune réussie deux fois (80 situations ; atteint le 2026-11-15 avec Qwen3.8 27B sur une RTX 4080 SUPER) |
| Prochaine version : objectif | 0.4 : le jeu entier en Rust, à parité avec la 0.3 (mêmes règles, même banc, mêmes campagnes) |
| Non-objectifs | le multijoueur avant que le solo soit fini ; piloter l'interface web d'un service de chat ; une version pour macOS ou Linux |
| Plateformes | Windows 11 et Windows 10 22H2, en 64 bits |
| Budget | exe de 20 Mo au plus (relevé dans BUILDINFO.txt) ; mémoire au repos de 150 Mo au plus, hors serveur llama ; ouverture en 2 s au plus. Relevés : à tester |

Les lignes « à renseigner » se complètent avant la première ligne de code.
