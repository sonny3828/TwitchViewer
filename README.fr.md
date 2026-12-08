[English](README.md) · **Français**

# TwitchViewer

[![Dernière Release](https://img.shields.io/github/v/release/sonny3828/TwitchViewer?style=flat&label=Release&color=9146ff)](https://github.com/sonny3828/TwitchViewer/releases/latest)
[![Build Windows](https://img.shields.io/github/actions/workflow/status/sonny3828/TwitchViewer/release.yml?style=flat&label=GitHub%20Actions)](https://github.com/sonny3828/TwitchViewer/actions/workflows/release.yml)
[![Stack](https://img.shields.io/badge/Rust%20%2B%20Tauri%20v2-Svelte%205-24292e?style=flat)](https://v2.tauri.app/)
[![Plateforme](https://img.shields.io/badge/Windows%20%7C%20Linux-x86__64-0078d6?style=flat)](https://github.com/sonny3828/TwitchViewer/releases)
[![License All Rights Reserved](https://img.shields.io/badge/License-All_Rights_Reserved-8b1e24?style=flat)](./LICENSE)

Application desktop Windows ultra-légère, écrite en **Rust + Tauri v2**, conçue pour automatiser en arrière-plan le suivi de vos chaînes Twitch, la récolte de points de chaîne, les Twitch Drops, le temps de visionnage et la détection de giveaways dans le chat.

Consultez [CHANGELOG.fr.md](CHANGELOG.fr.md) pour l'historique complet des versions.

---

## 1. Présentation

Contrairement aux outils basés sur Electron ou sur des navigateurs cachés (Chromium/Puppeteer), **TwitchViewer** fonctionne exclusivement au niveau **protocole réseau** :

- **Zéro lecteur vidéo et zéro décodage HLS** : aucune charge GPU ni bande passante vidéo.
- **Zéro navigateur headless** : pas d'instances Chromium cachées qui consomment plusieurs centaines de mégaoctets de RAM.
- **Destruction réelle de la WebView en veille** : cliquer sur la croix (`X`) de la fenêtre détruit complètement le processus WebView2 afin de libérer toute la mémoire graphique, tout en laissant uniquement le moteur Rust tourner dans le **System Tray** (objectif : **< 25–30 Mo de RAM** et proche de **0 % CPU**). Cliquer sur l'icône du System Tray recrée instantanément la fenêtre et synchronise l'état.

---

## 2. Aperçu

> *Emplacements préparés dans `docs/screenshots/` (`channels-view.png` et `giveaway-settings.png`).*

| Vue principale des chaînes (statuts, points hors ligne & badges 2 niveaux) | Paramètres du détecteur de giveaways & blacklist |
| :---: | :---: |
| ![Vue principale des chaînes](docs/screenshots/channels-view.png) | ![Paramètres de détection giveaways](docs/screenshots/giveaway-settings.png) |

---

## 3. Fonctionnalités principales

### Architecture multi-chaînes à 2 niveaux & Gestion simplifiée des 2 slots
- **Couche 1 — Visionnage actif (Spade `minute-watched`)** : bandeau **Slot 1** et **Slot 2** en haut de l'onglet Chaînes avec sélecteur direct de chaîne en ligne dans chaque slot, bouton **Libérer (`×`)**, modes **Auto (Priorités)** vs **Manuel (Verrouillé)** (libération auto dès qu'un live se coupe), boutons directs **`Slot 1` / `Slot 2`** sur chaque chaîne en ligne et 4 badges exclusifs (`SLOT 1`, `SLOT 2`, `CHAT`, `EN PAUSE`).
- **Couche 2 — Présence chat IRC authentifiée multiplexée** : toute chaîne active (`enabled`) hors Slot 1 / Slot 2 reste automatiquement en mode **`CHAT`** sur le WebSocket IRC authentifié (`wss://irc-ws.chat.twitch.tv:443`, en ligne et hors ligne via une file `JOIN` espacée de 650 ms) pour cumuler `!myuptime` / `!watchtime` auprès des bots tiers (**Nightbot**, **StreamElements**, **Wizebot**, **Streamlabs**…) et détecter les giveaways/raids. Aucun historique de messages n'est conservé en mémoire.

### Monitoring en temps réel & points hors ligne
- Pastille de statut **En ligne** (verte) / **Hors ligne** (rouge), catégorie, titre, nombre de viewers et **timers de visionnage en direct zéro-overhead** (`14m 20s` / `01:14:20`, distinguant Visionnage actif et Présence chat IRC, calculés côté UI uniquement à partir de timestamps Unix Rust).
- **Détection automatique du statut Abonné (`SUB` / `SUB T1–T3`) & filtre rapide `Sub`** : détecte votre abonnement et son palier (`×1,2` / `×1,4` / `×2,0`) sans appel API supplémentaire (GraphQL + IRCv3 `USERSTATE`), le mémorise hors ligne et affiche un badge sobre à côté du nom du streamer.
- **Compteur de points de chaîne affiché en permanence**, **y compris pour les chaînes hors ligne**, avec affichage du gain de session (`+450 pts`) et du **gain estimé par heure (`~XXX pts/h`)** uniquement sur les 2 chaînes en visionnage actif (intégrant dynamiquement le multiplicateur Sub et l'auto-claim des coffres bonus).
- Objectifs de temps de visionnage configurables par chaîne (notification ou notification + bascule automatique vers la chaîne suivante).

### Récolte automatique & maintien des Watch Streaks
- **Points de chaîne** via les heartbeats `minute-watched`, avec option **Prioriser les chaînes abonnées (Sub)** (`T3 → T2 → T1`, puis priorité manuelle) pour maximiser les multiplicateurs de points sur les 2 slots actifs Spade.
- **Coffres bonus (+50 pts)** réclamés automatiquement via **Hermes WebSocket** et sécurisés par un **fallback GraphQL léger toutes les 2 min 30** sur les chaînes en Visionnage Actif (avec fallback en mutation inline si Twitch fait tourner les hashes persistés).
- **Priorité Watch Streak** *(activée par défaut)* : lorsqu'une chaîne activée passe en ligne alors que les 2 slots Spade sont déjà occupés, l'ordonnanceur lui prête temporairement **1 slot non-Drops pendant 7 minutes** (une seule fois par session de live) afin de valider sa Watch Streak Twitch (+300 à +450 pts), puis rend automatiquement le slot à la chaîne prioritaire précédente sans jamais interrompre un Twitch Drop actif.
- **Catalogue complet Twitch Drops, Auto-Farm en 1 clic (`Auto-Switch`) & Résolution des conflits 2 slots** : affiche **toutes les campagnes Twitch Drops actives** sous forme de cartes accordéon compactes repliées par défaut avec recherche instantanée (jeu, campagne ou récompense), filtres rapides (*Toutes*, *En cours*, *Compte lié*, *Terminées*), vérification de liaison de compte (`isAccountConnected`), **Auto-Claim** à 100 % avec progression temps réel Hermes v1, **Auto-Farm en 1 clic (`Farmer` / `Stop`)** (sélectionne automatiquement un live compatible depuis `allow.channels` ou la catégorie `DropsEnabled` sur un slot temporaire sans polluer vos chaînes favorites, bascule automatiquement sur un autre live dès que le streamer coupe et s'arrête à 100 % réclamés), ainsi qu'une **bannière de choix en cas de conflit Drops** entre les 2 slots.
- Options activables individuellement : participation automatique aux **Raids** et réclamation des **Moments**.

### Détecteur de Giveaways v2 & Radar Giveaways anonyme (`justinfan`)
- **Détection par fenêtre glissante (Niveau 1 — commandes `!`)** basée strictement sur les **utilisateurs uniques** (par défaut : `8` utilisateurs uniques en `45s`), blacklist éditable et cooldown configurable par chaîne/commande (`15 min` par défaut).
- **Niveau 2 — Mots simples sans `!` (garde-fous anti-faux-positifs)** : détection activable de mots isolés (`sot`, `obsidian`, `code`…) protégée par le filtrage natif des emotes IRCv3 (`emotes=`), mot unique alphanumérique strict (`2–24` caractères), seuil renforcé (`12` utilisateurs / `35s`), liste de stopwords EN/FR éditable, **boost de contexte Mod/Streamer/Bot (3 min)** et liste blanche de **Mots-clés prioritaires**.
- **Onglet dédié Radar Giveaways (pool IRC anonyme `justinfan` en lecture seule)** : totalement isolé de votre compte Twitch (aucun `PRIVMSG` possible), shardé par tranches de ~85 chaînes live par socket avec throttling 16 `JOIN` / 10s et plafond global configurable (150–300 chaînes live). Alimenté à la fois par **import `.txt` en masse avec auto-tags** (300+ chaînes) et par **scan automatique de Catégories Twitch** (ex. *Sea of Thieves*, filtré par langues, fourchette de viewers et mots-clés de titre), avec flux persistant de 100 alertes et bouton **Ignorer ce mot** en 1 clic.
- **Notifications Windows natives cliquables** à chaque détection (y compris lorsque la WebView est fermée dans le System Tray) : indique la chaîne, la commande/mot, la source et le nombre d'utilisateurs uniques. Un clic ouvre directement `https://twitch.tv/<chaine>`.
- **Webhooks Discord multi-salons, Éditeur visuel d'Embed & Mentions `@pseudo`** : route 12 types d'événements (Giveaways détectés / participés / gagnés, Drops, Coffres bonus, Watch Streaks, Raids, Moments, Live/Hors ligne, mentions `@pseudo` dans le chat, Alertes système) vers un ou plusieurs salons Discord avec modèles en **Anglais par défaut** (configurable par webhook : `English`, `Français`, ou `Identique à l'application`), un **Éditeur visuel de Message & d'Embed** avec `{variables}` dynamiques cliquables et **aperçu Discord en direct**, pings de rôles/utilisateurs configurables (`@here`, `@everyone`, `<@&ROLE_ID>`, `<@USER_ID>`), filtres de source et tags/catégories (ex. `#giveaways-sot`), gestion automatique HTTP `429` et bouton de test du template en 1 clic.
- **Envoi automatique dans le chat (`PRIVMSG`)** : **désactivé par défaut** sur les chaînes principales (et impossible sur le Radar anonyme), avec toggle séparé pour les mots sans `!`, délai aléatoire humain (*jitter* `2–7s`), vérification des scopes IRC (`chat:read` / `chat:edit`) et gestion détaillée des erreurs serveur `NOTICE`.

### Notifications Push Mobiles (`ntfy`) & Interface Web distante (`--web-ui`) — Optionnels
- **Notifications Push Mobiles via `ntfy` (désactivées par défaut)** : section repliable et discrète **Notifications Push Mobiles (ntfy)** dans les Paramètres compatible **[ntfy.sh](https://ntfy.sh)** (ou serveur `ntfy` auto-hébergé avec jeton Bearer optionnel) pour recevoir des alertes en temps réel sur téléphone lors des détections, participations et victoires de Giveaways ainsi que des Drops Twitch réclamés — avec lien direct `https://www.twitch.tv/<chaine>` et bouton **Tester la notification**.
- **Interface Web complète intégrée (`--web-ui`, désactivée par défaut)** : embarque **100 % de la vraie interface Desktop Svelte 5** directement dans l'exécutable unique Rust (`rust-embed`, zéro fichier externe, **zéro port ouvert tant que l'option est désactivée**), propulsée par une passerelle IPC universelle authentifiée (`POST /api/invoke`) et un flux temps réel Server-Sent Events (`GET /api/events`). Fonctionne en parallèle de l'interface bureau Windows ou en mode **`--headless`** pur sur PC ou serveur Linux (`Ubuntu 24.04`), protégée par un mot de passe aléatoire de 16 caractères (personnalisable via CLI, variable d'environnement ou Paramètres) et cookie de session `HttpOnly`. Pilotez 100 % de TwitchViewer depuis n'importe quel navigateur PC ou smartphone (LAN, Tailscale, WireGuard) : Chaînes & Slots, Catalogue Drops & Auto-Farm, Giveaways & Radar anonyme, Statistiques persistées sur disque & Logs temps réel, Connexion Twitch distante (Device Code Flow + token), Webhooks Discord multi-salons & Éditeur visuel d'embeds, notifications push `ntfy` et Import/Export JSON.

### Intégration Windows, Mises à jour intégrées & Interface bilingue (EN / FR)
- **Mises à jour intégrées (In-App Updater) & Patch Notes automatiques (Windows & Linux)** : vérifie automatiquement les GitHub Releases au démarrage et toutes les 6 heures, gère Windows **Installé** (NSIS silencieux) & **Portable** (remplacement `.exe.old`) ainsi que **Linux `x86_64` (`--headless --web-ui` & GUI)** avec vérification cryptographique **SHA-256** obligatoire (`SHA256SUMS.txt` / `SHA256SUMS-linux.txt`), `chmod 0755`, remplacement atomique avec rollback, redémarrage sur place via `exec()` (même PID et arguments CLI conservés en headless Linux), rechargement automatique du navigateur, mise à jour obligatoire dès **3 versions de retard**, et **Nouveautés** traduites après chaque mise à jour.
- **Interface native Anglais / Français** : détection automatique de la langue du système Windows (`Auto (Système)`, `English`, `Français`) avec sélecteur instantané dans les Paramètres (sans redémarrage), traduisant 100 % de l'interface, le menu du System Tray, les notifications Windows natives et les logs d'activité.
- Lancement au démarrage de Windows (`autostart`), démarrage minimisé directement dans le System Tray (0 processus WebView2 au démarrage).
- Menu clic droit System Tray dynamique : *Ouvrir TwitchViewer*, *X visionnages actifs / Y chats surveillés*, *Mettre en pause / Reprendre*, *Quitter complètement*.
- **Mode débogage** optionnel activable à chaud dans les Paramètres (désactivé par défaut) afin de garder le journal d'activité propre au quotidien et d'afficher à la demande tous les diagnostics techniques détaillés (Spade, HLS, Hermes, Auth, IRC) identifiés par un badge `DEBUG`.
- Import / Export complet de la configuration au format JSON (sans jamais exporter les identifiants OAuth).

---

## 4. Installation

### Méthode 1 — Téléchargement direct (Recommandée)

1. Rendez-vous dans l'onglet **[Releases](https://github.com/sonny3828/TwitchViewer/releases/latest)** (consultez [CHANGELOG.fr.md](CHANGELOG.fr.md) pour le détail des changements).
2. Téléchargez au choix :
   - **Windows** : `TwitchViewer-<version>-x64-portable.exe` (ou `.zip`), `TwitchViewer_<version>_x64-setup.exe` ou `.msi`.
   - **Linux (`x86_64` / Ubuntu 24.04)** : `TwitchViewer-<version>-linux-x86_64` ou `TwitchViewer-<version>-linux-x86_64.tar.gz`.
3. Tous les exécutables publiés sont **compilés automatiquement par GitHub Actions** (`windows-latest` & `ubuntu-latest`) directement à partir du code source public de ce dépôt.

#### Sécurité, Windows SmartScreen & Vérification d'intégrité

- **Avertissement Windows SmartScreen** : lors du premier lancement, Windows peut afficher l'écran *« Windows a protégé votre ordinateur »*. Le logiciel étant distribué gratuitement par un développeur indépendant (sans certificat de signature de code commercial payant), Windows affiche cet avertissement générique ; il ne s'agit pas d'une détection de virus. Cliquez simplement sur **Informations complémentaires** puis **Exécuter quand même**.
- **Vérification d'intégrité SHA-256** : chaque release contient un fichier `SHA256SUMS.txt` ainsi que le tableau des empreintes générées par GitHub Actions. Vous pouvez vérifier localement votre fichier téléchargé via PowerShell :
  ```powershell
  Get-FileHash .\TwitchViewer-1.0.0-x64-portable.exe -Algorithm SHA256
  ```
  Comparez le hash obtenu avec celui indiqué dans `SHA256SUMS.txt`.
- **Transparence** : un lien de scan **VirusTotal** est indiqué dans les notes de chaque release, et vous pouvez à tout moment auditer le code source et compiler l'application vous-même.

---

### Méthode 2 — Compiler depuis les sources

#### Prérequis (Windows 10 / 11)
- **Rust** (`rustup`, toolchain `stable-x86_64-pc-windows-msvc`)
- **Visual Studio C++ Build Tools** (workload *Desktop development with C++*)
- **Node.js** (v20+ / LTS)
- **Microsoft Edge WebView2 Runtime** (déjà préinstallé sur Windows 10/11)

#### Commandes

```powershell
git clone https://github.com/sonny3828/TwitchViewer.git
cd TwitchViewer

# Installer les dépendances frontend
npm ci

# Lancer en mode développement
npm run tauri dev

# Compiler l'exécutable portable optimisé (src-tauri/target/release/twitch-viewer.exe)
npm run tauri build -- --no-bundle

# Compiler l'exécutable + les installateurs Windows (NSIS & MSI)
npm run tauri build
```

---

## 5. Guide d'utilisation rapide

### 1. Connexion au compte Twitch
Cliquez sur **Connexion Twitch** en haut à droite. Les identifiants sont chiffrés localement dans le **Gestionnaire d'identifiants Windows** (aucun mot de passe n'est saisi ni stocké) :

- **Device Code Flow (Recommandé)** : générez un code d'activation, ouvrez `https://www.twitch.tv/activate` et validez le code sur Twitch. Un champ avancé optionnel permet également de fournir votre propre `Client-ID`.
- **Méthode alternative — Cookie `auth-token` (Plan B garanti)** :
  1. Ouvrez `https://www.twitch.tv` connecté à votre compte et appuyez sur **F12** (Outils de développement).
  2. Allez dans **Application** (Chrome/Edge) ou **Stockage** (Firefox) → **Cookies** → `https://www.twitch.tv`.
  3. Copiez la valeur du cookie **`auth-token`** et collez-la dans l'onglet *Cookie auth-token / Token* de TwitchViewer.

### 2. Ajouter et prioriser vos chaînes
- Dans l'onglet **Chaînes**, saisissez un pseudo Twitch et cliquez sur **+ Ajouter**.
- Organisez la priorité par **glisser-déposer** ou via les flèches `▲` / `▼` (la chaîne `#1` est prioritaire pour les slots de visionnage actif).
- Comprendre les badges sur les chaînes en ligne :
  - **Visionnage actif (Points/Drops)** : la chaîne occupe l'un des 2 slots actifs Spade.
  - **Présent chat (Watchtime/Giveaway)** : le client IRC multiplexé est présent dans le chat de la chaîne (watchtime bots tiers + surveillance giveaways si activée).
  - **Watch Streak (X/7 min)** : la chaîne emprunte temporairement un slot non-Drops pendant 7 minutes pour valider sa série de visionnage.

### 3. Configurer le détecteur de giveaways
- Dans l'onglet **Paramètres → Détection Giveaways (Chat IRC) & Notifications Windows** :
  - Ajustez le seuil d'utilisateurs uniques (`8` par défaut), la fenêtre glissante (`45s`), le cooldown (`15 min`), la plage de jitter (`2000–7000 ms`) et la blacklist de commandes ignorées.
  - Activez/désactivez les notifications Windows cliquables et, si vous le souhaitez, l'auto-envoi global ou par chaîne (`GW: ON/OFF` et `Auto: ON/OFF/Global`).
  - Utilisez le bloc intégré **Simuler détection + Notification** pour tester instantanément la fenêtre glissante, la blacklist, les logs et la notification Windows cliquable sans envoyer aucun message sur un chat réel.

### 4. Pilotage à distance depuis un smartphone (`ntfy` & `--web-ui`, Optionnel)
Ces deux fonctionnalités sont **strictement désactivées par défaut** et n'ouvrent aucun port réseau tant que vous ne les activez pas :

- **Alertes Push mobiles via `ntfy.sh`** :
  1. Installez l'application gratuite **ntfy** (Android / iOS) et abonnez-vous à un nom de topic privé unique (ex. `twitchviewer-mon-topic-prive`).
  2. Dans TwitchViewer **Paramètres → Notifications Push Mobiles (ntfy)**, activez **ntfy**, renseignez votre topic (serveur `https://ntfy.sh` par défaut, jeton optionnel si auto-hébergé), choisissez vos événements (Giveaway détecté / participé / gagné, Drop réclamé), enregistrez puis cliquez sur **Tester la notification**.
- **Interface Web intégrée (`--web-ui`) — Bureau ou Serveur Linux Headless** :
  - Activez **Paramètres → Interface Web distante (`--web-ui`)** pour démarrer le serveur local (`127.0.0.1:8787` par défaut, ou `0.0.0.0` derrière un VPN privé type Tailscale/WireGuard) et copiez le mot de passe aléatoire de 16 caractères généré automatiquement.
  - Ou lancez directement en ligne de commande (Windows ou Linux Ubuntu 24.04) :
    ```bash
    # Afficher l'aide CLI (fonctionne en SSH sans DISPLAY ni GTK)
    ./twitch-viewer --help

    # Mode bureau / arrière-plan avec interface Web sur le port 8787
    ./twitch-viewer --web-ui --web-host 127.0.0.1 --web-port 8787

    # Serveur Linux headless pur en SSH (zéro GTK / zéro X11 / sans xvfb, arrêt propre SIGINT/SIGTERM)
    ./twitch-viewer --headless --web-ui --web-host 0.0.0.0 --web-port 8787

    # Définir votre propre mot de passe Web UI via CLI ou variable d'environnement
    ./twitch-viewer --set-web-password "MonMotDePasse"
    TWITCHVIEWER_WEB_PASSWORD="MonMotDePasse" ./twitch-viewer --headless --web-ui --web-host 0.0.0.0 --web-port 8787
    ```
    > Au tout premier lancement `--headless`, le mot de passe aléatoire de 16 caractères est affiché une fois dans le terminal SSH et enregistré dans `~/.local/share/com.twitchviewer.app/config.json`. Vous pouvez le modifier à tout moment via `--set-web-password`, `TWITCHVIEWER_WEB_PASSWORD`, ou directement dans **Paramètres → Interface Web distante (`--web-ui`)** depuis le navigateur ou l'app bureau (interface 100 % identique, avec masquage automatique des options exclusives Windows sur Linux). Si l'IP partagée de votre VPS rencontre un `HTTP 429` sur le catalogue public gratuit des Drops, vous pouvez ajouter une clé API gratuite `dropsalerts.com` dans **Paramètres → Architecture à 2 niveaux**. La session Twitch est stockée avec les permissions `0600` dans `~/.local/share/com.twitchviewer.app/session.json`. (`--web-bind` est accepté comme alias de `--web-host`.)

---

## 6. Feuille de route (Roadmap)

> *Cette feuille de route est indicative et susceptible d'évoluer selon les changements du protocole Twitch et les priorités.*

- [x] Architecture multi-chaînes à 2 niveaux (2 slots Spade actifs + présence chat IRC multiplexée illimitée)
- [x] Monitoring temps réel avec solde de points affiché en permanence (y compris hors ligne)
- [x] Auto-claim des coffres bonus (+50 pts) via Hermes + fallback GraphQL toutes les 2 min 30
- [x] Suivi des campagnes Twitch Drops et Auto-Claim à 100 %
- [x] Priorité Watch Streak (prêt temporaire d'un slot non-Drops pendant 7 min par session de live)
- [x] Détecteur de giveaways IRC par fenêtre glissante, blacklist éditable, notifications Windows cliquables et auto-envoi optionnel avec jitter
- [x] Intégration System Tray basse consommation (destruction WebView2 sur fermeture) et autostart Windows
- [x] Support natif bilingue Anglais / Français (UI, System Tray, notifications Windows & logs)
- [ ] Profils / listes de chaînes commutables
- [ ] Statistiques avancées et historiques détaillés par chaîne
- [ ] Thèmes et personnalisation de l'interface
- [ ] Pause automatique ou limite à 1 slot lorsqu'un live Twitch est ouvert dans le navigateur

---

## 7. Architecture technique

| Couche | Technologie / Protocole | Rôle |
| :--- | :--- | :--- |
| **Backend & Shell** | Rust + Tauri v2 (`tokio`, `reqwest`, `tokio-tungstenite`) | Moteur asynchrone basse consommation (2 worker threads Tokio), System Tray, lifecycle WebView2 |
| **Frontend** | Svelte 5 + TypeScript + CSS natif | Interface sombre minimaliste sans Virtual DOM (~35 Ko gzip), détruite à la fermeture vers le Tray |
| **API Données** | Twitch GraphQL (`gql.twitch.tv/gql`, HTTP/2 batché) | Statuts live, soldes de points en ligne et hors ligne, Drops, réclamations (`claim`) |
| **Visionnage** | Twitch Spade (`minute-watched` Base64) | Comptabilisation du temps de visionnage sur les slots actifs (Couche 1) |
| **Temps réel** | Twitch Hermes WebSocket (`wss://hermes.twitch.tv/v1`) | Passage en ligne/hors ligne, coffres bonus, gains de points, progression Drops, Raids, Moments |
| **Chat & Giveaways** | Twitch IRC WebSocket (`wss://irc-ws.chat.twitch.tv:443`) | Connexion unique multiplexée pour toutes les chaînes en ligne (Couche 2), zéro historique chat en RAM |
| **Notifications & OS** | WinRT Toast XML (`windows` crate) + `keyring` | Notifications Windows cliquables (`activationType="protocol"`), stockage DPAPI dans Windows Credential Manager, stockage JSON atomique (`%APPDATA%\com.twitchviewer.app\`) |

---

## 8. Avertissement (Disclaimer)

Ce projet est un outil indépendant, non affilié à Twitch Interactive, Inc. L'automatisation d'interactions sur Twitch — en particulier l'option d'**envoi automatique de commandes dans le chat** (désactivée par défaut) — doit être utilisée avec discernement et sous votre entière responsabilité vis-à-vis des [Conditions d'Utilisation de Twitch](https://www.twitch.tv/p/legal/terms-of-service/) et des règles propres à chaque chaîne.

---

## Licence

**All Rights Reserved** — Copyright (c) 2026 `sonny3828`.

Le code source est mis à disposition publiquement **uniquement à des fins de transparence et d'usage personnel**. Toute copie, modification, redistribution, sous-licence, utilisation commerciale ou revente de tout ou partie de ce logiciel et de son code source est strictement interdite sans l'autorisation écrite préalable de l'auteur. Voir le fichier [LICENSE](./LICENSE) pour le texte complet.
