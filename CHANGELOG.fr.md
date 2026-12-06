[English](CHANGELOG.md) · **Français**

# Journal des modifications (Changelog)

Toutes les modifications notables apportées à **TwitchViewer** sont documentées dans ce fichier.

Le format s'appuie sur [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/),
et ce projet respecte le [Versionnage Sémantique (SemVer)](https://semver.org/lang/fr/).

---

## [Unreleased]

### Ajouts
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
- Ajout d'une frame Hermes v1 dédiée `authenticate` après `welcome` avant les abonnements aux topics utilisateur authentifiés (`community-points-user-v1`, `user-drop-events`) pour fiabiliser la réception temps réel des coffres bonus et gains de points.

---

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

[Unreleased]: https://github.com/sonny3828/TwitchViewer/compare/v1.0.0...HEAD
[1.0.0]: https://github.com/sonny3828/TwitchViewer/releases/tag/v1.0.0
