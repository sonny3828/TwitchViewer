use serde::{Deserialize, Serialize};

use crate::engine::giveaway::GiveawayConfidence;
use crate::models::config::{LanguageSetting, WatchGoalAction, WebhookEventType};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    En,
    Fr,
}

impl Lang {
    pub fn as_u8(self) -> u8 {
        match self {
            Lang::En => 0,
            Lang::Fr => 1,
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Lang::Fr,
            _ => Lang::En,
        }
    }

    pub fn resolve(setting: LanguageSetting) -> Self {
        match setting {
            LanguageSetting::En => Lang::En,
            LanguageSetting::Fr => Lang::Fr,
            LanguageSetting::Auto => detect_system_language(),
        }
    }
}

/// Detects the Windows OS user locale without external crates.
/// Returns `Lang::Fr` if locale starts with `fr`, otherwise defaults to `Lang::En`.
pub fn detect_system_language() -> Lang {
    #[cfg(windows)]
    {
        use windows::Win32::Globalization::GetUserDefaultLocaleName;

        let mut buf = [0u16; 85];
        let len = unsafe { GetUserDefaultLocaleName(&mut buf) };
        if len > 1 {
            let locale = String::from_utf16_lossy(&buf[..(len as usize - 1)]).to_lowercase();
            if locale.starts_with("fr") {
                return Lang::Fr;
            }
            return Lang::En;
        }
    }

    if let Ok(env_lang) = std::env::var("LANG") {
        if env_lang.to_lowercase().starts_with("fr") {
            return Lang::Fr;
        }
    }
    Lang::En
}

// ---------- System Tray ----------

pub fn tray_open(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Open TwitchViewer",
        Lang::Fr => "Ouvrir TwitchViewer",
    }
}

pub fn tray_pause(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Pause",
        Lang::Fr => "Mettre en pause",
    }
}

pub fn tray_resume(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Resume",
        Lang::Fr => "Reprendre",
    }
}

pub fn tray_quit(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Quit completely",
        Lang::Fr => "Quitter complètement",
    }
}

pub fn tray_status_label(lang: Lang, paused: bool, watching_count: usize, irc_chats_count: usize) -> String {
    match lang {
        Lang::En => {
            if paused {
                "Status: Paused".to_string()
            } else {
                let w = if watching_count == 1 {
                    "1 active watching".to_string()
                } else {
                    format!("{watching_count} active watching")
                };
                let c = if irc_chats_count == 1 {
                    "1 monitored chat".to_string()
                } else {
                    format!("{irc_chats_count} monitored chats")
                };
                format!("{w} / {c}")
            }
        }
        Lang::Fr => {
            if paused {
                "Statut : En pause".to_string()
            } else {
                let w = if watching_count <= 1 {
                    format!("{watching_count} visionnage actif")
                } else {
                    format!("{watching_count} visionnages actifs")
                };
                let c = if irc_chats_count <= 1 {
                    format!("{irc_chats_count} chat surveillé")
                } else {
                    format!("{irc_chats_count} chats surveillés")
                };
                format!("{w} / {c}")
            }
        }
    }
}

pub fn tray_tooltip(lang: Lang, paused: bool, watching_count: usize, irc_chats_count: usize) -> String {
    format!(
        "TwitchViewer — {}",
        tray_status_label(lang, paused, watching_count, irc_chats_count)
    )
}

// ---------- Windows Toast Notifications ----------

pub fn toast_open_stream(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Open stream",
        Lang::Fr => "Ouvrir le stream",
    }
}

pub fn toast_open_channel(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Open channel",
        Lang::Fr => "Ouvrir la chaîne",
    }
}

pub fn toast_open_inventory(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Open inventory",
        Lang::Fr => "Ouvrir l'inventaire",
    }
}

pub fn toast_open_generic(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Open",
        Lang::Fr => "Ouvrir",
    }
}

pub fn toast_giveaway_title(lang: Lang, channel_login: &str, command: &str) -> String {
    match lang {
        Lang::En => format!("Giveaway on {channel_login} — {command}"),
        Lang::Fr => format!("Giveaway sur {channel_login} — {command}"),
    }
}

pub fn toast_giveaway_body(lang: Lang, unique_users: usize, auto_sent: bool) -> String {
    match (lang, auto_sent) {
        (Lang::En, true) => format!(
            "{unique_users} unique users • Command auto-sent — Click to follow/claim"
        ),
        (Lang::En, false) => format!(
            "{unique_users} unique users • Giveaway detected — Click to participate"
        ),
        (Lang::Fr, true) => format!(
            "{unique_users} utilisateurs uniques • Commande envoyée auto — Cliquez pour suivre/claim"
        ),
        (Lang::Fr, false) => format!(
            "{unique_users} utilisateurs uniques • Giveaway détecté — Cliquez pour participer"
        ),
    }
}

pub fn toast_drop_claimed_title(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Twitch Drop claimed!",
        Lang::Fr => "Twitch Drop réclamé !",
    }
}

pub fn toast_goal_reached_title(lang: Lang, login: &str) -> String {
    match lang {
        Lang::En => format!("Watch goal reached — {login}"),
        Lang::Fr => format!("Objectif atteint — {login}"),
    }
}

pub fn toast_session_expired_title(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "TwitchViewer — Session expired",
        Lang::Fr => "TwitchViewer — Session expirée",
    }
}

pub fn toast_session_expired_body(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Your Twitch token has expired — please sign in again in TwitchViewer.",
        Lang::Fr => "Ton token Twitch a expiré — reconnecte-toi dans TwitchViewer.",
    }
}

// ---------- Activity Logs ----------

pub fn log_engine_started(lang: Lang) -> String {
    match lang {
        Lang::En => "TwitchViewer started (Rust engine active).".to_string(),
        Lang::Fr => "TwitchViewer démarré (moteur Rust actif).".to_string(),
    }
}

pub fn log_paused_from_tray(lang: Lang, paused: bool) -> String {
    match (lang, paused) {
        (Lang::En, true) => "Engine paused from System Tray.".to_string(),
        (Lang::En, false) => "Engine resumed from System Tray.".to_string(),
        (Lang::Fr, true) => "Moteur mis en pause depuis le System Tray.".to_string(),
        (Lang::Fr, false) => "Moteur repris depuis le System Tray.".to_string(),
    }
}

pub fn log_paused_from_ui(lang: Lang, paused: bool) -> String {
    match (lang, paused) {
        (Lang::En, true) => "Engine paused.".to_string(),
        (Lang::En, false) => "Engine resumed.".to_string(),
        (Lang::Fr, true) => "Moteur mis en pause.".to_string(),
        (Lang::Fr, false) => "Moteur repris.".to_string(),
    }
}

pub fn log_session_restored(lang: Lang, user: &str) -> String {
    match lang {
        Lang::En => format!("Twitch session restored ({user})."),
        Lang::Fr => format!("Session Twitch restaurée ({user})."),
    }
}

pub fn log_oauth_validated(
    lang: Lang,
    login: &str,
    client_id: &str,
    scopes: &[String],
    via_oauth_validate: bool,
) -> String {
    let scope_str = if scopes.is_empty() {
        "(default first-party)".to_string()
    } else {
        scopes.join(", ")
    };
    let source = if via_oauth_validate {
        "oauth2/validate"
    } else {
        "GQL currentUser fallback"
    };
    match lang {
        Lang::En => format!(
            "[Auth] Token validated via {source} | login={login} | client_id={client_id} | scopes=[{scope_str}]"
        ),
        Lang::Fr => format!(
            "[Auth] Token validé via {source} | login={login} | client_id={client_id} | scopes=[{scope_str}]"
        ),
    }
}

pub fn log_auth_console_token_override(lang: Lang, client_id: &str, web_client_id: &str) -> String {
    match lang {
        Lang::En => format!(
            "[Auth] TV/Console token detected ({client_id}) — using official Web client_id ({web_client_id}) for Spade Drops."
        ),
        Lang::Fr => format!(
            "[Auth] Token TV/Console détecté ({client_id}) — utilisation du client_id Web officiel ({web_client_id}) pour Spade Drops."
        ),
    }
}

pub fn log_device_login(lang: Lang, user: &str, read: bool, edit: bool) -> String {
    match lang {
        Lang::En => format!("Signed in to Twitch via Device Code ({user}) — IRC read: {read}, edit: {edit}."),
        Lang::Fr => format!("Connecté à Twitch via Device Code ({user}) — IRC read: {read}, edit: {edit}."),
    }
}

pub fn log_manual_login(lang: Lang, user: &str, read: bool, edit: bool) -> String {
    match lang {
        Lang::En => format!("Twitch OAuth token / auth-token imported ({user}) — IRC read: {read}, edit: {edit}."),
        Lang::Fr => format!("Token OAuth / auth-token importé ({user}) — IRC read: {read}, edit: {edit}."),
    }
}

pub fn log_logged_out(lang: Lang) -> String {
    match lang {
        Lang::En => "Signed out of Twitch (credentials removed from Windows Credential Manager).".to_string(),
        Lang::Fr => "Déconnecté du compte Twitch (identifiants supprimés du Coffre Windows).".to_string(),
    }
}

pub fn log_channel_added(lang: Lang, display_name: &str) -> String {
    match lang {
        Lang::En => format!("Channel added: {display_name}"),
        Lang::Fr => format!("Chaîne ajoutée : {display_name}"),
    }
}

pub fn log_channel_removed(lang: Lang, login: &str) -> String {
    match lang {
        Lang::En => format!("Channel removed: {login}"),
        Lang::Fr => format!("Chaîne supprimée : {login}"),
    }
}

pub fn log_stream_online(lang: Lang, display_name: &str, game: Option<&str>) -> String {
    match lang {
        Lang::En => format!(
            "{display_name} went ONLINE ({}).",
            game.unwrap_or("Unknown category")
        ),
        Lang::Fr => format!(
            "{display_name} vient de passer EN LIGNE ({}).",
            game.unwrap_or("Catégorie inconnue")
        ),
    }
}

pub fn log_stream_online_realtime(lang: Lang, display_name: &str) -> String {
    match lang {
        Lang::En => format!("{display_name} went ONLINE (real-time)."),
        Lang::Fr => format!("{display_name} est passé EN LIGNE (temps réel)."),
    }
}

pub fn log_stream_offline(lang: Lang, name: &str, realtime: bool) -> String {
    match (lang, realtime) {
        (Lang::En, true) => format!("{name} went offline (real-time)."),
        (Lang::En, false) => format!("{name} is now offline."),
        (Lang::Fr, true) => format!("{name} est passé hors ligne (temps réel)."),
        (Lang::Fr, false) => format!("{name} est maintenant hors ligne."),
    }
}

pub fn log_gql_sync_error(lang: Lang, err: &str) -> String {
    match lang {
        Lang::En => format!("GraphQL sync error: {err}"),
        Lang::Fr => format!("Erreur synchronisation GraphQL : {err}"),
    }
}

pub fn log_slot_started(lang: Lang, login: &str) -> String {
    match lang {
        Lang::En => format!("[Watching] Active slot started on {login}."),
        Lang::Fr => format!("[Visionnage] Slot actif démarré sur {login}."),
    }
}

pub fn log_slot_stopped(lang: Lang, login: &str) -> String {
    match lang {
        Lang::En => format!("[Watching] Active slot stopped on {login}."),
        Lang::Fr => format!("[Visionnage] Slot actif arrêté sur {login}."),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn log_spade_detailed(
    _lang: Lang,
    slot_index: u8,
    login: &str,
    broadcast_id: &str,
    game_name: Option<&str>,
    game_id: Option<&str>,
    drops_focus: bool,
    status_code: u16,
) -> String {
    let g_name = game_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("none");
    let g_id = game_id
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "0")
        .unwrap_or("-");
    format!(
        "[Spade] Slot {slot_index} -> {login} | broadcast_id={broadcast_id} | game=\"{g_name}\" ({g_id}) | drops_focus={drops_focus} | status={status_code}"
    )
}

pub fn log_spade_debug(
    _lang: Lang,
    slot_index: u8,
    login: &str,
    content_type: &str,
    status_code: u16,
    decoded_json: &str,
) -> String {
    format!(
        "[Spade Debug] Slot {slot_index} ({login}) | Content-Type={content_type} | HTTP {status_code} | payload={decoded_json}"
    )
}

pub fn log_playback_token_init(
    lang: Lang,
    login: &str,
    broadcast_id: &str,
    ok: bool,
    detail: Option<&str>,
) -> String {
    match (lang, ok) {
        (Lang::En, true) => format!(
            "[Spade] PlaybackAccessToken_Template initialized for {login} (broadcast_id={broadcast_id})."
        ),
        (Lang::Fr, true) => format!(
            "[Spade] PlaybackAccessToken_Template initialisé pour {login} (broadcast_id={broadcast_id})."
        ),
        (Lang::En, false) => format!(
            "[Spade] PlaybackAccessToken_Template warning for {login}: {}",
            detail.unwrap_or("empty token")
        ),
        (Lang::Fr, false) => format!(
            "[Spade] Avertissement PlaybackAccessToken_Template pour {login} : {}",
            detail.unwrap_or("jeton vide")
        ),
    }
}

pub fn log_drops_gql_client_id_fallback(
    lang: Lang,
    op_name: &str,
    status_code: u16,
    fallback_client_id: &str,
) -> String {
    match lang {
        Lang::En => format!(
            "[GraphQL] {op_name}: Web Client-Id rejected (HTTP {status_code}); falling back to session Client-Id ({fallback_client_id})."
        ),
        Lang::Fr => format!(
            "[GraphQL] {op_name} : Client-Id Web refusé (HTTP {status_code}) ; bascule sur le Client-Id de session ({fallback_client_id})."
        ),
    }
}

pub fn log_spade_slot_active(lang: Lang, slot_index: usize, login: &str, broadcast_id: &str) -> String {
    match lang {
        Lang::En => format!("[Spade] Slot {slot_index} -> {login} (broadcast_id={broadcast_id})"),
        Lang::Fr => format!("[Spade] Slot {slot_index} -> {login} (broadcast_id={broadcast_id})"),
    }
}

pub fn log_spade_slot_freed(lang: Lang, slot_index: usize) -> String {
    match lang {
        Lang::En => format!("[Spade] Slot {slot_index} -> free"),
        Lang::Fr => format!("[Spade] Slot {slot_index} -> libre"),
    }
}

pub fn log_spade_first_204_confirmed(lang: Lang, login: &str, broadcast_id: &str) -> String {
    match lang {
        Lang::En => format!(
            "[Spade] Confirmed HTTP 204 No Content on {login} (broadcast_id={broadcast_id})."
        ),
        Lang::Fr => format!(
            "[Spade] Premier HTTP 204 No Content confirmé sur {login} (broadcast_id={broadcast_id})."
        ),
    }
}

pub fn log_gql_http200_error(lang: Lang, op_name: &str, detail: &str) -> String {
    match lang {
        Lang::En => format!("[GraphQL] {op_name} error (HTTP 200): {detail}"),
        Lang::Fr => format!("[GraphQL] Erreur {op_name} (HTTP 200) : {detail}"),
    }
}

pub fn err_invalid_slot(lang: Lang) -> String {
    match lang {
        Lang::En => "Invalid watching slot (must be 1 or 2).".to_string(),
        Lang::Fr => "Slot de visionnage invalide (doit être 1 ou 2).".to_string(),
    }
}

pub fn err_drops_channel_not_in_slot(lang: Lang, login: &str) -> String {
    match lang {
        Lang::En => format!("Channel '{login}' is not currently occupying Slot 1 or Slot 2."),
        Lang::Fr => format!("La chaîne « {login} » n'occupe actuellement ni le Slot 1 ni le Slot 2."),
    }
}

pub fn log_drops_conflict_detected(lang: Lang, slot1: &str, slot2: &str) -> String {
    match lang {
        Lang::En => format!(
            "[Drops] Conflict: both {slot1} (Slot 1) and {slot2} (Slot 2) have active Drops — choose which channel receives Drops progress."
        ),
        Lang::Fr => format!(
            "[Drops] Conflit : {slot1} (Slot 1) et {slot2} (Slot 2) ont tous les deux des Drops actifs — choisis quelle chaîne reçoit la progression Drops."
        ),
    }
}

pub fn log_drops_focus_selected(lang: Lang, chosen: &str, secondary: Option<&str>) -> String {
    match (lang, secondary) {
        (Lang::En, Some(other)) => format!(
            "[Drops] Focus set on {chosen} (hidden=false). {other} continues earning channel points in background (hidden=true)."
        ),
        (Lang::En, None) => format!("[Drops] Focus set on {chosen} (hidden=false)."),
        (Lang::Fr, Some(other)) => format!(
            "[Drops] Priorité Drops définie sur {chosen} (hidden=false). {other} continue de gagner les points de chaîne en arrière-plan (hidden=true)."
        ),
        (Lang::Fr, None) => format!("[Drops] Priorité Drops définie sur {chosen} (hidden=false)."),
    }
}

pub fn log_drops_account_not_connected(
    lang: Lang,
    campaign_name: &str,
    account_link_url: &str,
) -> String {
    match lang {
        Lang::En => format!(
            "[Drops] Account link required for \"{campaign_name}\" ({account_link_url})"
        ),
        Lang::Fr => format!(
            "[Drops] Liaison de compte requise pour « {campaign_name} » ({account_link_url})"
        ),
    }
}

pub fn log_drops_no_campaign_on_channel(
    lang: Lang,
    channel_login: &str,
    game_name: Option<&str>,
) -> String {
    match (lang, game_name.map(str::trim).filter(|s| !s.is_empty())) {
        (Lang::En, Some(game)) => {
            format!("[Drops] No active Drop campaign detected on {channel_login} ({game}).")
        }
        (Lang::En, None) => {
            format!("[Drops] No active Drop campaign detected on {channel_login}.")
        }
        (Lang::Fr, Some(game)) => {
            format!("[Drops] Aucune campagne Drop active détectée sur {channel_login} ({game}).")
        }
        (Lang::Fr, None) => {
            format!("[Drops] Aucune campagne Drop active détectée sur {channel_login}.")
        }
    }
}

pub fn log_hermes_drop_progress(_lang: Lang, drop_id: &str, cur: u32, req: u32) -> String {
    format!("[Hermes Drop] drop_id={drop_id} progress={cur}/{req} min")
}

pub fn log_hermes_drop_claim_ready(lang: Lang, drop_id: &str, instance_id: &str) -> String {
    match lang {
        Lang::En => format!("[Hermes Drop] drop_id={drop_id} ready to claim (instance={instance_id})"),
        Lang::Fr => format!("[Hermes Drop] drop_id={drop_id} prêt à réclamer (instance={instance_id})"),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn log_hls_stream_validated(
    lang: Lang,
    channel: &str,
    quality: &str,
    client_id: &str,
    auth_user_id_ok: bool,
    chunks_checked: usize,
    play_session_id: &str,
    status_code: u16,
) -> String {
    let auth_tag = if auth_user_id_ok { "OK" } else { "NULL" };
    match lang {
        Lang::En => format!(
            "[Drops HLS] Video stream validated for {channel} (quality={quality}, client_id={client_id}, token_user_id={auth_tag}, chunks_HEAD={chunks_checked}x HTTP {status_code}, play_session_id={play_session_id})"
        ),
        Lang::Fr => format!(
            "[Drops HLS] Flux vidéo validé pour {channel} (qualité={quality}, client_id={client_id}, token_user_id={auth_tag}, chunks_HEAD={chunks_checked}x HTTP {status_code}, play_session_id={play_session_id})"
        ),
    }
}

pub fn log_hls_unauthenticated_token(
    lang: Lang,
    channel: &str,
    client_id: &str,
    forbidden: bool,
    reason: Option<&str>,
) -> String {
    match (lang, forbidden) {
        (Lang::En, true) => format!(
            "[Drops HLS] PlaybackAccessToken forbidden for {channel} (client_id={client_id}, reason={}) — Twitch will not credit Drops on this channel.",
            reason.unwrap_or("unknown")
        ),
        (Lang::Fr, true) => format!(
            "[Drops HLS] PlaybackAccessToken refusé (forbidden) pour {channel} (client_id={client_id}, raison={}) — Twitch ne créditera pas les Drops sur cette chaîne.",
            reason.unwrap_or("inconnue")
        ),
        (Lang::En, false) => format!(
            "[Drops HLS] Warning: PlaybackAccessToken for {channel} (client_id={client_id}) returned user_id=null (anonymous) — Drops cannot progress without an authenticated video token."
        ),
        (Lang::Fr, false) => format!(
            "[Drops HLS] Attention : PlaybackAccessToken pour {channel} (client_id={client_id}) a renvoyé user_id=null (anonyme) — les Drops ne peuvent pas progresser sans jeton vidéo authentifié."
        ),
    }
}

pub fn log_drops_sync_diagnostic(
    lang: Lang,
    inventory_count: usize,
    dashboard_campaigns_count: usize,
    watched_summary: &str,
) -> String {
    match lang {
        Lang::En => format!(
            "[Drops] Sync: Inventory={inventory_count} drop(s), Dashboard={dashboard_campaigns_count} active campaign(s) | Watched: {watched_summary}"
        ),
        Lang::Fr => format!(
            "[Drops] Synchro : Inventaire={inventory_count} drop(s), Tableau={dashboard_campaigns_count} campagne(s) active(s) | Visionnage : {watched_summary}"
        ),
    }
}

pub fn log_drops_slot_eligible_item(
    lang: Lang,
    login: &str,
    campaign_name: &str,
    drop_id: &str,
    cur_min: u32,
    req_min: u32,
) -> String {
    match lang {
        Lang::En => format!("{login}=ELIGIBLE(\"{campaign_name}\", drop={drop_id}, {cur_min}/{req_min}m)"),
        Lang::Fr => format!("{login}=ÉLIGIBLE(« {campaign_name} », drop={drop_id}, {cur_min}/{req_min}m)"),
    }
}

pub fn log_drops_slot_ineligible_item(lang: Lang, login: &str, game_name: Option<&str>) -> String {
    let g = game_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("-");
    match lang {
        Lang::En => format!("{login}=no_active_campaign(game={g})"),
        Lang::Fr => format!("{login}=aucune_campagne_active(jeu={g})"),
    }
}

pub fn log_drops_slot_none_watched(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "none",
        Lang::Fr => "aucun",
    }
}

pub fn log_drops_current_session_active(
    lang: Lang,
    channel: &str,
    drop_id: &str,
    cur_min: u32,
    req_min: u32,
    game_name: Option<&str>,
) -> String {
    let g = game_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("-");
    match lang {
        Lang::En => format!(
            "[Drops Session] Twitch confirmed active Drop on {channel}: drop_id={drop_id} ({cur_min}/{req_min} min, game={g})"
        ),
        Lang::Fr => format!(
            "[Drops Session] Twitch confirme un Drop actif sur {channel} : drop_id={drop_id} ({cur_min}/{req_min} min, jeu={g})"
        ),
    }
}

pub fn log_drops_current_session_null(
    lang: Lang,
    channel: &str,
    campaign_name: &str,
    is_tv_token: bool,
) -> String {
    match (lang, is_tv_token) {
        (Lang::En, true) => format!(
            "[Drops Session] DropCurrentSessionContext returned null on {channel} (campaign \"{campaign_name}\"). Note: your current session uses a TV/Console Device Flow token — if progress stays at 0%, import your Twitch Web browser auth-token cookie in Settings -> Account."
        ),
        (Lang::Fr, true) => format!(
            "[Drops Session] DropCurrentSessionContext a renvoyé null sur {channel} (campagne « {campaign_name} »). Note : ta session utilise un token TV/Console Device Flow — si la progression reste à 0 %, importe ton cookie navigateur auth-token dans Paramètres -> Compte."
        ),
        (Lang::En, false) => format!(
            "[Drops Session] DropCurrentSessionContext returned null on {channel} (campaign \"{campaign_name}\") — waiting for Twitch backend to register HLS playback."
        ),
        (Lang::Fr, false) => format!(
            "[Drops Session] DropCurrentSessionContext a renvoyé null sur {channel} (campagne « {campaign_name} ») — en attente de validation du flux HLS par Twitch."
        ),
    }
}

pub fn log_hls_error(lang: Lang, channel: &str, err: &str) -> String {
    match lang {
        Lang::En => format!("[Drops HLS] Video stream error for {channel}: {err}"),
        Lang::Fr => format!("[Drops HLS] Erreur flux vidéo pour {channel} : {err}"),
    }
}

pub fn log_hermes_connected(lang: Lang, is_reconnect: bool) -> String {
    match (lang, is_reconnect) {
        (Lang::En, false) => "[Hermes] Connected to Twitch real-time WebSocket (user-drop-events active).".to_string(),
        (Lang::En, true) => "[Hermes] Reconnected to Twitch real-time WebSocket (re-subscribed to user-drop-events).".to_string(),
        (Lang::Fr, false) => "[Hermes] Connecté au WebSocket temps réel Twitch (user-drop-events actif).".to_string(),
        (Lang::Fr, true) => "[Hermes] Reconnecté au WebSocket temps réel Twitch (réabonné à user-drop-events).".to_string(),
    }
}

pub fn log_hermes_disconnected(lang: Lang, reason: &str) -> String {
    match lang {
        Lang::En => format!("[Hermes] Disconnected ({reason}) — reconnecting with exponential backoff..."),
        Lang::Fr => format!("[Hermes] Déconnecté ({reason}) — reconnexion avec backoff exponentiel..."),
    }
}

pub fn log_spade_ok(lang: Lang, login: &str, status_code: u16) -> String {
    match lang {
        Lang::En => format!("[Spade] minute-watched heartbeat sent for {login} (HTTP {status_code})."),
        Lang::Fr => format!("[Spade] Heartbeat minute-watched envoyé sur {login} (HTTP {status_code})."),
    }
}

pub fn log_spade_error(lang: Lang, login: &str, err: &str) -> String {
    match lang {
        Lang::En => format!("[Spade] minute-watched failed for {login}: {err}"),
        Lang::Fr => format!("[Spade] Échec minute-watched sur {login} : {err}"),
    }
}

pub fn log_points_gql_delta(lang: Lang, login: &str, delta: u64, balance: u64) -> String {
    match lang {
        Lang::En => format!("[Points] +{delta} pts on {login} (GraphQL sync) — Balance: {balance} pts"),
        Lang::Fr => format!("[Points] +{delta} pts sur {login} (synchro GraphQL) — Solde : {balance} pts"),
    }
}

pub fn log_bonus_poll_error(lang: Lang, err: &str) -> String {
    match lang {
        Lang::En => format!("[Points] Active channels points/bonus refresh error: {err}"),
        Lang::Fr => format!("[Points] Erreur rafraîchissement points/bonus actifs : {err}"),
    }
}

pub fn log_points_earned(lang: Lang, delta: i64, login: &str, reason: &str, balance: u64) -> String {
    match lang {
        Lang::En => format!("+{delta} pts on {login} ({reason}) — Balance: {balance} pts"),
        Lang::Fr => format!("+{delta} pts sur {login} ({reason}) — Solde : {balance} pts"),
    }
}

pub fn log_bonus_claimed(lang: Lang, login: &str) -> String {
    match lang {
        Lang::En => format!("[Bonus] +50 pts claimed on {login}"),
        Lang::Fr => format!("[Bonus] +50 pts réclamés sur {login}"),
    }
}

pub fn log_bonus_failed(lang: Lang, login: &str, err: &str) -> String {
    match lang {
        Lang::En => format!("[Bonus] Failed to claim chest on {login}: {err}"),
        Lang::Fr => format!("[Bonus] Échec réclamation coffre sur {login} : {err}"),
    }
}

pub fn drop_fallback_game(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Twitch",
        Lang::Fr => "Événement Twitch",
    }
}

pub fn log_drop_claimed(lang: Lang, benefit: &str, game: &str) -> String {
    match lang {
        Lang::En => format!("[Drops] Auto-claimed: {benefit} ({game})"),
        Lang::Fr => format!("[Drops] Réclamé automatiquement : {benefit} ({game})"),
    }
}

pub fn log_drop_claim_failed(lang: Lang, benefit: &str, err: &str) -> String {
    match lang {
        Lang::En => format!("[Drops] Failed to claim '{benefit}': {err}"),
        Lang::Fr => format!("[Drops] Échec de réclamation pour « {benefit} » : {err}"),
    }
}

pub fn log_drops_gql_error(lang: Lang, source: &str, err: &str) -> String {
    match lang {
        Lang::En => format!("[Drops] GraphQL {source} error: {err}"),
        Lang::Fr => format!("[Drops] Erreur GraphQL {source} : {err}"),
    }
}

pub fn log_drops_dashboard_debug(
    lang: Lang,
    source: &str,
    active_count: usize,
    trace: &str,
) -> String {
    match lang {
        Lang::En => format!(
            "[Drops Dashboard] {active_count} active campaign(s) fetched via {source} ({trace})"
        ),
        Lang::Fr => format!(
            "[Drops Tableau] {active_count} campagne(s) active(s) récupérée(s) via {source} ({trace})"
        ),
    }
}

pub fn log_drops_dashboard_empty_diag(lang: Lang, client_id: &str, trace: &str) -> String {
    match lang {
        Lang::En => format!(
            "[Drops Dashboard] Twitch returned 0 active campaigns (session Client-Id={client_id}). Only in-progress Inventory campaigns can be displayed — if this persists, signing in via Twitch Web auth-token cookie unlocks the full catalog. Details: {trace}"
        ),
        Lang::Fr => format!(
            "[Drops Tableau] Twitch a renvoyé 0 campagne active (Client-Id session={client_id}). Seules les campagnes déjà commencées dans l'inventaire peuvent s'afficher — si cela persiste, une connexion via le cookie Web auth-token débloque tout le catalogue. Détails : {trace}"
        ),
    }
}

pub fn log_drops_public_catalog_fallback(
    lang: Lang,
    active_count: usize,
    from_cache: bool,
) -> String {
    match (lang, from_cache) {
        (Lang::En, false) => format!(
            "[Drops Catalog] {active_count} active Twitch campaign(s) loaded via public catalog fallback (Twitch restricts ViewerDropsDashboard on this Client-Id; Inventory & claims stay 100% direct to Twitch)."
        ),
        (Lang::En, true) => format!(
            "[Drops Catalog] {active_count} active Twitch campaign(s) reused from public catalog cache."
        ),
        (Lang::Fr, false) => format!(
            "[Drops Catalogue] {active_count} campagne(s) Twitch active(s) chargée(s) via le catalogue public (Twitch restreint ViewerDropsDashboard sur ce Client-Id ; l'inventaire et les réclamations restent 100 % directs sur Twitch)."
        ),
        (Lang::Fr, true) => format!(
            "[Drops Catalogue] {active_count} campagne(s) Twitch active(s) réutilisée(s) depuis le cache du catalogue public."
        ),
    }
}

pub fn log_drops_public_catalog_rate_limited(
    lang: Lang,
    wait_secs: u64,
    has_api_key: bool,
) -> String {
    match (lang, has_api_key) {
        (Lang::En, false) => format!(
            "[Drops Catalog] Public catalog rate-limited (HTTP 429 — 1 req/5 min per IP). Next retry in {wait_secs}s. Tip: add a free dropsalerts.com API key in Settings -> 2-Tier Architecture to lift shared VPS IP limits."
        ),
        (Lang::En, true) => format!(
            "[Drops Catalog] Public catalog rate-limited (HTTP 429). Next retry automatically in {wait_secs}s."
        ),
        (Lang::Fr, false) => format!(
            "[Drops Catalogue] Catalogue public limité (HTTP 429 — 1 req/5 min par IP). Prochaine tentative dans {wait_secs} s. Astuce : ajoutez une clé API gratuite dropsalerts.com dans Paramètres → Architecture à 2 niveaux pour lever la limite sur IP VPS partagée."
        ),
        (Lang::Fr, true) => format!(
            "[Drops Catalogue] Catalogue public limité (HTTP 429). Prochaine tentative automatique dans {wait_secs} s."
        ),
    }
}

pub fn log_drops_public_catalog_error(lang: Lang, err: &str) -> String {
    match lang {
        Lang::En => format!("[Drops Catalog] Public catalog fallback unavailable: {err}"),
        Lang::Fr => format!("[Drops Catalogue] Catalogue public indisponible : {err}"),
    }
}

pub fn log_drop_progress_unknown_reload(lang: Lang, drop_id: &str, current: u32, required: u32) -> String {
    match lang {
        Lang::En => format!(
            "[Drops] Real-time progress received for new drop ({drop_id}: {current}/{required} min) — reloading Drops inventory."
        ),
        Lang::Fr => format!(
            "[Drops] Progression temps réel reçue pour un nouveau drop ({drop_id} : {current}/{required} min) — rechargement de l'inventaire Drops."
        ),
    }
}

pub fn log_raid_joined(lang: Lang, source: &str, target: &str) -> String {
    match lang {
        Lang::En => format!("[Raid] Joined raid from {source} to {target}."),
        Lang::Fr => format!("[Raid] Rejoint le raid de {source} vers {target}."),
    }
}

pub fn log_raid_failed(lang: Lang, source: &str, target: &str, err: &str) -> String {
    match lang {
        Lang::En => format!("[Raid] Failed to join raid from {source} to {target}: {err}"),
        Lang::Fr => format!("[Raid] Échec de participation au raid de {source} vers {target} : {err}"),
    }
}

pub fn log_moment_claimed(lang: Lang, login: &str) -> String {
    match lang {
        Lang::En => format!("Moment auto-claimed on {login}."),
        Lang::Fr => format!("Moment réclamé automatiquement sur {login}."),
    }
}

pub fn log_watch_streak_started(lang: Lang, minutes: u32, login: &str) -> String {
    match lang {
        Lang::En => format!("[Watch Streak] Temporarily lent 1 slot ({minutes} min) to {login}."),
        Lang::Fr => format!("[Watch Streak] Prêt temporaire d'un slot ({minutes} min) pour {login}."),
    }
}

pub fn log_watch_streak_completed(lang: Lang, minutes: u32, login: &str) -> String {
    match lang {
        Lang::En => format!("[Watch Streak] Streak validated ({minutes} min) on {login} — returning slot."),
        Lang::Fr => format!("[Watch Streak] Série validée ({minutes} min) sur {login} — restitution du slot."),
    }
}

pub fn log_watch_goal_reached(lang: Lang, target_min: u32, login: &str, action: WatchGoalAction) -> String {
    match (lang, action) {
        (Lang::En, WatchGoalAction::NotifyAndSwitch) => {
            format!("Watch goal of {target_min} min reached on {login} — automatically switching to next channel.")
        }
        (Lang::En, WatchGoalAction::NotifyOnly) => {
            format!("Watch goal of {target_min} min reached on {login}.")
        }
        (Lang::Fr, WatchGoalAction::NotifyAndSwitch) => {
            format!("Objectif de {target_min} min atteint sur {login} — bascule automatique vers la chaîne suivante.")
        }
        (Lang::Fr, WatchGoalAction::NotifyOnly) => {
            format!("Objectif de {target_min} min atteint sur {login}.")
        }
    }
}

pub fn log_irc_authenticated(lang: Lang, user: &str) -> String {
    match lang {
        Lang::En => format!("[IRC] Connected as {user}"),
        Lang::Fr => format!("[IRC] Connecté en tant que {user}"),
    }
}

pub fn log_irc_joined_channel(lang: Lang, channel: &str) -> String {
    match lang {
        Lang::En => format!("[IRC] Joined channel: #{channel} (uptime & chat active)"),
        Lang::Fr => format!("[IRC] Salon rejoint : #{channel} (uptime & chat actifs)"),
    }
}

pub fn log_irc_auth_failed(lang: Lang, reason: &str) -> String {
    match lang {
        Lang::En => format!("[IRC] Authentication failed: {reason}"),
        Lang::Fr => format!("[IRC] Échec d'authentification IRC : {reason}"),
    }
}

pub fn log_irc_disconnected(lang: Lang, reason: &str) -> String {
    match lang {
        Lang::En => format!("[IRC] Disconnected: {reason}"),
        Lang::Fr => format!("[IRC] Déconnecté : {reason}"),
    }
}

pub fn log_irc_keepalive_ok(lang: Lang, joined_count: usize, rtt_ms: u64) -> String {
    match lang {
        Lang::En => format!(
            "[IRC] Persistent connection verified (PONG {rtt_ms} ms, {joined_count} channel(s) joined)."
        ),
        Lang::Fr => format!(
            "[IRC] Connexion persistante confirmée (PONG {rtt_ms} ms, {joined_count} salon(s) actifs)."
        ),
    }
}

pub fn log_irc_server_parted(lang: Lang, channel: &str) -> String {
    match lang {
        Lang::En => format!(
            "[IRC] Twitch removed our session from #{channel} (PART) — automatically rejoining..."
        ),
        Lang::Fr => format!(
            "[IRC] Twitch a retiré la session du salon #{channel} (PART) — reconnexion automatique..."
        ),
    }
}

pub fn log_irc_chatters_verified(lang: Lang, channel: &str, total_chatters: usize) -> String {
    match lang {
        Lang::En => format!(
            "[IRC] Presence confirmed in Twitch official chatters list on #{channel} ({total_chatters} chatters)."
        ),
        Lang::Fr => format!(
            "[IRC] Présence confirmée dans la liste officielle des chatters Twitch sur #{channel} ({total_chatters} chatteurs)."
        ),
    }
}

pub fn log_irc_chatters_missing_rejoin(lang: Lang, channel: &str, total_chatters: usize) -> String {
    match lang {
        Lang::En => format!(
            "[IRC] Account missing from Twitch chatters list on #{channel} ({total_chatters} chatters) — forcing clean PART+JOIN refresh."
        ),
        Lang::Fr => format!(
            "[IRC] Compte absent de la liste officielle des chatters Twitch sur #{channel} ({total_chatters} chatteurs) — relance propre PART+JOIN."
        ),
    }
}

pub fn log_giveaway_missing_scope(lang: Lang, cmd: &str, channel: &str) -> String {
    match lang {
        Lang::En => format!("Auto-send unavailable for {cmd} on {channel}: OAuth token lacks chat:edit permission."),
        Lang::Fr => format!("Auto-envoi impossible pour {cmd} sur {channel} : le token OAuth n'a pas la permission chat:edit."),
    }
}

pub fn log_giveaway_detected_auto(lang: Lang, channel: &str, cmd: &str, users: usize, delay_secs: f64) -> String {
    match lang {
        Lang::En => format!("Giveaway detected on {channel}: {cmd} ({users} unique users) — auto-sending in {delay_secs:.1}s."),
        Lang::Fr => format!("Giveaway détecté sur {channel} : {cmd} ({users} utilisateurs uniques) — envoi auto dans {delay_secs:.1}s."),
    }
}

pub fn log_giveaway_detected_manual(lang: Lang, channel: &str, cmd: &str, users: usize) -> String {
    match lang {
        Lang::En => format!("Giveaway detected on {channel}: {cmd} ({users} unique users) — manual entry."),
        Lang::Fr => format!("Giveaway détecté sur {channel} : {cmd} ({users} utilisateurs uniques) — participation manuelle."),
    }
}

pub fn log_giveaway_privmsg_sent(lang: Lang, cmd: &str, channel: &str) -> String {
    match lang {
        Lang::En => format!("Command '{cmd}' sent in chat #{channel}."),
        Lang::Fr => format!("Commande '{cmd}' envoyée dans le chat #{channel}."),
    }
}

pub fn log_giveaway_sim_entry(lang: Lang, channel: &str, cmd: &str, users: usize) -> String {
    match lang {
        Lang::En => format!("[Simulation] Giveaway detected on {channel}: {cmd} ({users} unique users) — no real message sent."),
        Lang::Fr => format!("[Simulation] Giveaway détecté sur {channel} : {cmd} ({users} utilisateurs uniques) — aucun message réel envoyé."),
    }
}

pub fn log_test_toast(lang: Lang, channel: &str, cmd: &str, users: usize) -> String {
    match lang {
        Lang::En => format!("Test notification sent: {cmd} on {channel} ({users} users)"),
        Lang::Fr => format!("Notification test envoyée : {cmd} sur {channel} ({users} utilisateurs)"),
    }
}

pub fn sim_no_trigger(lang: Lang, cmd: &str, prefix: &str) -> String {
    match lang {
        Lang::En => format!("No detection triggered for '{cmd}' (check prefix '{prefix}' or blacklist)."),
        Lang::Fr => format!("Aucune détection déclenchée pour '{cmd}' (vérifie le préfixe '{prefix}' ou la blacklist)."),
    }
}

pub fn sim_triggered_ok(lang: Lang, cmd: &str, users: usize, channel: &str) -> String {
    match lang {
        Lang::En => format!("Simulation triggered: {cmd} ({users} unique users) on {channel} — Windows notification sent."),
        Lang::Fr => format!("Détection simulée réussie : {cmd} ({users} utilisateurs uniques) sur {channel} — Notification Windows envoyée."),
    }
}

pub fn log_debug_mode_toggled(lang: Lang, enabled: bool) -> String {
    match (lang, enabled) {
        (Lang::En, true) => "[System] Debug Mode enabled — detailed technical logs (Spade, HLS, Hermes, Auth, IRC) are now active.".to_string(),
        (Lang::En, false) => "[System] Debug Mode disabled — Activity Log returned to normal mode.".to_string(),
        (Lang::Fr, true) => "[Système] Mode débogage activé — les logs techniques détaillés (Spade, HLS, Hermes, Auth, IRC) sont désormais actifs.".to_string(),
        (Lang::Fr, false) => "[Système] Mode débogage désactivé — le journal d'activité est revenu en mode normal.".to_string(),
    }
}

pub fn log_auto_farm_started(lang: Lang, channel: &str, campaign: &str) -> String {
    match lang {
        Lang::En => format!("[Drops Auto-Farm] Started farming {channel} for \"{campaign}\"."),
        Lang::Fr => format!("[Drops Auto-Farm] Farm démarré sur {channel} pour « {campaign} »."),
    }
}

pub fn log_auto_farm_switched(
    lang: Lang,
    old_channel: &str,
    new_channel: &str,
    campaign: &str,
) -> String {
    match lang {
        Lang::En => format!(
            "[Drops Auto-Farm] {old_channel} went offline — auto-switched to {new_channel} for \"{campaign}\"."
        ),
        Lang::Fr => format!(
            "[Drops Auto-Farm] {old_channel} hors ligne — bascule automatique vers {new_channel} pour « {campaign} »."
        ),
    }
}

pub fn log_auto_farm_waiting(lang: Lang, campaign: &str, prev_channel: Option<&str>) -> String {
    match (lang, prev_channel) {
        (Lang::En, Some(prev)) => format!(
            "[Drops Auto-Farm] {prev} went offline and no other eligible channel is live for \"{campaign}\" — waiting for a live stream (retrying every 60s)."
        ),
        (Lang::En, None) => format!(
            "[Drops Auto-Farm] No eligible channel is currently live for \"{campaign}\" — waiting for a live stream (retrying every 60s)."
        ),
        (Lang::Fr, Some(prev)) => format!(
            "[Drops Auto-Farm] {prev} hors ligne et aucune autre chaîne compatible en direct pour « {campaign} » — en attente d'un live (nouvel essai toutes les 60 s)."
        ),
        (Lang::Fr, None) => format!(
            "[Drops Auto-Farm] Aucune chaîne compatible en ligne pour « {campaign} » — en attente d'un live (nouvel essai toutes les 60 s)."
        ),
    }
}

pub fn log_auto_farm_completed(lang: Lang, campaign: &str) -> String {
    match lang {
        Lang::En => format!(
            "[Drops Auto-Farm] All Drops for \"{campaign}\" are claimed (100%) — auto-farm stopped automatically."
        ),
        Lang::Fr => format!(
            "[Drops Auto-Farm] Tous les Drops de « {campaign} » sont réclamés (100 %) — arrêt automatique."
        ),
    }
}

pub fn log_auto_farm_stopped(lang: Lang, campaign: &str) -> String {
    match lang {
        Lang::En => format!("[Drops Auto-Farm] Stopped farming \"{campaign}\"."),
        Lang::Fr => format!("[Drops Auto-Farm] Farm arrêté pour « {campaign} »."),
    }
}

pub fn err_campaign_not_found(lang: Lang) -> String {
    match lang {
        Lang::En => "Drop campaign not found. Click Refresh Drops first.".to_string(),
        Lang::Fr => "Campagne de Drops introuvable. Clique d'abord sur Actualiser les Drops.".to_string(),
    }
}

pub fn err_campaign_not_farmable(
    lang: Lang,
    campaign_type: crate::twitch::gql::DropCampaignType,
    required_subs: Option<u32>,
) -> String {
    use crate::twitch::gql::DropCampaignType;
    match (lang, campaign_type, required_subs) {
        (Lang::En, DropCampaignType::SubGift, Some(n)) if n > 0 => format!(
            "This campaign cannot be auto-farmed: it requires gifting or purchasing {n} subscription(s)."
        ),
        (Lang::En, DropCampaignType::SubGift, _) => {
            "This campaign cannot be auto-farmed: it requires a paid subscription or gift sub.".to_string()
        }
        (Lang::En, _, _) => {
            "This campaign cannot be auto-farmed: it has no watch-time Drop tiers.".to_string()
        }
        (Lang::Fr, DropCampaignType::SubGift, Some(n)) if n > 0 => format!(
            "Cette campagne n'est pas farmable automatiquement : elle nécessite d'offrir ou d'acheter {n} abonnement(s)."
        ),
        (Lang::Fr, DropCampaignType::SubGift, _) => {
            "Cette campagne n'est pas farmable automatiquement : elle nécessite un abonnement ou un sub offert.".to_string()
        }
        (Lang::Fr, _, _) => {
            "Cette campagne n'est pas farmable automatiquement : elle ne comporte aucun palier de temps de visionnage.".to_string()
        }
    }
}

pub fn err_campaign_already_completed(lang: Lang) -> String {
    match lang {
        Lang::En => "This Drop campaign is already 100% claimed on your Twitch account.".to_string(),
        Lang::Fr => "Cette campagne de Drops est déjà réclamée à 100 % sur ton compte Twitch.".to_string(),
    }
}

// ---------- IRC NOTICE descriptions ----------

pub fn describe_irc_notice(lang: Lang, msg_id: Option<&str>, fallback_msg: &str) -> String {
    match (lang, msg_id) {
        (Lang::En, Some("msg_followers_only")) => "Send blocked: chat is in followers-only mode.".to_string(),
        (Lang::En, Some("msg_subsonly")) => "Send blocked: chat is in subscribers-only mode.".to_string(),
        (Lang::En, Some("msg_slowmode")) => "Send blocked: slow mode is active.".to_string(),
        (Lang::En, Some("msg_banned")) => "Send blocked: account is banned on this channel.".to_string(),
        (Lang::En, Some("msg_timedout")) => "Send blocked: account is temporarily timed out.".to_string(),
        (Lang::En, Some("msg_ratelimit")) => "Send blocked: IRC rate limit reached.".to_string(),
        (Lang::En, Some("msg_verified_email")) => "Send blocked: verified email required on this channel.".to_string(),
        (Lang::En, Some("msg_requires_verified_phone_number")) => "Send blocked: verified phone number required on this channel.".to_string(),
        (Lang::En, Some("msg_duplicate")) => "Send skipped: identical message already sent recently.".to_string(),
        (Lang::En, Some(other)) => format!("IRC NOTICE ({other}): {fallback_msg}"),
        (Lang::En, None) => format!("IRC NOTICE: {fallback_msg}"),

        (Lang::Fr, Some("msg_followers_only")) => "Envoi bloqué : chat réservé aux followers (followers-only).".to_string(),
        (Lang::Fr, Some("msg_subsonly")) => "Envoi bloqué : chat réservé aux abonnés (subs-only).".to_string(),
        (Lang::Fr, Some("msg_slowmode")) => "Envoi bloqué : mode lent actif (slow mode).".to_string(),
        (Lang::Fr, Some("msg_banned")) => "Envoi bloqué : compte banni sur cette chaîne.".to_string(),
        (Lang::Fr, Some("msg_timedout")) => "Envoi bloqué : compte temporairement exclu (timeout).".to_string(),
        (Lang::Fr, Some("msg_ratelimit")) => "Envoi bloqué : limite de débit IRC atteinte (rate limit).".to_string(),
        (Lang::Fr, Some("msg_verified_email")) => "Envoi bloqué : adresse e-mail vérifiée requise sur cette chaîne.".to_string(),
        (Lang::Fr, Some("msg_requires_verified_phone_number")) => "Envoi bloqué : numéro de téléphone vérifié requis sur cette chaîne.".to_string(),
        (Lang::Fr, Some("msg_duplicate")) => "Envoi ignoré : message identique déjà envoyé récemment.".to_string(),
        (Lang::Fr, Some(other)) => format!("NOTICE IRC ({other}) : {fallback_msg}"),
        (Lang::Fr, None) => format!("NOTICE IRC : {fallback_msg}"),
    }
}

// ---------- User-facing IPC error messages ----------

pub fn err_not_signed_in(lang: Lang) -> String {
    match lang {
        Lang::En => "Sign in to your Twitch account first.".to_string(),
        Lang::Fr => "Connecte-toi d'abord à ton compte Twitch.".to_string(),
    }
}

pub fn err_empty_channel_login(lang: Lang) -> String {
    match lang {
        Lang::En => "Twitch username cannot be empty.".to_string(),
        Lang::Fr => "Le pseudo Twitch ne peut pas être vide.".to_string(),
    }
}

pub fn err_channel_already_exists(lang: Lang, login: &str) -> String {
    match lang {
        Lang::En => format!("Channel '{login}' is already in your list."),
        Lang::Fr => format!("La chaîne '{login}' est déjà dans ta liste."),
    }
}

pub fn err_channel_not_found(lang: Lang) -> String {
    match lang {
        Lang::En => "Channel not found.".to_string(),
        Lang::Fr => "Chaîne introuvable.".to_string(),
    }
}

pub fn err_invalid_channel_name(lang: Lang) -> String {
    match lang {
        Lang::En => "Invalid channel name.".to_string(),
        Lang::Fr => "Nom de chaîne invalide.".to_string(),
    }
}

pub fn err_token_too_short(lang: Lang) -> String {
    match lang {
        Lang::En => "The provided OAuth token or auth-token cookie is too short or empty.".to_string(),
        Lang::Fr => "Le token ou cookie auth-token fourni semble trop court ou vide.".to_string(),
    }
}

pub fn err_token_invalid(lang: Lang) -> String {
    match lang {
        Lang::En => "Invalid or expired OAuth token / auth-token cookie.".to_string(),
        Lang::Fr => "Token ou cookie auth-token invalide ou expiré.".to_string(),
    }
}

// ---------- Giveaways Radar (Toasts, Logs & Errors) ----------

pub fn radar_confidence_label(lang: Lang, confidence: GiveawayConfidence) -> &'static str {
    match (lang, confidence) {
        (Lang::En, GiveawayConfidence::Command) => "!cmd",
        (Lang::En, GiveawayConfidence::ModBoost) => "Mod/Bot Announcement",
        (Lang::En, GiveawayConfidence::PriorityKeyword) => "Priority Keyword",
        (Lang::En, GiveawayConfidence::PlainWord) => "Word",
        (Lang::Fr, GiveawayConfidence::Command) => "!cmd",
        (Lang::Fr, GiveawayConfidence::ModBoost) => "Annonce Mod/Bot",
        (Lang::Fr, GiveawayConfidence::PriorityKeyword) => "Mot-clé",
        (Lang::Fr, GiveawayConfidence::PlainWord) => "Mot",
    }
}

pub fn toast_radar_title(lang: Lang, channel_login: &str, command: &str) -> String {
    match lang {
        Lang::En => format!("Radar Giveaway on {channel_login} — {command}"),
        Lang::Fr => format!("Radar Giveaway sur {channel_login} — {command}"),
    }
}

pub fn toast_radar_body(
    lang: Lang,
    unique_users: usize,
    source_label: &str,
    confidence: GiveawayConfidence,
) -> String {
    let badge = radar_confidence_label(lang, confidence);
    match lang {
        Lang::En => format!(
            "Radar · {source_label} • {unique_users} unique users ({badge}) — Click to open channel"
        ),
        Lang::Fr => format!(
            "Radar · {source_label} • {unique_users} utilisateurs uniques ({badge}) — Cliquer pour ouvrir la chaîne"
        ),
    }
}

pub fn log_radar_toggled(lang: Lang, enabled: bool) -> String {
    match (lang, enabled) {
        (Lang::En, true) => "[Radar] Giveaways Radar enabled (anonymous IRC pool starting).".to_string(),
        (Lang::En, false) => "[Radar] Giveaways Radar paused (anonymous IRC sockets closed).".to_string(),
        (Lang::Fr, true) => "[Radar] Radar Giveaways activé (démarrage du pool IRC anonyme).".to_string(),
        (Lang::Fr, false) => "[Radar] Radar Giveaways mis en pause (sockets IRC anonymes fermés).".to_string(),
    }
}

pub fn log_radar_imported(
    lang: Lang,
    added: usize,
    tagged: usize,
    skipped: usize,
    tag: Option<&str>,
) -> String {
    match (lang, tag) {
        (Lang::En, Some(t)) => format!(
            "[Radar] Import [{t}]: {added} added, {tagged} tagged, {skipped} skipped."
        ),
        (Lang::En, None) => format!(
            "[Radar] Import: {added} added, {tagged} updated, {skipped} skipped."
        ),
        (Lang::Fr, Some(t)) => format!(
            "[Radar] Import [{t}] : {added} ajoutée(s), {tagged} taguée(s), {skipped} ignorée(s)."
        ),
        (Lang::Fr, None) => format!(
            "[Radar] Import : {added} ajoutée(s), {tagged} mise(s) à jour, {skipped} ignorée(s)."
        ),
    }
}

pub fn log_radar_alert(
    lang: Lang,
    channel: &str,
    command: &str,
    unique_users: usize,
    source_label: &str,
    confidence: GiveawayConfidence,
) -> String {
    let badge = radar_confidence_label(lang, confidence);
    match lang {
        Lang::En => format!(
            "[Radar · {source_label}] {command} detected on {channel} ({unique_users} unique users · {badge})."
        ),
        Lang::Fr => format!(
            "[Radar · {source_label}] {command} détecté sur {channel} ({unique_users} utilisateurs uniques · {badge})."
        ),
    }
}

pub fn log_radar_word_ignored(lang: Lang, word: &str) -> String {
    match lang {
        Lang::En => format!("[Radar] Ignored word '{word}' (added to exclusions)."),
        Lang::Fr => format!("[Radar] Mot '{word}' ignoré (ajouté aux exclusions)."),
    }
}

pub fn err_radar_file_read(lang: Lang) -> String {
    match lang {
        Lang::En => "Unable to read text file".to_string(),
        Lang::Fr => "Impossible de lire le fichier texte".to_string(),
    }
}

pub fn err_radar_empty_category(lang: Lang) -> String {
    match lang {
        Lang::En => "Category name cannot be empty.".to_string(),
        Lang::Fr => "Le nom de la catégorie ne peut pas être vide.".to_string(),
    }
}

// ---------- In-App Updater (Logs, Toasts & Errors) ----------

pub fn toast_update_title(lang: Lang, latest_version: &str, mandatory: bool) -> String {
    match (lang, mandatory) {
        (Lang::En, true) => format!("TwitchViewer v{latest_version} — Required update"),
        (Lang::En, false) => format!("TwitchViewer v{latest_version} available"),
        (Lang::Fr, true) => format!("TwitchViewer v{latest_version} — Mise à jour requise"),
        (Lang::Fr, false) => format!("TwitchViewer v{latest_version} disponible"),
    }
}

pub fn toast_update_body(lang: Lang, versions_behind: usize, mandatory: bool) -> String {
    match (lang, mandatory) {
        (Lang::En, true) => format!(
            "Your app is {versions_behind} versions behind — open TwitchViewer to apply the automatic update."
        ),
        (Lang::En, false) => format!(
            "A new release is ready ({versions_behind} version(s) ahead) — click to view release notes or open TwitchViewer to update."
        ),
        (Lang::Fr, true) => format!(
            "Ton application a {versions_behind} versions de retard — ouvre TwitchViewer pour appliquer la mise à jour automatique."
        ),
        (Lang::Fr, false) => format!(
            "Une nouvelle version est disponible ({versions_behind} version(s) d'avance) — clique pour voir les notes ou ouvre TwitchViewer pour mettre à jour."
        ),
    }
}

pub fn toast_open_release(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "View release",
        Lang::Fr => "Voir la release",
    }
}

pub fn log_update_available(
    lang: Lang,
    current: &str,
    latest: &str,
    versions_behind: usize,
    mandatory: bool,
) -> String {
    match (lang, mandatory) {
        (Lang::En, true) => format!(
            "[Updater] Mandatory update required: v{current} -> v{latest} ({versions_behind} versions behind)."
        ),
        (Lang::En, false) => format!(
            "[Updater] Update available: v{current} -> v{latest} ({versions_behind} version(s) behind)."
        ),
        (Lang::Fr, true) => format!(
            "[Mise à jour] Mise à jour obligatoire requise : v{current} -> v{latest} ({versions_behind} versions de retard)."
        ),
        (Lang::Fr, false) => format!(
            "[Mise à jour] Nouvelle version disponible : v{current} -> v{latest} ({versions_behind} version(s) de retard)."
        ),
    }
}

pub fn log_update_up_to_date(lang: Lang, current: &str) -> String {
    match lang {
        Lang::En => format!("[Updater] TwitchViewer v{current} is up to date."),
        Lang::Fr => format!("[Mise à jour] TwitchViewer v{current} est à jour."),
    }
}

pub fn log_update_check_failed(lang: Lang, err: &str) -> String {
    match lang {
        Lang::En => format!("[Updater] Failed to check for updates: {err}"),
        Lang::Fr => format!("[Mise à jour] Échec de la vérification des mises à jour : {err}"),
    }
}

pub fn log_update_installing(lang: Lang, latest: &str, path: &str) -> String {
    match lang {
        Lang::En => format!("[Updater] SHA-256 verified for v{latest}. Launching {path} and restarting..."),
        Lang::Fr => format!("[Mise à jour] SHA-256 vérifié pour v{latest}. Lancement de {path} et redémarrage..."),
    }
}

pub fn err_update_file_missing(lang: Lang, path: &str) -> String {
    match lang {
        Lang::En => format!("Downloaded update binary not found on disk: {path}"),
        Lang::Fr => format!("Binaire de mise à jour introuvable sur le disque : {path}"),
    }
}

pub fn err_update_spawn_failed(lang: Lang, exit_code: i32) -> String {
    match lang {
        Lang::En => format!("Update installer process exited immediately with code {exit_code}."),
        Lang::Fr => format!("Le processus d'installation s'est arrêté immédiatement (code {exit_code})."),
    }
}

pub fn log_update_failed(lang: Lang, err: &str) -> String {
    match lang {
        Lang::En => format!("[Updater] Update failed: {err}"),
        Lang::Fr => format!("[Mise à jour] Échec de la mise à jour : {err}"),
    }
}

pub fn err_update_github_http(lang: Lang, status: u16) -> String {
    match lang {
        Lang::En => format!("GitHub Releases API returned HTTP {status}."),
        Lang::Fr => format!("L'API GitHub Releases a renvoyé HTTP {status}."),
    }
}

pub fn err_update_asset_not_found(lang: Lang, tag: &str) -> String {
    match lang {
        Lang::En => format!("No compatible Windows binary found in release {tag}."),
        Lang::Fr => format!("Aucun binaire Windows compatible trouvé dans la release {tag}."),
    }
}

pub fn err_update_none_available(lang: Lang) -> String {
    match lang {
        Lang::En => "No newer update is currently available.".to_string(),
        Lang::Fr => "Aucune mise à jour plus récente n'est disponible.".to_string(),
    }
}

pub fn err_update_missing_checksums(lang: Lang) -> String {
    match lang {
        Lang::En => "SHA256SUMS.txt is missing or unreachable for this release — update aborted for security.".to_string(),
        Lang::Fr => "Le fichier SHA256SUMS.txt est introuvable ou inaccessible pour cette release — mise à jour annulée par sécurité.".to_string(),
    }
}

pub fn err_update_hash_not_listed(lang: Lang, asset: &str) -> String {
    match lang {
        Lang::En => format!("No SHA-256 hash found in SHA256SUMS.txt for '{asset}' — update aborted."),
        Lang::Fr => format!("Aucune empreinte SHA-256 trouvée dans SHA256SUMS.txt pour « {asset} » — mise à jour annulée."),
    }
}

pub fn err_update_download_http(lang: Lang, status: u16) -> String {
    match lang {
        Lang::En => format!("Binary download failed (HTTP {status})."),
        Lang::Fr => format!("Échec du téléchargement du binaire (HTTP {status})."),
    }
}

pub fn err_update_sha_mismatch(lang: Lang, expected: &str, actual: &str) -> String {
    match lang {
        Lang::En => format!("SHA-256 verification failed! Expected {expected}, got {actual}. Downloaded file deleted."),
        Lang::Fr => format!("Échec de la vérification SHA-256 ! Attendu {expected}, obtenu {actual}. Fichier téléchargé supprimé."),
    }
}

// ---------- Discord Webhooks & Chat Mentions ----------

pub fn log_chat_mention(lang: Lang, channel: &str, sender: &str, text: &str) -> String {
    let preview: String = text.trim().chars().take(120).collect();
    match lang {
        Lang::En => format!("[Mention] {sender} mentioned you on {channel}: {preview}"),
        Lang::Fr => format!("[Mention] {sender} t'a mentionné sur {channel} : {preview}"),
    }
}

pub fn discord_source_main(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Main channel",
        Lang::Fr => "Chaîne principale",
    }
}

pub fn discord_event_label(lang: Lang, event_type: WebhookEventType) -> &'static str {
    match (lang, event_type) {
        (Lang::En, WebhookEventType::GiveawayDetected) => "Giveaway",
        (Lang::En, WebhookEventType::GiveawayJoined) => "Giveaway Entered",
        (Lang::En, WebhookEventType::GiveawayWon) => "Giveaway Won",
        (Lang::En, WebhookEventType::DropClaimed) => "Twitch Drop",
        (Lang::En, WebhookEventType::BonusChestClaimed) => "Bonus Chest",
        (Lang::En, WebhookEventType::WatchStreak) => "Watch Streak",
        (Lang::En, WebhookEventType::RaidJoined) => "Raid",
        (Lang::En, WebhookEventType::MomentClaimed) => "Moment",
        (Lang::En, WebhookEventType::ChannelOnline) => "Channel Online",
        (Lang::En, WebhookEventType::ChannelOffline) => "Channel Offline",
        (Lang::En, WebhookEventType::ChatMention) => "Chat Mention",
        (Lang::En, WebhookEventType::SystemAlert) => "System Alert",
        (Lang::Fr, WebhookEventType::GiveawayDetected) => "Giveaway",
        (Lang::Fr, WebhookEventType::GiveawayJoined) => "Giveaway participé",
        (Lang::Fr, WebhookEventType::GiveawayWon) => "Giveaway gagné",
        (Lang::Fr, WebhookEventType::DropClaimed) => "Drop Twitch",
        (Lang::Fr, WebhookEventType::BonusChestClaimed) => "Coffre bonus",
        (Lang::Fr, WebhookEventType::WatchStreak) => "Watch Streak",
        (Lang::Fr, WebhookEventType::RaidJoined) => "Raid",
        (Lang::Fr, WebhookEventType::MomentClaimed) => "Moment",
        (Lang::Fr, WebhookEventType::ChannelOnline) => "Passage en direct",
        (Lang::Fr, WebhookEventType::ChannelOffline) => "Passage hors ligne",
        (Lang::Fr, WebhookEventType::ChatMention) => "Mention chat",
        (Lang::Fr, WebhookEventType::SystemAlert) => "Alerte système",
    }
}

pub fn discord_title_giveaway(lang: Lang, channel: &str) -> String {
    match lang {
        Lang::En => format!("🎁 Giveaway detected on {channel}"),
        Lang::Fr => format!("🎁 Giveaway détecté sur {channel}"),
    }
}

pub fn discord_title_drop(lang: Lang) -> String {
    match lang {
        Lang::En => "📦 Twitch Drop auto-claimed!".to_string(),
        Lang::Fr => "📦 Drop Twitch réclamé automatiquement !".to_string(),
    }
}

pub fn discord_title_system(lang: Lang) -> String {
    match lang {
        Lang::En => "⚠️ TwitchViewer — System Alert".to_string(),
        Lang::Fr => "⚠️ TwitchViewer — Alerte système".to_string(),
    }
}

pub fn discord_title_channel_event(
    lang: Lang,
    event_type: WebhookEventType,
    channel: &str,
) -> String {
    match (lang, event_type) {
        (Lang::En, WebhookEventType::BonusChestClaimed) => format!("💰 Bonus chest claimed on {channel}"),
        (Lang::En, WebhookEventType::WatchStreak) => format!("🔥 Watch Streak validated on {channel}"),
        (Lang::En, WebhookEventType::RaidJoined) => format!("⚔️ Raid joined → {channel}"),
        (Lang::En, WebhookEventType::MomentClaimed) => format!("✨ Moment claimed on {channel}"),
        (Lang::En, WebhookEventType::ChannelOnline) => format!("🟢 {channel} is now LIVE"),
        (Lang::En, WebhookEventType::ChannelOffline) => format!("⚫ {channel} went offline"),
        (Lang::En, WebhookEventType::ChatMention) => format!("💬 You were mentioned on {channel}"),
        (Lang::Fr, WebhookEventType::BonusChestClaimed) => format!("💰 Coffre bonus réclamé sur {channel}"),
        (Lang::Fr, WebhookEventType::WatchStreak) => format!("🔥 Watch Streak validée sur {channel}"),
        (Lang::Fr, WebhookEventType::RaidJoined) => format!("⚔️ Raid suivi → {channel}"),
        (Lang::Fr, WebhookEventType::MomentClaimed) => format!("✨ Moment réclamé sur {channel}"),
        (Lang::Fr, WebhookEventType::ChannelOnline) => format!("🟢 {channel} est maintenant EN DIRECT"),
        (Lang::Fr, WebhookEventType::ChannelOffline) => format!("⚫ {channel} est passé hors ligne"),
        (Lang::Fr, WebhookEventType::ChatMention) => format!("💬 Tu as été mentionné sur {channel}"),
        (_, other) => format!("{} — {channel}", discord_event_label(lang, other)),
    }
}

pub fn discord_field_command(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Command / Keyword",
        Lang::Fr => "Commande / Mot-clé",
    }
}

pub fn discord_field_confidence(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Confidence",
        Lang::Fr => "Confiance",
    }
}

pub fn discord_field_users(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Unique Users",
        Lang::Fr => "Utilisateurs uniques",
    }
}

pub fn discord_field_source(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Source",
        Lang::Fr => "Source",
    }
}

pub fn discord_field_when(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Time",
        Lang::Fr => "Heure",
    }
}

pub fn discord_field_stream_title(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Stream Title",
        Lang::Fr => "Titre du stream",
    }
}

pub fn discord_field_reward(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Reward",
        Lang::Fr => "Récompense",
    }
}

pub fn discord_field_reward_type(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Type",
        Lang::Fr => "Type",
    }
}

pub fn discord_field_gain(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Gain",
        Lang::Fr => "Gain",
    }
}

pub fn discord_field_balance(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Current Balance",
        Lang::Fr => "Solde actuel",
    }
}

pub fn discord_field_raid_route(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Raid",
        Lang::Fr => "Raid",
    }
}

pub fn discord_field_game(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Category",
        Lang::Fr => "Catégorie",
    }
}

pub fn discord_field_viewers(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Viewers",
        Lang::Fr => "Viewers",
    }
}

pub fn discord_field_sender(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Author",
        Lang::Fr => "Auteur",
    }
}

pub fn discord_field_message(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Message",
        Lang::Fr => "Message",
    }
}

pub fn discord_test_title(lang: Lang, name: &str) -> String {
    match lang {
        Lang::En => format!("✅ TwitchViewer Webhook Test — {name}"),
        Lang::Fr => format!("✅ Test Webhook TwitchViewer — {name}"),
    }
}

pub fn discord_test_desc(lang: Lang, event_count: usize) -> String {
    match lang {
        Lang::En => format!(
            "Connection successful! This webhook is configured with {event_count} subscribed event(s)."
        ),
        Lang::Fr => format!(
            "Connexion réussie ! Ce webhook est configuré avec {event_count} événement(s) abonné(s)."
        ),
    }
}

pub fn discord_test_ok(lang: Lang, status: u16) -> String {
    match lang {
        Lang::En => format!("Test sent successfully (HTTP {status} OK)."),
        Lang::Fr => format!("Test envoyé avec succès (HTTP {status} OK)."),
    }
}

pub fn err_discord_empty_name(lang: Lang) -> String {
    match lang {
        Lang::En => "Webhook name cannot be empty.".to_string(),
        Lang::Fr => "Le nom du webhook ne peut pas être vide.".to_string(),
    }
}

pub fn err_discord_invalid_url(lang: Lang) -> String {
    match lang {
        Lang::En => "Invalid Discord webhook URL (expected https://discord.com/api/webhooks/...).".to_string(),
        Lang::Fr => "URL de webhook Discord invalide (format attendu : https://discord.com/api/webhooks/...).".to_string(),
    }
}

// ---------- External Mobile Push Notifications (ntfy & Discord) ----------

pub fn push_giveaway_detected_title(lang: Lang, channel: &str) -> String {
    match lang {
        Lang::En => format!("Giveaway detected on {channel}"),
        Lang::Fr => format!("Giveaway détecté sur {channel}"),
    }
}

pub fn push_giveaway_detected_body(
    lang: Lang,
    channel: &str,
    command: &str,
    unique_users: usize,
) -> String {
    match lang {
        Lang::En => format!("{command} detected on {channel} ({unique_users} unique users)."),
        Lang::Fr => format!("{command} détecté sur {channel} ({unique_users} utilisateurs uniques)."),
    }
}

pub fn push_giveaway_joined_title(lang: Lang, channel: &str) -> String {
    match lang {
        Lang::En => format!("Giveaway entered on {channel}"),
        Lang::Fr => format!("Participation giveaway sur {channel}"),
    }
}

pub fn push_giveaway_joined_body(lang: Lang, channel: &str, command: &str) -> String {
    match lang {
        Lang::En => format!("Sent \"{command}\" in #{channel} chat."),
        Lang::Fr => format!("Commande « {command} » envoyée dans le chat #{channel}."),
    }
}

pub fn push_giveaway_won_title(lang: Lang, channel: &str) -> String {
    match lang {
        Lang::En => format!("Giveaway win detected on {channel}!"),
        Lang::Fr => format!("Gain de giveaway détecté sur {channel} !"),
    }
}

pub fn push_giveaway_won_body(lang: Lang, channel: &str, sender: &str, message: &str) -> String {
    match lang {
        Lang::En => format!("#{channel} — {sender}: {message}"),
        Lang::Fr => format!("#{channel} — {sender} : {message}"),
    }
}

pub fn push_drop_claimed_title(lang: Lang, game_name: &str) -> String {
    match lang {
        Lang::En => format!("Twitch Drop claimed — {game_name}"),
        Lang::Fr => format!("Twitch Drop réclamé — {game_name}"),
    }
}

pub fn push_drop_claimed_body(lang: Lang, benefit_name: &str, game_name: &str) -> String {
    match lang {
        Lang::En => format!("Reward claimed: {benefit_name} ({game_name})."),
        Lang::Fr => format!("Récompense réclamée : {benefit_name} ({game_name})."),
    }
}

pub fn push_test_title(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "TwitchViewer — Test Notification",
        Lang::Fr => "TwitchViewer — Notification test",
    }
}

pub fn push_test_body(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Push notifications are active! You will receive live Giveaway and Drop alerts here.",
        Lang::Fr => "Les notifications push sont actives ! Tu recevras ici tes alertes Giveaways et Drops en temps réel.",
    }
}

pub fn err_push_none_enabled(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Enable ntfy push notifications first before sending a test notification.",
        Lang::Fr => "Active d'abord les notifications push ntfy avant d'envoyer une notification test.",
    }
}

pub fn push_test_success(lang: Lang, targets: &str) -> String {
    match lang {
        Lang::En => format!("Test notification sent via {targets}."),
        Lang::Fr => format!("Notification test envoyée via {targets}."),
    }
}

// ---------- Built-in Web UI Server Logs ----------

pub fn log_web_ui_started(lang: Lang, url: &str) -> String {
    match lang {
        Lang::En => format!("[Web UI] Remote dashboard listening on {url} (password-protected)."),
        Lang::Fr => format!("[Web UI] Interface distante active sur {url} (protégée par mot de passe)."),
    }
}

pub fn log_web_ui_stopped(lang: Lang) -> String {
    match lang {
        Lang::En => "[Web UI] Remote dashboard stopped (port closed).".to_string(),
        Lang::Fr => "[Web UI] Interface distante arrêtée (port fermé).".to_string(),
    }
}

pub fn log_web_ui_bind_error(lang: Lang, addr: &str, err: &str) -> String {
    match lang {
        Lang::En => format!("[Web UI] Failed to bind {addr}: {err}"),
        Lang::Fr => format!("[Web UI] Impossible d'ouvrir le port {addr} : {err}"),
    }
}

// ---------- CLI & Headless Server Mode ----------

pub fn cli_help_text(lang: Lang, version: &str) -> String {
    match lang {
        Lang::En => format!(
            "TwitchViewer v{version} — Lightweight Twitch Drops, Channel Points & Giveaways Engine\n\
             \n\
             USAGE:\n\
               twitch-viewer [OPTIONS]\n\
             \n\
             OPTIONS:\n\
               -h, --help                 Print this help message and exit (no display/GTK required)\n\
               -V, --version              Print version and exit\n\
               --headless                 Run pure Tokio engine without GUI, GTK, X11, or System Tray\n\
               --web-ui                   Enable built-in mobile-friendly HTTP Web Dashboard\n\
               --web-host <IP>            Bind address for Web UI (alias: --web-bind, default: 127.0.0.1)\n\
               --web-bind <IP>            Alias for --web-host\n\
               --web-port <PORT>          HTTP port for Web UI (default: 8787)\n\
               --web-password <PASS>      Set custom Web UI password on launch (env: TWITCHVIEWER_WEB_PASSWORD)\n\
               --set-web-password <PASS>  Save a custom Web UI password to config.json and exit\n\
               --autostart                Start minimized directly in System Tray (desktop mode)\n\
             \n\
             EXAMPLES:\n\
               twitch-viewer --set-web-password \"MySecretPass123\"\n\
               twitch-viewer --headless --web-ui --web-host 0.0.0.0 --web-port 8787\n\
               TWITCHVIEWER_WEB_PASSWORD=\"MySecretPass123\" twitch-viewer --headless --web-ui --web-host 0.0.0.0\n"
        ),
        Lang::Fr => format!(
            "TwitchViewer v{version} — Moteur léger Twitch Drops, Points de chaîne & Giveaways\n\
             \n\
             UTILISATION :\n\
               twitch-viewer [OPTIONS]\n\
             \n\
             OPTIONS :\n\
               -h, --help                 Afficher cette aide et quitter (sans écran ni GTK)\n\
               -V, --version              Afficher la version et quitter\n\
               --headless                 Lancer le moteur pur Tokio sans GUI, GTK, X11 ni System Tray\n\
               --web-ui                   Activer l'interface Web mobile intégrée\n\
               --web-host <IP>            Adresse d'écoute de l'interface Web (alias : --web-bind, défaut : 127.0.0.1)\n\
               --web-bind <IP>            Alias de --web-host\n\
               --web-port <PORT>          Port HTTP de l'interface Web (défaut : 8787)\n\
               --web-password <MDP>       Définir un mot de passe Web UI au lancement (env : TWITCHVIEWER_WEB_PASSWORD)\n\
               --set-web-password <MDP>   Enregistrer un nouveau mot de passe Web UI dans config.json et quitter\n\
               --autostart                Démarrer minimisé dans le System Tray (mode bureau)\n\
             \n\
             EXEMPLES :\n\
               twitch-viewer --set-web-password \"MonSuperMdp123\"\n\
               twitch-viewer --headless --web-ui --web-host 0.0.0.0 --web-port 8787\n\
               TWITCHVIEWER_WEB_PASSWORD=\"MonSuperMdp123\" twitch-viewer --headless --web-ui --web-host 0.0.0.0\n"
        ),
    }
}

pub fn cli_web_password_updated(lang: Lang, config_path: &str) -> String {
    match lang {
        Lang::En => format!("Web UI password updated and saved to {config_path}"),
        Lang::Fr => format!("Mot de passe Web UI mis à jour et enregistré dans {config_path}"),
    }
}

pub fn err_web_password_too_short(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Password must be at least 4 characters long.",
        Lang::Fr => "Le mot de passe doit contenir au moins 4 caractères.",
    }
}

pub fn err_web_password_wrong_current(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Current password is incorrect.",
        Lang::Fr => "Le mot de passe actuel est incorrect.",
    }
}

pub fn log_web_ui_password_generated(lang: Lang, password: &str, config_path: &str) -> String {
    match lang {
        Lang::En => format!(
            "[Web UI] First-time random password generated: {password} (saved in {config_path} — you can change it via --set-web-password or inside the Web UI)"
        ),
        Lang::Fr => format!(
            "[Web UI] Mot de passe aléatoire généré au premier lancement : {password} (enregistré dans {config_path} — modifiable via --set-web-password ou depuis l'interface Web)"
        ),
    }
}

pub fn log_web_ui_password_changed(lang: Lang) -> String {
    match lang {
        Lang::En => "[Web UI] Access password updated.".to_string(),
        Lang::Fr => "[Web UI] Mot de passe d'accès mis à jour.".to_string(),
    }
}

pub fn log_headless_started(lang: Lang, data_dir: &str) -> String {
    match lang {
        Lang::En => format!("[Headless] Pure Tokio engine started (no GUI/GTK). Data dir: {data_dir}"),
        Lang::Fr => format!("[Headless] Moteur pur Tokio démarré (sans GUI/GTK). Dossier données : {data_dir}"),
    }
}

pub fn log_headless_shutdown(lang: Lang) -> String {
    match lang {
        Lang::En => "[Headless] Shutdown signal received (SIGINT/SIGTERM) — stopping cleanly.".to_string(),
        Lang::Fr => "[Headless] Signal d'arrêt reçu (SIGINT/SIGTERM) — arrêt propre en cours.".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_labels_localized_properly() {
        assert_eq!(
            tray_status_label(Lang::En, false, 2, 5),
            "2 active watching / 5 monitored chats"
        );
        assert_eq!(
            tray_status_label(Lang::En, false, 1, 1),
            "1 active watching / 1 monitored chat"
        );
        assert_eq!(tray_status_label(Lang::En, true, 0, 0), "Status: Paused");
        assert_eq!(
            tray_status_label(Lang::Fr, false, 2, 5),
            "2 visionnages actifs / 5 chats surveillés"
        );
        assert_eq!(
            tray_status_label(Lang::Fr, false, 1, 1),
            "1 visionnage actif / 1 chat surveillé"
        );
        assert_eq!(tray_status_label(Lang::Fr, true, 0, 0), "Statut : En pause");
    }

    #[test]
    fn resolve_explicit_languages() {
        assert_eq!(Lang::resolve(LanguageSetting::En), Lang::En);
        assert_eq!(Lang::resolve(LanguageSetting::Fr), Lang::Fr);
    }
}
