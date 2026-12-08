[English](CHANGELOG.md) · **Français**

# Journal des modifications (Changelog)

Toutes les modifications notables apportées à **TwitchViewer** sont documentées dans ce fichier.

Le format s'appuie sur [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/),
et ce projet respecte le [Versionnage Sémantique (SemVer)](https://semver.org/lang/fr/).

---

## [Unreleased]

## [1.12.1] - 2026-12-08

### Corrections
- **Cooldown `HTTP 429`, cache disque & clé API `dropsalerts.com` optionnelle pour le catalogue Drops sur VPS** :
  - Ajout d'un cooldown strict respectant `Retry-After` (ou 5 min par défaut) sur `fetch_public_drops_catalog` afin d'éviter toute boucle de requêtes `HTTP 429`, avec des logs bilingues EN/FR explicites au lieu de masquer le `429` derrière l'erreur `ViewerDropsDashboard`.
  - Persistance sur disque du catalogue public des Drops dans `state_cache.json` (réhydraté au démarrage avec 12 h de grâce en cas de `HTTP 429`) afin que les redémarrages et auto-mises à jour sur VPS réutilisent le catalogue sans encombre.
  - Ajout d'un champ optionnel **Clé API catalogue Drops (`dropsalerts.com`)** (`X-API-Key`) dans **Paramètres → Architecture à 2 niveaux** pour lever la limite d'IP partagée sur VPS (1 req/5 min → 1 req/min par clé), et suppression des en-têtes Web `Origin`/`Referer` sur le profil GraphQL Android (`gql.rs`).
- **Interface Linux / Headless épurée sans options ni mentions Windows** :
  - Exposition de la plateforme hôte backend (`platform` + `is_headless`) dans `AppSnapshot` pour que l'interface Web reflète toujours l'OS réel du serveur (même ouverte depuis un navigateur Windows).
  - Masquage automatique sur Linux et en `--headless` des cases exclusives à Windows (*Lancer au démarrage de Windows*, *Démarrer minimisé dans le System Tray*, *Croix (X) vers le System Tray*, *Notifications Windows natives cliquables* dans Paramètres et Radar), et adaptation EN/FR des libellés Connexion / JSON / Discord / Simulateur sans mention du Coffre Windows ou du System Tray.

## [1.12.0] - 2026-12-08

### Ajouts
- **Auto-Updater intégré complet sur Linux (Serveur `--headless --web-ui` & GUI Linux)** :
  - Migration de l'In-App Updater (`src-tauri/src/updater.rs`, `src-tauri/src/commands/updater.rs`) sur `RuntimeContext` pour activer la vérification automatique (5 s après démarrage + toutes les 6 h), le bouton manuel et la mise à jour en 1 clic aussi bien en mode `--headless --web-ui` qu'en mode Bureau.
  - Sélection automatique du binaire Linux `x86_64` (`TwitchViewer-<version>-linux-x86_64`) et de `SHA256SUMS-linux.txt` avec vérification cryptographique SHA-256 obligatoire, staging atomique sur le même système de fichiers avec `chmod 0755`, rollback automatique en cas d'erreur, nettoyage du `.old` au redémarrage suivant et affichage automatique des **Patch Notes** post-mise à jour en mode headless.
  - Conservation de tous les arguments CLI au redémarrage : en mode Linux `--headless`, le serveur termine proprement la réponse HTTP, libère le port `--web-ui` puis remplace le processus sur place via `exec()` (même PID conservé pour `systemd` / `tmux` / SSH), et le navigateur recharge automatiquement la nouvelle version dès qu'elle est prête.
- **Interface Bureau complète embarquée dans `--web-ui` (100 % de parité Bureau/Web via `rust-embed`, `/api/invoke` & SSE `/api/events`)** :
  - Remplacement de la mini page HTML séparée (`web_ui.html`) par l'embarquement direct du frontend Svelte 5 complet compilé (`dist/`) dans l'exécutable unique Rust via `rust-embed` (avec fallback SPA, types MIME/cache des assets et protection anti-traversée de chemin).
  - Ajout d'une passerelle universelle IPC & navigateur (`src/lib/bridge.ts`) détectant automatiquement `window.__TAURI_INTERNALS__` : les appels natifs Tauri Desktop restent inchangés tandis que les navigateurs PC/smartphone routent automatiquement chaque `invoke(cmd, args)` vers `POST /api/invoke` authentifié, reçoivent tous les événements temps réel `tv://*` via SSE `GET /api/events` (reconnexion et réhydratation automatiques), ouvrent les liens externes dans un nouvel onglet, copient même en HTTP simple et gèrent l'import/export JSON & Radar via sélecteur de fichier navigateur et téléchargement Blob.
  - Factorisation de l'ensemble des ~60 commandes Rust (`auth`, `channels`, `discord`, `radar`, `system`, `updater`) en fonctions partagées `*_core(&RuntimeContext)` appelées à l'identique par Tauri Desktop et `--headless --web-ui`, offrant en mode serveur VPS un accès à 100 % des fonctionnalités : Chaînes & Slots, catalogue Twitch Drops + Auto-Farm, Giveaways & Radar anonyme, Statistiques persistées sur disque & Logs temps réel, Authentification Twitch distante (Device Code Flow + `auth-token` manuel), Webhooks Discord multi-salons & Éditeur visuel d'embeds, notifications push `ntfy` et tous les Paramètres.
  - Ajout d'un écran de connexion Web UI bilingue EN/FR + bouton **Verrouiller** dans la barre supérieure (mode navigateur uniquement) et adaptation responsive mobile `@media (max-width: 720px)` (défilement fluide et barre d'onglets scrollable horizontalement).
- **Gestion complète du mot de passe Web UI en mode serveur (CLI, variable d'environnement, affichage au 1er lancement & modification dans l'interface Web)** :
  - Affichage unique dans le terminal SSH du mot de passe aléatoire de 16 caractères lors de sa première génération en mode `--headless` (avec le chemin vers `config.json`).
  - Ajout des options `--web-password <MDP>` (et variable d'environnement `TWITCHVIEWER_WEB_PASSWORD`) pour définir son propre mot de passe au lancement, ainsi que `--set-web-password <MDP>` pour le modifier directement dans `config.json` et quitter proprement.
  - Ajout de la route authentifiée `POST /api/auth/password` (vérification en temps constant, mise à jour à chaud sans redémarrer le serveur, révocation des autres sessions) en complément de l'édition directe du mot de passe dans **Paramètres → Interface Web distante (`--web-ui`)**.

### Corrections
- **Vrai mode serveur Linux `--headless` / `--help` / `--version` sans GTK & embarquement des assets GUI Linux (`custom-protocol`)** :
  - Analyse de tous les flags CLI (`-h`/`--help`, `-V`/`--version`, `--headless`, `--web-ui`, `--web-host` / `--web-bind`, `--web-port`, `--autostart`) tout en haut de `run()` avant toute création de `tauri::Builder`, `tao`, GTK ou System Tray afin d'éviter toute panique `gtk::rt::init` en SSH sans `DISPLAY`.
  - Introduction de `RuntimeContext` (`Desktop(AppHandle)` vs `Headless(Arc<AppState>)`) pour découpler complètement le moteur Twitch, le Radar Giveaways, les Webhooks Discord, les notifications push `ntfy` et le serveur HTTP `--web-ui` de Tauri ; `--headless` tourne désormais sur un runtime pur Tokio (2 threads) avec arrêt propre sur `SIGINT` / `SIGTERM` et zéro dépendance X11/Wayland/GTK.
  - Ajout de la feature `custom-protocol = ["tauri/custom-protocol"]` dans `src-tauri/Cargo.toml` et passage du job CI Linux GitHub Actions de `cargo build --release` à `npm run tauri build -- --no-bundle` pour embarquer `dist/` via `tauri://localhost` (correction de l'écran blanc WebKitGTK `Could not connect to localhost: Connection refused` sous XFCE/xRDP), avec ajout d'un test smoke CI sans `DISPLAY`.

## [1.11.1] - 2026-12-08

### Corrections
- **Compatibilité Linux de l'extraction de tag depuis un nom de fichier Radar** :
  - Mise à jour de `radar::parser::infer_tag_from_filename` pour gérer indifféremment les séparateurs `/` et `\` sous Linux, macOS et Windows (correction du test unitaire `infers_tag_from_txt_filename` en échec sur `ubuntu-latest`).

## [1.11.0] - 2026-12-08

### Ajouts
- **Notifications Push Mobiles optionnelles (`ntfy`) & nouveaux événements Giveaways dans les Webhooks Discord multi-salons** :
  - Ajout d'une section repliable et discrète **Notifications Push Mobiles (ntfy)** dans les **Paramètres** (`ntfy_enabled: false` par défaut, champs masqués tant que l'option est désactivée) avec filtres par événement (`Giveaway détecté`, `Giveaway participé`, `Giveaway gagné`, `Drop Twitch réclamé`) et bouton **Tester la notification** avec retour immédiat.
  - Ajout d'un module asynchrone non bloquant (`src-tauri/src/push_notify.rs`) compatible **ntfy** (`POST <serveur>/<topic>` avec `Title` UTF-8 RFC 2047, `Priority`, `Tags`, lien cliquable `Click: https://www.twitch.tv/<chaine>` et `Authorization: Bearer <token>` optionnel), complété par une détection EN/FR des annonces de victoire de giveaway dans le chat (`detect_giveaway_win_message`).
  - Intégration directe des événements **`Giveaways participés (envoi auto)`** (`giveaway_joined`) et **`Giveaways gagnés (mention de victoire)`** (`giveaway_won`) dans le système existant de **Webhooks Discord (Multi-salons)** (avec modèles EN/FR, éditeur visuel d'embeds et aperçu en direct, sans aucun doublon de configuration Discord).
- **Interface Web légère intégrée optionnelle (`--web-ui` / `--web-port` / `--web-bind` / `--headless`)** :
  - Ajout d'un serveur HTTP/1.1 Tokio sans dépendance externe hébergeant un tableau de bord web sombre responsive mobile-first (`src-tauri/src/web_ui/`), **strictement désactivé par défaut** (`web_ui_enabled: false`, aucun port ouvert tant que l'option est inactive), activable depuis les **Paramètres** ou par ligne de commande (`--web-ui`, `--web-port <port>`, `--web-bind <ip>`, `--headless`).
  - Accès protégé par un mot de passe aléatoire de 16 caractères généré automatiquement (affichable, copiable et régénérable dans les Paramètres), vérification en temps constant et cookies de session HttpOnly (24 h), offrant Vue d'ensemble, Drops (recherche, filtres, `Farmer` / `Stop` en 1 clic), Chaînes & Giveaways (assignation directe Slot 1 & Slot 2, libération, bascule Auto/Manuel, ajout/suppression, focus Drops + giveaways récents) et Journal d'activité en direct (respectant `debug_mode`) en EN/FR natif.
- **Compilation Linux `x86_64` dans GitHub Actions & compatibilité serveur Linux** :
  - Ajout d'un job parallèle `build-linux` (`ubuntu-latest`) et de l'étape `attach-linux-release` dans `.github/workflows/release.yml` installant les dépendances WebKitGTK/AppIndicator/patchelf, exécutant `npm run check`, `npm run build`, `cargo check` et `cargo test`, compilant le binaire Linux `x86_64` (`TwitchViewer-<version>-linux-x86_64`, `.tar.gz`, `SHA256SUMS-linux.txt`), l'uploadant en artifact et l'attachant aux GitHub Releases.
  - Restriction de `keyring` (`windows-native`) à Windows, ajout d'un stockage de session XDG protégé (`chmod 600`) pour Linux (`src-tauri/src/storage/secrets.rs`) et lecture native de la mémoire RAM via `/proc/self/statm` sur Linux (`src-tauri/src/system/metrics.rs`).

## [1.10.1] - 2026-12-08

### Corrections
- **Découverte globale des chaînes live sur tout Twitch pour l'Auto-Farm Drops (`systemFilters: [DROPS_ENABLED]`) & affichage du Slot 1 temporaire** :
  - Correction d'une erreur de typage GraphQL (`$tags: [ID!]` au lieu de `[String!]`) dans `fetch_live_channels_for_drops_campaign` qui faisait échouer la recherche des lives sur tout Twitch et bloquait l'Auto-Farm en *En attente d'un live*.
  - Passage de la recherche globale par catégorie sur le vrai filtre Twitch `systemFilters: [DROPS_ENABLED]` (via `game(name)` puis `game(id)`, avec repli automatique sans filtre, repli authentifié et recherche globale `streams` pour les campagnes sans jeu), avec réessai automatique sur les réponses vides transitoires `{"data":{}}`.
  - Affichage direct de la chaîne temporaire choisie par l'Auto-Farm dans le **Slot 1** de l'onglet **Mes Chaînes** (avec badge `Auto-Farm`, statut live, pastille `DROPS ACTIFS` et bouton **Stop**) sans polluer durablement la liste de chaînes favorites.

## [1.10.0] - 2026-12-08

### Ajouts
- **Distinction des Drops de visionnage (`watch`) vs campagnes d'abonnement (`sub_gift`) / spéciales (`other`) & filtre `Farmables`** :
  - Audit des champs GraphQL Twitch et du catalogue public (`__typename`, `timeBasedDrops`, `requiredMinutesWatched`, `requiredSubs`, `eventBasedDrops`, `detailsURL`) dans le backend Rust pour classer chaque campagne active en **`watch`** (`is_farmable = true`, au moins un palier temporel avec `requiredMinutesWatched > 0` et `requiredSubs == 0`), **`sub_gift`** (`is_farmable = false` avec `required_subs` pour les campagnes d'abonnements offerts / *Support a Streamer*), ou **`other`** (`is_farmable = false` pour les conditions événementielles/externes à 0 minute).
  - Sécurité backend refusant le démarrage de l'Auto-Farm si `is_farmable == false` et exclusion des campagnes non farmables de la priorisation Drops des slots de visionnage.
  - Adaptation de l'onglet **Twitch Drops** : suppression complète du bouton **Farmer / Stop** sur les campagnes non farmables au profit d'un badge sobre (*Offrir X sub(s)* / *Sub requis* / *Non farmable*), affichage de la condition exacte et d'un lien discret **Voir sur Twitch ↗** (`detailsURL` / `accountLinkURL`) dans le détail déplié, et ajout du filtre rapide **`Farmables (N)`** sélectionné par défaut à côté de *Toutes*, *En cours*, *Compte lié* et *Terminées* (i18n EN/FR intégral).
- **Catalogue complet des campagnes Drops actives, cartes repliées par défaut, recherche & Auto-Farm en 1 clic (`Farmer` / `Stop` + bascule automatique)** :
  - Récupération de **l'intégralité des campagnes `ACTIVE`** sur Twitch via `ViewerDropsDashboard`, enrichies par lots (`DropCampaignDetails`, 20 campagnes par requête avec cache 10 min) puis fusionnées avec la progression/réclamation `Inventory`, au lieu de se limiter aux jeux suivis.
  - **Interface épurée et compacte** : toutes les cartes de campagnes démarrent **repliées par défaut** (`expanded = false`) avec visuel du jeu, nom de la campagne et du jeu, résumé (`X / Y réclamés` + mini-barre si entamée), badges d'état (*En cours de farm*, *En attente d'un live*, *Liaison requise* cliquable, *Terminée*), chevron manuel pour afficher les paliers (`10 min` → `30 min` → `60 min`), barre de recherche instantanée (jeu, campagne ou item) et filtres rapides (*Farmables*, *Toutes*, *En cours*, *Compte lié*, *Terminées*).
  - **Auto-Farm de campagne en 1 clic & rotation automatique de chaîne (`Auto-Switch`)** : cliquer sur **Farmer** sur une campagne de visionnage trouve automatiquement un live compatible (liste `allow.channels` ou streams `DropsEnabled` de la catégorie via `DirectoryPage_Game`), démarre immédiatement HLS + Spade + IRC sur un slot Drops temporaire sans modifier définitivement la liste de chaînes favorites, bascule automatiquement sur un autre live compatible dès que le streamer coupe (Hermes `StreamDown`, erreur HLS ou vérification toutes les 60 s avec log `[Drops Auto-Farm]`), réessaie toutes les 60 s si aucun live n'est disponible, et s'arrête/nettoie automatiquement à 100 % des récompenses réclamées ou au clic sur **Stop**.
- **Regroupement des récompenses par campagnes dépliables (accordéon) dans l'onglet Twitch Drops** :
  - Regroupement de tous les paliers appartenant à une même campagne (`campaign_id`) dans des cartes de campagne dépliables triées par temps requis croissant (ex. `10 min` → `30 min` → `60 min`), avec recherche et filtres par état au niveau des campagnes.
  - Contenu déplié présentant la description éventuelle, la catégorie / les chaînes éligibles, le rappel de liaison de compte si nécessaire, ainsi qu'une grille lisible de tous les items de la campagne (miniature, temps requis, barre dédiée `X / Y min` + `%`, statut individuel *En attente*, *En cours*, *Prêt à réclamer* avec bouton **Réclamer** manuel ou *Réclamé*).

### Corrections
- **Détection des Twitch Drops déjà réclamés hors application via `Inventory.gameEventDrops`** :
  - Exploitation des deux sections de la requête GraphQL `Inventory` : `dropCampaignsInProgress` et l'historique global `gameEventDrops` (`id`, `name`, `totalCount`, `lastAwardedAt`), avec extraction de tous les identifiants `benefit.id` dans `benefitEdges` (ainsi que `self { isClaimed }` dans `DropCampaignDetails`).
  - Croisement de chaque palier des campagnes actives avec `gameEventDrops` (`lastAwardedAt >= startAt - 24 h`, ou `totalCount > 0` si les dates ne sont pas renseignées) afin de marquer les items déjà réclamés sur navigateur/mobile en `is_claimed = true` avec `current_minutes = required_minutes` (fin de l'affichage incohérent `0/60 min`).
  - Marquage automatique des campagnes réclamées à 100 % en `is_completed = true`, refus backend de l'Auto-Farm sur une campagne déjà terminée (et arrêt automatique si elle était en cours), exclusion de la priorisation Drops et du filtre par défaut **Farmables**, et bascule directe dans **Terminées** avec le badge `Terminée` et sans bouton **Farmer**.
- **Fiabilisation complète du catalogue des campagnes Drops actives (`ViewerDropsDashboard`, `DropCampaignDetails` & catalogue public de repli)** :
  - Correction d'un retour prématuré dans `fetch_active_drop_campaigns` qui renvoyait `[]` avant même de tenter la requête persistée active `ViewerDropsDashboard` (`c16bb890...`, avec `fetchRewardCampaigns: false` puis `true`) sur l'ensemble des profils (`Android` -> `Session` -> `Web`), suivie des replis GraphQL inline léger et complet.
  - Ajout des en-têtes GQL complets compatibles Twitch mobile/web (`Accept`, `Accept-Language`, `Origin`, `Referer`, `Client-Session-Id`) avec réessai automatique sur les réponses vides transitoires `{"data":{}}`, mise à jour de `HASH_CLAIM_DROP_REWARDS` vers le hash Twitch actif et enrichissement batch `DropCampaignDetails` (20 campagnes/requête) en persisté (`user_id` et `login`) puis inline.
  - Parsing tolérant campagne par campagne dans `parse_drop_campaigns` (et tolérance aux éléments `null` dans les tableaux imbriqués) pour qu'une campagne malformée n'invalide plus tout le tableau, ajout de journaux de diagnostic EN/FR (`[Drops Tableau]` / `[Drops Catalogue]`) en mode débogage, et rafraîchissement instantané du snapshot UI après une synchro Drops manuelle.
  - Ajout d'un repli automatique sans cookie ni jeton vers le catalogue public des Twitch Drops (`https://twitch-drops-api.sunkwi.com/v2/drops`, mis en cache 6 à 10 min avec vérification de fraîcheur et grâce de 60 min en cas de limite de débit) lorsque Twitch restreint `ViewerDropsDashboard` sur le Client-Id OAuth actif (`IntegrityCheckFailed` / `dropCampaigns: null` sur le Device Code Flow Smart TV), tout en conservant l'authentification, la progression `Inventory`, les heartbeats et les réclamations 100 % directs sur Twitch.

## [1.9.1] - 2026-12-07

### Modifications
- **Métadonnées Windows PE, Profil Release & Compatibilité Antivirus** :
  - Embarquement complet et cohérent des métadonnées Windows PE `VS_VERSION_INFO` (`FileDescription`, `ProductName`, `OriginalFilename`, `InternalName`, `CompanyName`, `LegalCopyright`, ainsi que l'icône `icon.ico` vérifiée) via `src-tauri/build.rs`, `src-tauri/Cargo.toml` et `src-tauri/tauri.conf.json`.
  - Optimisation du profil `[profile.release]` (`opt-level = "s"`, `lto = "thin"`, `codegen-units = 1`, `strip = "debuginfo"`) à la place de `opt-level = "z"`, `lto = true` et `strip = true` afin de réduire les faux positifs antivirus statiques.
  - Passage de l'installeur NSIS à la compression `"zlib"` (en remplacement de LZMA pour éviter les détections `obfuscated`) avec `"installMode": "currentUser"` (sans élévation UAC inutile), maintien des cibles `"nsis"` et `"msi"`, et ajout d'une archive portable `.zip` (`TwitchViewer-<version>-x64-portable.zip` contenant directement `TwitchViewer.exe`) dans le workflow GitHub Actions en complément de l'exécutable portable, du `.msi` et du `*-setup.exe`.

## [1.9.0] - 2026-12-07

### Ajouts
- **Mode débogage (`debug_mode`) optionnel pour le journal d'activité** :
  - Ajout d'un réglage persistant `debug_mode` dans `SystemConfig` (désactivé par défaut, activable/désactivable à chaud dans **Paramètres** sans redémarrage), appuyé sur un indicateur atomique dans `AppState` et un champ `is_debug` sur `LogEntry`.
  - Lorsque le **Mode débogage** est désactivé (défaut), le journal d'activité en temps réel reste propre et n'affiche que les événements utiles à l'utilisateur (gains de points, Drops réclamés, alertes Drops utiles, giveaways et mentions `@pseudo`, statuts live en ligne/hors ligne, connexions/salons IRC et vraies erreurs).
  - Lorsque le **Mode débogage** est activé, tous les diagnostics techniques détaillés (payloads JSON Spade et heartbeats `HTTP 204`, validation HLS Usher, ticks WebSocket/Drops Hermes, diagnostics `DropCurrentSessionContext` et synchro Drops, validation Auth `oauth2/validate` et surcharge TV/Console, keepalive `PONG` IRC et confirmations `chatters` Twitch) s'affichent immédiatement dès le cycle suivant avec un badge discret `DEBUG` dans le journal d'activité.

### Corrections
- **Persistance IRC authentifiée, watchdog `PING`/`PONG`, préservation du timer & auto-vérification `chatters` Twitch officielle** :
  - Fiabilisation du client WebSocket IRC authentifié (`src-tauri/src/twitch/irc.rs`) : en-têtes Web Twitch (`Origin: https://www.twitch.tv`, `User-Agent`), handshake complet `CAP REQ` + `PASS` + `NICK` + `USER`, confirmation de présence via `ROOMSTATE` (en plus de `366` et `USERSTATE`), correction du `break` interne sur erreur d'écriture `PART` qui bloquait la socket jusqu'au timeout, watchdog actif **`PING` 60s / timeout `PONG` 20s** (réduisant la détection d'une socket morte de 5 min à ~20s), et logs explicites sur `PART` serveur inattendu ou confirmation du premier `PONG`.
  - Correction d'un bug dans `engine/mod.rs` (`run_batched_gql_sync` et `StreamUp`) qui remettait `irc_since` à `None` au démarrage ou changement de broadcast alors que le salon IRC restait rejoint.
  - Ajout d'une auto-vérification toutes les 3 minutes dans la liste officielle `channel.chatters` Twitch (via GraphQL Android public) qui confirme la présence dans les Logs (`[IRC] Présence confirmée dans la liste officielle des chatters Twitch`) et déclenche automatiquement une relance propre `PART` + `JOIN` si le compte venait à disparaître d'une liste complète.
- **Correction racine de la progression des Drops Twitch (boucle `HEAD` sur tous les segments vidéo HLS, flux HLS unique, vérification `user_id` du `PlaybackAccessToken` & `DropCurrentSessionContext`)** :
  - **Flux vidéo HLS Usher (sans `audio_only`) & `HEAD` sur tous les segments (aligné sur TwitchDropsMiner oct. 2026)** : suppression de `allow_audio_only=true` sur Usher, exclusion stricte d'`audio_only` au profit de la plus basse variante **vidéo** (ex. `160p30`), ajout de `Connection: close` sur la playlist média `.m3u8`, détection des erreurs JSON en HTTP 200, et remplacement du `HEAD` unique par un balayage `HEAD` (0 octet vidéo) sur **tous les segments actifs** de la playlist toutes les **20 secondes**.
  - **Flux vidéo HLS strictement unique (zéro conflit Drops entre les 2 slots)** : limite désormais la session HLS Usher à **un seul slot** (le slot ayant le focus Drops), tandis que le second slot continue de gagner 100 % des points de chaîne et coffres via Spade (`hidden: true` dès que l'autre slot a des Drops actifs), empêchant le blocage du compteur Drops Twitch causé par deux flux vidéo simultanés.
  - **Vérification `user_id` authentifié dans `PlaybackAccessToken`** : passage du nom d'opération persistée à `"PlaybackAccessToken"`, inspection du JSON signé dans `streamPlaybackAccessToken.value` pour garantir que `user_id` est bien renseigné (non `null`) et `!authorization.forbidden`, avec bascule automatique entre les profils `Client-Id` compatibles (`Android`, `Session`, `Web`) si un profil renvoie un jeton anonyme (`user_id: null`) et avertissement explicite dans les Logs en cas d'échec.
  - **`DropCurrentSessionContext`, requêtes persistées Drops & diagnostics EN/FR clairs** : ajout d'une interrogation `DropCurrentSessionContext` toutes les 60 secondes sur le slot Drops actif (mettant à jour la progression en direct même sans notification Hermes et affichant un conseil `auth-token` si un token TV/Console renvoie `null`), passage des requêtes Drops (`Inventory`, `ViewerDropsDashboard`, `DropCampaignDetails`, `DropsHighlightService_AvailableDrops`) en requêtes persistées avec repli inline, suppression de l'avalement silencieux des erreurs sur `DropsHighlightService_AvailableDrops`, retrait des headers `Authorization`/`Client-Id` incohérents sur Spade, et ajout de `is_live: true` + `client_time` dans `minute-watched`.
- **Lecteur HLS léger Usher (`HEAD` sur segments `.ts`/`.m4s`), liaison `play_session_id` avec Spade & keepalive Hermes 45s** :
  - Ajout d'un module HLS zéro bande passante vidéo (`src-tauri/src/twitch/hls.rs`) récupérant `PlaybackAccessToken_Template` (`value` + `signature`), ouvrant la playlist maître `usher.ttvnw.net` avec un `play_session_id` hexadécimal unique (32 caractères), sélectionnant la variante de plus petit `BANDWIDTH` (`audio_only` / `160p30`), et envoyant toutes les **15 secondes** une requête **`HEAD`** (0 octet vidéo téléchargé) sur le dernier segment (renouvellement auto sur `401`/`403`/`404` et log `[Drops HLS]` dans l'onglet Logs).
  - Synchronisation dans Spade `minute-watched` du même `play_session_id`, de `player_backend: "mediaplayer"`, `content_mode: "live"`, `quality`, `viewport_width`/`viewport_height` (`1280×720`), avec isolation complète des `client_session_id`, `page_session_id` et `play_session_id` entre Slot 1 et Slot 2 et décalage de **15 secondes** entre leurs heartbeats Spade.
  - Surveillance stricte du `keepalive` Hermes v1 à **45 secondes** avec reconnexion automatique (backoff exponentiel) et réabonnement immédiat à `user-drop-events.<user_id>`, logs de connexion/reconnexion dans l'onglet Logs, et rafraîchissement de l'inventaire Drops (`Inventory` + `ViewerDropsDashboard` via `Client-Id` Android) toutes les **2 minutes**.
- **Remplacement du `client_id` Console/TV par le `client_id` Web dans Spade, déduplication atomique de `PlaybackAccessToken_Template` & alerte sans campagne Drop** :
  - Empêche strictement tout `client_id` TV/Console (`ue6666qo983tsx6so1t0vnawi233wa`, exclu des Drops par Twitch) d'être envoyé dans le payload ou les headers Spade `minute-watched` : force systématiquement le `client_id` Web officiel (`kimne78kx3ncx6brgo4mv6wki5h1ko`) cohérent avec `"platform": "web"` / `"player": "site"`, avec un message clair dans les Logs si un token TV/Console est détecté.
  - Déduplication atomique avant appel réseau de `PlaybackAccessToken_Template` par `(channel, broadcast_id)` pour éviter deux appels consécutifs identiques sur le même live.
  - Affichage d'un avertissement clair dans l'onglet **Drops** et dans les Logs (`Aucune campagne Drop active détectée sur <channel>`) lorsqu'une chaîne regardée n'a aucune campagne Drop active.
- **Contournement `IntegrityCheckFailed` sur GraphQL Drops (`Client-Id` Android), variable `platform` sur `PlaybackAccessToken_Template` & anti-spam des logs d'erreurs** :
  - Passage de toutes les opérations GraphQL Drops (`ViewerDropsDashboard`, `Inventory`, `DropCampaignDetails`, `DropsHighlightService_AvailableDrops`, `DropsPage_ClaimDropRewards`) sur le `Client-Id` mobile Android Twitch (`kd1unb4b3q4t58fwlpcbzcbnm76a8fp`) avec un `User-Agent` Android cohérent (sans headers Web `Origin`/`Referer`/`Client-Integrity`), complété par un fallback automatique global vers Android dès qu'une requête renvoie `failed integrity check` / `IntegrityCheckFailed`.
  - Ajout de la variable obligatoire `"platform": "web"` (avec `isLive`, `login`, `isVod`, `vodID`, `playerType`) dans `PlaybackAccessToken_Template` (requête persistée et fallback inline) avec vérification stricte de `value` + `signature` avant les heartbeats Spade.
  - Suppression des logs en double (`[GraphQL]` + `[Drops]`) pour un même appel, déduplication de 30 secondes sur les messages d'erreur identiques dans l'onglet Logs, et garde anti-rafale (single-flight + cooldown 10s, contourné lors du clic manuel **Actualiser les Drops**) empêchant tout appel répété en boucle à `ViewerDropsDashboard`.
- **Faux positif « Liaison de compte requise » sur les badges Twitch et campagnes sans compte externe** :
  - Remplacement de la vérification naïve `isAccountConnected == false` par un indicateur explicite strict `requires_account_link: bool` côté Rust (`gql.rs`, `scheduler.rs`, `engine/mod.rs`), actif **uniquement** si les 4 conditions sont réunies : `accountLinkURL` externe `http(s)://` valide (hors `twitch.tv/drops`), campagne liée à un jeu externe (`game.is_some()`), `self.isAccountConnected == Some(false)` explicite, et aucun palier de la campagne déjà en progression ou réclamé.
  - Suppression totale des bulles d'alerte erronées sur les badges Twitch et jeux sans éditeur externe, tout en rendant l'alerte directement cliquable vers `accountLinkURL` avec infobulle FR/EN et log unique non répétitif lorsqu'une liaison est réellement requise.
- **Alignement Spade `minute-watched` sur TwitchDropsMiner, diagnostic `oauth2/validate` & `Client-Id` GraphQL Drops** :
  - **Logs de diagnostic OAuth & Spade** : journalise au démarrage/connexion le `client_id` exact, le `login` et les `scopes` validés par `GET https://id.twitch.tv/oauth2/validate` (sans jamais afficher le token), ainsi que `[Spade Debug]` affichant le JSON complet décodé envoyé dans `minute-watched`, le `Content-Type` (`application/x-www-form-urlencoded`) et le statut HTTP à chaque démarrage de slot ou changement de chaîne/jeu/focus.
  - **Champs complets Spade `properties` & `PlaybackAccessToken_Template`** : ajout de tous les champs exigés par le tracker Drops Twitch (`client_id`, `platform: "web"`, `player: "site"`, `location: "channel"`, `domain`/`host`/`url`, `live`, `logged_in`, `is_authenticated`, `muted`, `hidden`, `tab_hidden`, `user_id`/`login`/`broadcast_id`/`channel_id`/`channel` en `String`, `page_session_id`, `app_session_id`, `minutes_logged: 1`, et `game`/`game_id` omis uniquement si `stream.game` est `null`), initialisation via `PlaybackAccessToken_Template` avant le premier heartbeat et cadence stricte de **60 secondes** par slot (`>= 59s`, jamais en dessous de `58s`).
  - **`Client-Id` Web & headers de session sur GraphQL Drops** : envoi de `Client-Id: kimne78kx3ncx6brgo4mv6wki5h1ko`, `X-Device-Id` et `Client-Session-Id` sur toutes les requêtes Drops/Playback (`Inventory`, `ViewerDropsDashboard`, `DropCampaignDetails`, `DropsHighlightService_AvailableDrops`, `DropsPage_ClaimDropRewards`, `PlaybackAccessToken_Template`), avec journalisation claire et repli automatique en cas de `PersistedQueryNotFound` ou de rejet `401/403` lié au `Client-Id`.

## [1.8.0] - 2026-12-07

### Ajouts
- **Gestion des conflits Drops entre les 2 slots & Bannière de choix utilisateur** :
  - Détection vérifiée de l'éligibilité Drops par chaîne via `DropsHighlightService_AvailableDrops` (`allow.isEnabled`, `allow.channels`, `self.isAccountConnected` et campagnes de badges `game: null`) avec réévaluation immédiate à chaque changement de slot, de catégorie ou passage hors ligne.
  - **Bannière d'action requise** dans les onglets **Chaînes** et **Drops** dès que le Slot 1 et le Slot 2 regardent simultanément deux chaînes avec Drops actifs, permettant de choisir en 1 clic la chaîne prioritaire pour les Drops (`hidden: false`) tandis que le second slot passe en `hidden: true` pour continuer à gagner 100 % des points de chaîne et coffres bonus sans conflit Drops.
  - Badges explicites **`DROPS ACTIFS`** / **`DROPS EN PAUSE (Points actifs)`** + bouton 1 clic **`Basculer les Drops ici`** sur les cartes de Slots, avertissement de liaison de compte externe (`isAccountConnected == false`) dans l'onglet Drops et les Logs, et option **Résolution des conflits Drops** dans les Paramètres (`Me demander à chaque conflit (défaut)` ou `Prioriser automatiquement le Slot 1`).

### Corrections
- **Suivi Drops Spade (`minute-watched`) & Logs temps réel Hermes** :
  - Ajout du header `Cookie: unique_id=<device_id>` aligné avec `X-Device-Id`/`device_id`, différenciation dynamique du champ `hidden` entre le focus Drops (`false`) et le slot secondaire en conflit (`true`), rafraîchissement automatique des métadonnées live `broadcast_id`, `game` et `game_id` (omis uniquement pour les campagnes de badges sans jeu).
  - Séparation stricte du tag libre `"Drops"` et de l'éligibilité vérifiée `has_active_drops`, ajout de logs Spade structurés (`[Spade] Slot X -> <channel> | broadcast_id=... | game="..." (...) | drops_focus=... | status=...`) et journalisation directe des événements Hermes `drop-progress` / `drop-claim` dans l'onglet Logs.

## [1.7.0] - 2026-12-07

### Ajouts
- **Webhooks Discord en Anglais par défaut & Éditeur visuel de Message / Embed avec aperçu en direct** :
  - **Sélecteur de langue par webhook (`language`)** : modèles par défaut en **Anglais (`en`)** naturel sur les 10 types d'événements (`Giveaway active on {channel}`, `Drop Claimed`, `Bonus Chest Claimed`, etc.), avec choix optionnel **Français (`fr`)** ou **Identique à l'application (`app`)**.
  - **Modèles personnalisables par événement (`WebhookEventTemplate`)** : configuration JSON rétrocompatible permettant d'éditer pour chaque événement `content_template`, le mode texte pur ou embed (`use_embed`), le titre cliquable, la description, la couleur HEX, l'auteur avec avatar Twitch, la miniature, le footer, l'horodatage et une liste ordonnée de champs (`embed_fields` inline ou pleine largeur).
  - **Moteur Rust de substitution des variables dynamiques** : remplace `{mention}` (avec `allowed_mentions` adapté), `{channel}`, `{channel_url}`, `{avatar_url}`, `{game}`, `{title}`, `{viewers}`, `{source}`, `{timestamp}`, ainsi que les variables par événement (`{keyword}`, `{confidence}`, `{author}`, `{message}`, `{points}`, `{total_points}`, `{raid_target}`, `{drop_name}`, `{campaign_name}`), tout en nettoyant automatiquement les lignes et champs vides pour éviter tout rejet Discord `HTTP 400`.
  - **Éditeur visuel & Aperçu Discord en direct** : accessible depuis chaque webhook dans les Paramètres avec barre de variables cliquables (insertion au curseur), gestionnaire complet de champs, bouton **Réinitialiser par défaut (EN)**, maquette Discord sombre fidèle en temps réel et bouton **Envoyer un test sur Discord** testant le template exact en cours d'édition.

### Modifications
- **Simplification de la gestion des 2 slots de visionnage & statut direct `CHAT` (suppression du menu déroulant par chaîne et de l'état « En attente »)** :
  - Simplification de l'état de chaque chaîne à un simple `enabled: bool` (**Actif / En pause**) avec migration transparente des anciennes configurations 3 états (`paused` → `enabled = false`, `watch_and_chat`/`chat_only` → `enabled = true`).
  - Ajout d'un sélecteur déroulant direct de chaîne en ligne et d'un bouton **Libérer (`×`)** directement dans les cartes **Slot 1** et **Slot 2** du bandeau supérieur (avec libération automatique en mode Manuel si un stream passe hors ligne et bascule Spade immédiate, tout en maintenant l'ancienne chaîne en statut `CHAT` IRC).
  - Suppression complète du menu déroulant 3 états et du badge « En attente » : chaque carte de chaîne affiche désormais 4 statuts exclusifs clairs (**`SLOT 1`**, **`SLOT 2`**, **`CHAT`** pour toute autre chaîne active en ligne ou hors ligne, ou **`EN PAUSE`**), avec des boutons directs **`Slot 1`** / **`Slot 2`** en 1 clic et un simple bouton **Actif / En pause**.

## [1.6.0] - 2026-12-07

### Ajouts
- **Gestion explicite des 2 slots de visionnage actif & comportement par chaîne à 3 états** :
  - **Bandeau « Visionnage actif (X / 2 slots) »** en haut de l'onglet Chaînes affichant **Slot 1** et **Slot 2** côte à côte (avatar, streamer, catégorie, badge `SUB`, débit `~XXX pts/h`, boutons rapides **Changer / Assigner / Libérer** ou état vide « Libre — En attente d'un stream »).
  - **Sélecteur de mode Auto (Priorités) / Manuel (Verrouillé)** : le mode Auto remplit strictement les Slots 1 et 2 avec les 2 premières chaînes en ligne éligibles dans l'ordre sauvegardé (avec options Drops / Sub / Watch Streak si activées) ; le mode Manuel conserve strictement les chaînes assignées au Slot 1 et au Slot 2 tant qu'elles sont en ligne.
  - **Bouton « Regarder » (1 clic)** sur chaque carte de chaîne en ligne non regardée (assigne immédiatement un slot libre ou propose **Mettre en Slot 1** / **Mettre en Slot 2** si les 2 slots sont occupés, avec bascule Spade immédiate sans attendre le cycle de 60 s).
  - **Sélecteur de comportement à 3 états par chaîne** : `Visionnage + Chat` (défaut), `Chat uniquement` (chat IRC pour giveaways/raids/watchtime bots tiers sans jamais occuper un slot de visionnage) et `En pause`, avec badges d'état exclusifs (`SLOT 1`, `SLOT 2`, `EN ATTENTE`, `CHAT SEUL`, `EN PAUSE`, `HORS LIGNE`).
- **Intercepteur global d'erreurs GraphQL (`HTTP 200` + `"errors"`) & secours `DropCampaignDetails`** :
  - Inspecte systématiquement chaque réponse GraphQL (simple ou batch) même en `HTTP 200 OK` et journalise immédiatement le nom d'opération et le détail de l'erreur dans l'onglet Logs.
  - Ajout du secours `DropCampaignDetails` pour les campagnes actives sans `timeBasedDrops`, rafraîchissement Drops toutes les 3 minutes, logs explicites des transitions de slots (`[Spade] Slot 1 -> <channel> (broadcast_id=...)`) et confirmation du premier `HTTP 204 No Content`.

### Corrections
- **Présence IRC authentifiée & suivi d'uptime chat (`!myuptime` / `!watchtime` bloqué à 0 min)** :
  - Correction complète du handshake IRC : envoi de `CAP REQ :twitch.tv/membership twitch.tv/tags twitch.tv/commands` avant `PASS oauth:<token>` / `NICK <login>`, nettoyage des préfixes `oauth:` multiples, vérification du scope `chat:read`, et attente stricte du message `:tmi.twitch.tv 001` Welcome avant tout `JOIN` (empêchant Twitch d'ignorer silencieusement les `JOIN` envoyés trop tôt).
  - Remplacement des `JOIN` en rafale par une file prioritaire espacée de **650 ms** (Slots 1 et 2 d'abord → autres chaînes en ligne → chaînes hors ligne non en pause dont *Chat uniquement*, pour cumuler l'uptime dès la 1re minute du live) et passage de `irc_joined` à une **confirmation réelle Twitch** (`366` End of /NAMES ou `USERSTATE`, avec relance auto après 30 s, `PING`/`PONG` immédiat, timeout d'inactivité 5 min et reconnexion auto `RECONNECT`).
  - Ajout de logs explicites dans l'onglet Logs (`[IRC] Connecté en tant que <user>`, `[IRC] Salon rejoint : #<channel> (uptime & chat actifs)`, erreurs d'auth/déconnexion) et d'un témoin discret `IRC actif` / `Connexion IRC...` sur chaque carte de chaîne non en pause.
- **Bug de sélection des slots #1 / #3 au lieu de #1 / #2** : exposition explicite de `slot_1` et `slot_2` (`Option<String>` logins exacts) depuis le backend Rust comme source unique de vérité, sélection stricte des 2 premières chaînes éligibles dans l'ordre sauvegardé (`index 0` -> Slot 1, `index 1` -> Slot 2), suppression du détournement de slot par un simple tag `"Drops"` sans campagne active correspondante, et désactivation par défaut de l'éviction automatique du Slot 2 par Watch Streak.

## [1.5.1] - 2026-12-07

### Corrections
- **Pipeline Twitch Drops, campagnes de badges (`game: null`) & Auto-Claim** :
  - **Fiabilisation Spade `minute-watched`** : génération et conservation d'un `device_id` et d'un `client_session_id` stables (32 caractères) pour la session, envoi complet des headers attendus (`Client-Id`, `X-Device-Id`, `Authorization`, `User-Agent`, `Origin`, `Referer`), rafraîchissement à la volée de `broadcast_id` et `game` juste avant chaque heartbeat (détection immédiate des redémarrages de stream), omission propre de `game` / `game_id` pour les campagnes de badges sans jeu (jamais `"0"` ni chaîne vide), vérification stricte HTTP `204 No Content` et logs détaillés des 2 slots Spade actifs (`[Spade] Slot 1 : <channel> (broadcast_id=...)`) ainsi que de toute erreur dans l'onglet Logs.
  - **Onglet Drops vide & campagnes de badges (`game: null`)** : remplacement des hashes persistés obsolètes (`PersistedQueryNotFound` sur `Inventory` et `ViewerDropsDashboard`) par des requêtes GraphQL inline validées avec désérialisation tolérante (`#[serde(default)]` sur `game`, `accountLinkURL`, `imageURL`, `timeBasedDrops`, `startAt`, `endAt`), ajout de la récupération `channel.viewerDropCampaigns` sur les chaînes live surveillées, fusion dédupliquée de toutes les campagnes actives/en cours (y compris les badges sans jeu avec libellé de repli `"Événement Twitch"` / `"Twitch"`), synchronisation initiale dès la connexion + rafraîchissement périodique toutes les 4 minutes, et journalisation explicite de toute erreur GraphQL ou `serde_json` dans l'onglet Logs.
  - **Synchronisation temps réel Hermes v1 & Auto-Claim multi-paliers** : rechargement GraphQL complet automatique lorsqu'un événement `drop-progress` arrive pour un `drop_id` absent localement ou atteint 100 % sans `dropInstanceID`, ajout du fallback en mutation GraphQL inline sur `DropsPage_ClaimDropRewards` (dont le hash persisté renvoyait `PersistedQueryNotFound`), journalisation du nom exact du badge/drop réclamé ou de tout échec, dispatch vers les Webhooks Discord et rechargement post-claim pour débloquer immédiatement les paliers 2+ des badges.

## [1.5.0] - 2026-12-07

### Ajouts
- **Détection automatique du statut Abonné (Sub + Tier), estimation `~XXX pts/h` sur les slots actifs & Priorité Sub** :
  - **Détection Sub & Tier sans requête supplémentaire** : extrait automatiquement le statut d'abonné et le palier (`T1` `×1,2`, `T2` `×1,4`, `T3` `×2,0`) depuis les requêtes GraphQL existantes (`user.self.subscriptionBenefit { tier }` + `communityPoints.activeMultipliers`), complété en temps réel par l'événement IRCv3 `USERSTATE` (`subscriber=1`, badges `subscriber/` ou `founder/`). Le statut et le Tier sont persistés dans `state_cache.json` afin que le badge reste affiché même hors ligne et se mette à jour dès qu'un abonnement expire ou est renouvelé.
  - **Badge sobre `SUB` / `SUB T1–T3` & filtre rapide `Sub`** : pastille compacte dorée discrète à côté du nom du streamer avec infobulle FR/EN détaillant le multiplicateur actif, ainsi qu'un bouton de filtre rapide `Sub (N)` dans l'onglet Chaînes.
  - **Estimation du gain horaire (`~XXX pts/h`) uniquement sur les slots en visionnage actif** : pastille compacte émeraude affichée **exclusivement** sur les chaînes en Visionnage Actif Spade (jamais hors ligne ni IRC seul), ajustée dynamiquement selon le Tier d'abonnement et l'option `Auto-claim des coffres bonus` (`~320` / `~384` / `~448` / `~640 pts/h` avec coffres ; `~120` / `~144` / `~168` / `~240 pts/h` visionnage seul) avec infobulle de détail (hors Watch Streaks et Raids).
  - **Option Prioriser les chaînes abonnées (`prioritize_subscribed`)** : paramètre optionnel dans les Paramètres (désactivé par défaut) priorisant les chaînes abonnées en ligne sur les 2 slots de visionnage actif par Tier décroissant (`T3 → T2 → T1`) puis priorité manuelle, tout en préservant la priorité Drops et le prêt temporaire Watch Streak de 7 min.

## [1.4.1] - 2026-12-07

### Corrections
- **Erreur Windows Shell `'\\'` lors de la mise à jour intégrée (In-App Updater)** : nettoyage systématique de tous les chemins Windows (`clean_windows_path` supprimant les préfixes étendus `\\?\` / `\\?\UNC\` et les doubles `\\`), vérification de l'existence du binaire téléchargé avant exécution, et remplacement de l'appel inline `cmd.exe /C "... \"...\" ..."` (dont l'échappement `\"` de Rust provoquait l'erreur `Impossible de trouver '\\'`) par un script `.cmd` temporaire propre appelé via `cmd.exe /D /C call` avec arguments `%1`/`%2` sécurisés pour les modes Installé (NSIS/MSI) et Portable.

## [1.4.0] - 2026-12-07

### Ajouts
- **Webhooks Discord multi-salons avec pings de rôles & embeds riches** :
  - Configuration persistante `discord_webhooks` gérant un nombre illimité de webhooks Discord avec nom personnalisé du bot, interrupteur ON/OFF par webhook, validation stricte de l'URL Discord, filtre de source optionnel (`Toutes`, `Chaînes principales uniquement`, `Radar uniquement`) et routage par tags/catégories (ex. `SOT` pour séparer `#giveaways-sot` de `#giveaways-general`).
  - Abonnement fin sur **10 types d'événements** (`giveaway_detected`, `drop_claimed`, `bonus_chest_claimed`, `watch_streak`, `raid_joined`, `moment_claimed`, `channel_online`, `channel_offline`, `chat_mention`, `system_alert`), chacun avec sa propre configuration de ping (`Aucun`, `@here`, `@everyone`, IDs de rôles formatés auto en `<@&ROLE_ID>` ou `<@USER_ID>` placés hors embed dans `content` avec `allowed_mentions`).
  - Dispatcher asynchrone 100 % Rust (`discord_webhook.rs` sur `tokio::sync::mpsc`) actif même fenêtre fermée dans le System Tray, avec espacement minimal de 500 ms par webhook, anti-doublon 30 s, gestion automatique HTTP `429 Too Many Requests` (`retry_after`), embeds traduits EN/FR avec couleurs par catégorie et timestamps dynamiques `<t:UNIX:R>`, plus bouton **Tester** avec retour HTTP exact.
  - **Détection des mentions `@pseudo` en mot entier** dans le chat des chaînes principales pour être alerté lorsqu'un streamer ou un bot annonce ton pseudo comme gagnant (`chat_mention`).
  - Section dédiée **Webhooks Discord** et modale d'édition complète dans les **Paramètres** (URL masquée avec bouton afficher/masquer, badges d'événements/pings, info-bulle ID de rôle, boutons Tester/Modifier/Supprimer).

## [1.3.0] - 2026-12-07

### Ajouts
- **Système de mise à jour intégrée (In-App Updater) avec vérification SHA-256, règle des 3 versions et Patch Notes automatiques** :
  - Module Rust `updater` dédié vérifiant les GitHub Releases officielles 5 secondes après le démarrage puis toutes les 6 heures en arrière-plan (avec notification Windows cliquable dans le System Tray + bouton manuel **Vérifier les mises à jour** dans les Paramètres).
  - Détection automatique du mode d'exécution **Installé** (installeur NSIS silencieux `/S` + relance auto) vs **Portable** (remplacement sécurisé via `.exe.old` + nettoyage automatique au démarrage suivant).
  - Vérification cryptographique **SHA-256** obligatoire contre le `SHA256SUMS.txt` de la release avant toute application, avec barre de progression en temps réel et suppression immédiate en cas d'empreinte invalide.
  - **Règle des 3 versions de retard** : 1–2 versions de retard affichent un bandeau discret refusable (**Voir les notes**, **Mettre à jour**, **Plus tard**) ; 3 versions ou plus ouvrent une modale bloquante lançant automatiquement le téléchargement, la vérification SHA-256 et l'installation.
  - **Modale automatique « Nouveautés » après mise à jour** : affiche automatiquement les Patch Notes dans la langue active (FR/EN) après chaque mise à jour (`last_seen_version` persisté dans la config, fallback hors ligne sur le changelog embarqué et réouverture à tout moment depuis les Paramètres).

## [1.2.1] - 2026-12-07

### Ajouts
- **Analyse VirusTotal API v3 automatisée dans GitHub Actions** : `.github/workflows/release.yml` envoie automatiquement chaque binaire Windows généré (`-portable.exe`, `-setup.exe`, `.msi`) vers VirusTotal via `secrets.VT_API_KEY` (avec gestion de `/files/upload_url` au-delà de 32 Mo, pause de 3 secondes entre chaque envoi et mode dégradé non bloquant si le secret est absent ou en cas d'erreur/rate-limit) et génère automatiquement les liens cliquables `[View scan]` aux côtés des empreintes SHA-256 dans le tableau `## Checksums (SHA-256) & VirusTotal` des notes de release.

## [1.2.0] - 2026-12-07

### Ajouts
- **Radar Giveaways indépendant (IRC anonyme en lecture seule `justinfan`)** : onglet dédié **Radar Giveaways** propulsé par un pool WebSocket IRC anonyme shardé 100 % Rust (`PASS SCHMOOPIIE`, `NICK justinfanXXXXX`, ~85 chaînes live par socket, throttling 16 `JOIN` / 10s, plafond global configurable de 150 à 300 chaînes en ligne simultanées, lecture seule stricte sans aucun `PRIVMSG`, interrupteur ON/OFF indépendant, actif même fenêtre fermée dans le System Tray).
- **Source Radar A — Listes perso, Import `.txt` en masse & Tags** : configuration dédiée `radar.channels` avec modale d'import `.txt` ou copier-coller, nettoyage automatique (`@`, URLs Twitch, doublons, formats invalides), auto-tag intelligent depuis le nom du fichier (ex. `SOT.txt` -> `SOT`), barre de tags, filtre en ligne uniquement, affichage fluide paginé pour 300+ chaînes, actions groupées sur le tag actif (activer/désactiver/renommer/supprimer) et vérification de statut live par lots GQL publics (chunks de 30 toutes les 2m30, zéro requête de points).
- **Source Radar B — Scan automatique par Catégorie Twitch** : recherche et surveillance de catégories Twitch (ex. *Sea of Thieves*) via GQL public toutes les 4 minutes avec filtres par langues (`Toutes`, `FR`, `EN`, codes ISO libres), fourchette de viewers (`min_viewers` / `max_viewers`), mots-clés dans le titre optionnels et limite de chaînes par catégorie (50 par défaut, max 150).
- **Moteur de détection Giveaways v2 (Commandes `!` + Mots sans `!`)** : 5 garde-fous anti-faux-positifs pour les mots simples — filtrage natif des emotes IRCv3 (`emotes=`), mot isolé strict (2–24 caractères alphanumériques), seuil/fenêtre renforcés indépendants (`12` utilisateurs uniques / `35s`), liste pré-remplie et éditable de stopwords EN/FR, et **boost de contexte Mod / Streamer / Bot** sur 3 minutes (seuil réduit à `7` utilisateurs uniques + badge haute confiance), plus liste blanche éditable de **Mots-clés prioritaires** et toggle séparé de sécurité `auto_send_plain_words` (désactivé par défaut sur les chaînes principales).
- **Flux d'alertes persistantes & Exclusion en 1 clic** : ring buffer Rust de 100 alertes conservé dans le System Tray, badges de confiance et de source, notifications Windows natives cliquables (`Radar · <source>`), bouton **Ouvrir sur Twitch** et bouton rapide **Ignorer ce mot** en 1 clic.

## [1.1.0] - 2026-12-07

### Ajouts
- **Timer de visionnage par chaîne zéro-overhead** : le backend Rust stocke uniquement des timestamps Unix légers (`watching_since`, `irc_since`) et les secondes cumulées de session (aucun ticker par seconde en veille dans le System Tray) ; l'interface calcule et affiche en direct la durée écoulée (`14m 20s` / `01:14:20`) séparément pour le Visionnage actif et la Présence chat IRC uniquement lorsque la fenêtre est ouverte.
- Commande Tauri dédiée `get_logs`, filtre **Système** dans l'onglet Logs et journaux diagnostiques clairs pour le démarrage/arrêt des slots actifs, les heartbeats Spade `minute-watched` (`HTTP 204` ou erreur détaillée) et les variations de points de chaîne GraphQL (`+X pts`).
- Rafraîchissement GraphQL automatique des points et coffres bonus des chaînes actives dès la réouverture de la fenêtre depuis le System Tray.
- **Traduction intégrée Anglais / Français (EN / FR)** : détection automatique de la langue Windows (`auto`, `en`, `fr`) avec sélecteur instantané dans les Paramètres (sans redémarrage), dictionnaires frontend typés sans dépendance (`src/i18n/`) et module i18n backend Rust ultra-léger (`src-tauri/src/i18n.rs`) couvrant 100 % de l'interface, le menu et l'infobulle du System Tray, les notifications Windows natives cliquables, les logs d'activité et les messages d'erreur.
- **Priorité Watch Streak** (`prioritize_watch_streaks`, activée par défaut dans les Paramètres) : lorsque les 2 slots Spade sont déjà occupés et qu'une autre chaîne activée passe en ligne, l'ordonnanceur lui prête temporairement 1 slot non-Drops pendant **7 minutes** (une seule fois par session de live) afin de valider sa Watch Streak Twitch (+300 à +450 pts), puis rend automatiquement le slot à la chaîne prioritaire précédente sans jamais interrompre un Twitch Drop actif.
- Badge en direct `Watch Streak (X/7 min)` sur les lignes de chaînes lorsqu'un prêt de slot Watch Streak est en cours.
- Fallback GraphQL batché léger (`ChannelPointsContext`) interrogeant uniquement les chaînes en Visionnage Actif toutes les **2 min 30** pour détecter et réclamer les coffres bonus (`availableClaim.id`) même si un événement WebSocket temps réel est manqué.
- Fallback automatique en mutation GraphQL inline pour `ClaimCommunityPoints` au cas où Twitch fait tourner le hash de la requête persistée.
- Documentation et workflow bilingues (`README.md` / `README.fr.md`, `CHANGELOG.md` / `CHANGELOG.fr.md`, `AGENTS.md`, `LICENSE` bilingue et notes de release GitHub Actions générées depuis les changelogs).

### Modifications
- Les logs de réclamation des coffres bonus utilisent désormais le format unifié `[Bonus] +50 pts réclamés sur <chaine>`, et les éventuels échecs de réclamation remontent directement dans l'onglet Logs.
- Licence mise à jour en **All Rights Reserved** bilingue (code source visible uniquement à des fins de transparence et d'usage personnel ; copie, modification, redistribution, utilisation commerciale et revente strictement interdites).

### Corrections
- **Fiabilisation complète de la participation automatique aux Raids** : Hermes v1 s'abonne désormais au topic `raid.<channel_id>` (et aux moments) uniquement pour les chaînes activées **en ligne** et se désabonne automatiquement dès qu'une chaîne passe hors ligne, est désactivée ou que le moteur est en pause ; la mutation GraphQL `JoinRaid` vérifie désormais la réponse avec fallback automatique en mutation inline (`mutation JoinRaid($input: JoinRaidInput!)`) si le hash persisté échoue, déduplique les frames répétées `raid_update_v2` par `raidID`, couvre toutes les chaînes activées en ligne (et pas seulement les 2 slots Spade) et journalise clairement en EN/FR chaque raid rejoint (`[Raid] Rejoint le raid de <source> vers <cible>.`) ou échoué dans l'onglet Logs.
- **Bug critique de résolution de l'URL Spade** : `spade.rs` capturait auparavant l'expression JavaScript `window.__twilightSettings.spade_url` dans le HTML de Twitch et mettait en cache `https://gql.twitch.tv/gql` comme endpoint Spade, provoquant l'échec silencieux (`HTTP 400`) de tous les heartbeats `minute-watched` et bloquant la montée des points. L'extraction cible désormais strictement la clé JSON `"spade_url":"https://..."` dans `settings.<hash>.js` (`https://spade.twitch.tv/track`, `HTTP 204`), rejette `gql.twitch.tv`, invalide le cache sur toute erreur non-2xx et journalise toutes les erreurs Spade/GraphQL dans l'onglet Logs.
- Remplacement du champ déprécié `stream.tags` par `stream.freeformTags` dans les requêtes GraphQL batchées.
- Ajout d'une frame Hermes v1 dédiée `authenticate` après `welcome` avant les abonnements aux topics utilisateur authentifiés (`community-points-user-v1`, `user-drop-events`) pour fiabiliser la réception temps réel des coffres bonus et gains de points.

## [1.0.0] - 2026-12-06

### Ajouts
- Version initiale Windows développée en **Rust + Tauri v2 + Svelte 5** (zéro lecteur vidéo, zéro Electron/navigateur headless).
- **Architecture multi-chaînes à 2 niveaux** :
  - **Couche 1 — Visionnage actif (Spade `minute-watched`)** : plafonnée à 2 slots simultanés par défaut (limite serveur Twitch sur les points de chaîne, 1 campagne Drops active priorisée à la fois) avec rotation automatique par priorité et objectifs de temps par chaîne.
  - **Couche 2 — Présence chat IRC multiplexée** : unique connexion WebSocket (`wss://irc-ws.chat.twitch.tv:443`) rejoignant simultanément toutes les chaînes en ligne activées pour accumuler le watchtime des bots tiers (StreamElements, Wizebot, Streamlabs…) et quittant automatiquement dès leur passage hors ligne.
- Monitoring temps réel via **Twitch Hermes WebSocket** et requêtes **GraphQL** batchées (avec affichage permanent du solde de points même pour les chaînes hors ligne).
- Récolte automatique des points de chaîne, des coffres bonus (+50 pts), Auto-Claim des Twitch Drops et options Raids / Moments.
- **Détecteur de Giveaways IRC & Notifications Windows cliquables** : fenêtre glissante par utilisateurs uniques (`8` utilisateurs / `45s` par défaut), blacklist éditable, cooldown par chaîne/commande (`15 min`), option d'auto-envoi chat (désactivée par défaut) avec délai aléatoire humain (`2–7s`), gestion des erreurs `NOTICE` IRC et notifications Windows natives cliquables ouvrant `https://twitch.tv/<chaine>`.
- Connexion Twitch sécurisée via **OAuth Device Code Flow** (`twitch.tv/activate`, avec Client-ID personnalisé optionnel) et plan B garanti par import du cookie navigateur `auth-token` avec validation GQL `currentUser`, stockés chiffrés dans le **Gestionnaire d'identifiants Windows**.
- Intégration **System Tray** basse consommation : fermer la fenêtre (`X`) détruit WebView2 pour libérer la RAM graphique tout en laissant le moteur Rust actif en arrière-plan, avec autostart Windows et Import/Export JSON de la configuration.
- Pipeline automatisé de compilation et publication Windows sur **GitHub Actions** avec empreintes `SHA256SUMS.txt`.

[Unreleased]: https://github.com/sonny3828/TwitchViewer/compare/v1.12.1...HEAD
[1.12.1]: https://github.com/sonny3828/TwitchViewer/compare/v1.12.0...v1.12.1
[1.12.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.11.1...v1.12.0
[1.11.1]: https://github.com/sonny3828/TwitchViewer/compare/v1.11.0...v1.11.1
[1.11.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.10.1...v1.11.0
[1.10.1]: https://github.com/sonny3828/TwitchViewer/compare/v1.10.0...v1.10.1
[1.10.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.9.1...v1.10.0
[1.9.1]: https://github.com/sonny3828/TwitchViewer/compare/v1.9.0...v1.9.1
[1.9.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.8.0...v1.9.0
[1.8.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.7.0...v1.8.0
[1.7.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.6.0...v1.7.0
[1.6.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.5.1...v1.6.0
[1.5.1]: https://github.com/sonny3828/TwitchViewer/compare/v1.5.0...v1.5.1
[1.5.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.4.1...v1.5.0
[1.4.1]: https://github.com/sonny3828/TwitchViewer/compare/v1.4.0...v1.4.1
[1.4.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.3.0...v1.4.0
[1.3.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.2.1...v1.3.0
[1.2.1]: https://github.com/sonny3828/TwitchViewer/compare/v1.2.0...v1.2.1
[1.2.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/sonny3828/TwitchViewer/releases/tag/v1.0.0
