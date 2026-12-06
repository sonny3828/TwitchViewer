use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

use rand::Rng;

use crate::models::config::GiveawayConfig;

#[derive(Debug, Clone)]
pub struct GiveawayTrigger {
    pub channel_login: String,
    pub command: String,
    pub unique_users: usize,
}

/// Ultra-lightweight sliding-window giveaway detector.
/// Stores ZERO chat message history — only `(Instant, u64 user_hash)` tuples
/// inside active sliding windows, automatically pruned to keep RAM tiny.
#[derive(Default)]
pub struct GiveawayDetector {
    /// channel_login -> normalized_command -> VecDeque<(seen_at, user_id_hash)>
    windows: HashMap<String, HashMap<String, VecDeque<(Instant, u64)>>>,
    /// (channel_login, normalized_command) -> cooldown_expires_at
    cooldowns: HashMap<(String, String), Instant>,
    /// channel_login -> (sent_at, command) for correlating IRC NOTICE errors
    recent_auto_sends: HashMap<String, (Instant, String)>,
}

impl GiveawayDetector {
    pub fn new() -> Self {
        Self::default()
    }

    /// Processes a single incoming IRC PRIVMSG in O(window_size) time with zero history retention.
    /// Returns `Some(GiveawayTrigger)` if a command crossed the unique-user threshold and is not in cooldown.
    pub fn process_message(
        &mut self,
        channel_login: &str,
        user_id: &str,
        text: &str,
        config: &GiveawayConfig,
        now: Instant,
    ) -> Option<GiveawayTrigger> {
        if !config.enabled {
            return None;
        }

        let cmd = extract_candidate_command(
            text,
            &config.command_prefix,
            config.detect_exact_short_keywords,
        )?;

        // Check blacklist (case-insensitive)
        if is_blacklisted(&cmd, &config.blacklist) {
            return None;
        }

        let channel = channel_login.to_lowercase();
        let cooldown_key = (channel.clone(), cmd.clone());

        // Check active cooldown for (channel, command)
        if let Some(&expires_at) = self.cooldowns.get(&cooldown_key) {
            if now < expires_at {
                return None;
            } else {
                self.cooldowns.remove(&cooldown_key);
            }
        }

        let window_dur = Duration::from_secs(config.window_seconds.max(5));
        let user_hash = hash_user_id(user_id);

        let channel_map = self.windows.entry(channel.clone()).or_default();
        let entries = channel_map.entry(cmd.clone()).or_default();

        // Evict timestamps older than sliding window
        while let Some(&(ts, _)) = entries.front() {
            if now.saturating_duration_since(ts) > window_dur {
                entries.pop_front();
            } else {
                break;
            }
        }

        // Only count unique users within the sliding window
        if !entries.iter().any(|&(_, h)| h == user_hash) {
            entries.push_back((now, user_hash));
        }

        let unique_count = entries.len();
        let threshold = config.min_unique_users.max(2);

        if unique_count >= threshold {
            // Trigger ONCE: clear window and arm per-channel+command cooldown
            channel_map.remove(&cmd);
            let cooldown_dur = Duration::from_secs(config.cooldown_minutes.max(1) * 60);
            self.cooldowns.insert(cooldown_key, now + cooldown_dur);

            return Some(GiveawayTrigger {
                channel_login: channel,
                command: cmd,
                unique_users: unique_count,
            });
        }

        None
    }

    /// Records that we just sent an auto-giveaway PRIVMSG so any NOTICE within 6 seconds can be correlated.
    pub fn record_auto_send(&mut self, channel_login: &str, command: &str, now: Instant) {
        self.recent_auto_sends
            .insert(channel_login.to_lowercase(), (now, command.to_string()));
    }

    /// Checks whether a channel received an auto-send within the last 6 seconds.
    pub fn recent_send_for_channel(&self, channel_login: &str, now: Instant) -> Option<&str> {
        let (ts, cmd) = self.recent_auto_sends.get(&channel_login.to_lowercase())?;
        if now.saturating_duration_since(*ts) <= Duration::from_secs(6) {
            Some(cmd.as_str())
        } else {
            None
        }
    }

    /// Periodic cleanup to guarantee bounded RAM even across dozens of busy chats.
    pub fn prune_stale(&mut self, window_seconds: u64, now: Instant) {
        let window_dur = Duration::from_secs(window_seconds.max(5));

        self.windows.retain(|_, cmds| {
            cmds.retain(|_, deque| {
                while let Some(&(ts, _)) = deque.front() {
                    if now.saturating_duration_since(ts) > window_dur {
                        deque.pop_front();
                    } else {
                        break;
                    }
                }
                !deque.is_empty()
            });
            !cmds.is_empty()
        });

        self.cooldowns.retain(|_, &mut expires_at| now < expires_at);
        self.recent_auto_sends
            .retain(|_, (ts, _)| now.saturating_duration_since(*ts) <= Duration::from_secs(10));
    }
}

/// Computes a random human-like jitter delay in milliseconds before sending an IRC command.
pub fn compute_jitter_ms(min_ms: u64, max_ms: u64) -> u64 {
    let low = min_ms.min(max_ms);
    let high = max_ms.max(min_ms);
    if low == high {
        return low;
    }
    rand::thread_rng().gen_range(low..=high)
}

/// Normalizes a chat message into a candidate giveaway command (or None if irrelevant).
pub fn extract_candidate_command(
    raw_text: &str,
    prefix: &str,
    detect_exact_short_keywords: bool,
) -> Option<String> {
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return None;
    }

    let eff_prefix = if prefix.is_empty() { "!" } else { prefix };

    if trimmed.starts_with(eff_prefix) {
        // Take first token (e.g. "!Giveaway" or "!enter 123" -> "!enter")
        let token = trimmed.split_whitespace().next()?.to_lowercase();
        if token.len() <= eff_prefix.len() || token.len() > 32 {
            return None;
        }
        // Reject pure punctuation like "!!!" or "!?"
        let body = &token[eff_prefix.len()..];
        if !body.chars().any(|c| c.is_alphanumeric()) {
            return None;
        }
        return Some(token);
    }

    if detect_exact_short_keywords {
        // Accept short exact keywords (1-2 tokens, <= 20 chars, no URLs or @mentions)
        if trimmed.len() <= 20
            && !trimmed.contains("http")
            && !trimmed.starts_with('@')
            && trimmed.split_whitespace().count() <= 2
        {
            let normalized: String = trimmed
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();
            if normalized.len() >= 2 && normalized.chars().any(|c| c.is_alphabetic()) {
                return Some(normalized);
            }
        }
    }

    None
}

fn is_blacklisted(command: &str, blacklist: &[String]) -> bool {
    let set: HashSet<&str> = blacklist.iter().map(|s| s.trim()).collect();
    if set.contains(command) {
        return true;
    }
    blacklist
        .iter()
        .any(|entry| entry.trim().eq_ignore_ascii_case(command))
}

fn hash_user_id(user_id: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    user_id.hash(&mut hasher);
    hasher.finish()
}

/// Human-readable French translation of Twitch IRC NOTICE `msg-id` codes.
pub fn describe_irc_notice(msg_id: Option<&str>, fallback_msg: &str) -> String {
    match msg_id {
        Some("msg_followers_only") => {
            "Envoi bloqué : chat réservé aux followers (followers-only).".to_string()
        }
        Some("msg_subsonly") => {
            "Envoi bloqué : chat réservé aux abonnés (subs-only).".to_string()
        }
        Some("msg_slowmode") => {
            "Envoi bloqué : mode lent actif (slow mode).".to_string()
        }
        Some("msg_banned") => "Envoi bloqué : compte banni sur cette chaîne.".to_string(),
        Some("msg_timedout") => "Envoi bloqué : compte temporairement exclu (timeout).".to_string(),
        Some("msg_ratelimit") => {
            "Envoi bloqué : limite de débit IRC atteinte (rate limit).".to_string()
        }
        Some("msg_verified_email") => {
            "Envoi bloqué : adresse e-mail vérifiée requise sur cette chaîne.".to_string()
        }
        Some("msg_requires_verified_phone_number") => {
            "Envoi bloqué : numéro de téléphone vérifié requis sur cette chaîne.".to_string()
        }
        Some("msg_duplicate") => {
            "Envoi ignoré : message identique déjà envoyé récemment.".to_string()
        }
        Some(other) => format!("NOTICE IRC ({other}) : {fallback_msg}"),
        None => format!("NOTICE IRC : {fallback_msg}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config() -> GiveawayConfig {
        let mut cfg = GiveawayConfig::default();
        cfg.min_unique_users = 3;
        cfg.window_seconds = 30;
        cfg.cooldown_minutes = 15;
        cfg
    }

    #[test]
    fn single_user_spam_never_triggers() {
        let mut det = GiveawayDetector::new();
        let cfg = test_config();
        let t0 = Instant::now();

        for i in 0..10 {
            let res = det.process_message("streamer", "same_user", "!giveaway", &cfg, t0 + Duration::from_secs(i));
            assert!(res.is_none());
        }
    }

    #[test]
    fn triggers_once_at_unique_threshold_then_respects_cooldown() {
        let mut det = GiveawayDetector::new();
        let cfg = test_config();
        let t0 = Instant::now();

        assert!(det.process_message("streamer", "u1", "!Giveaway", &cfg, t0).is_none());
        assert!(det.process_message("streamer", "u2", "  !giveaway  ", &cfg, t0 + Duration::from_secs(2)).is_none());

        let trig = det
            .process_message("streamer", "u3", "!GIVEAWAY", &cfg, t0 + Duration::from_secs(4))
            .expect("Should trigger on 3rd unique user");
        assert_eq!(trig.command, "!giveaway");
        assert_eq!(trig.unique_users, 3);

        // Additional users during cooldown must NOT re-trigger
        for uid in ["u4", "u5", "u6", "u7"] {
            assert!(det
                .process_message("streamer", uid, "!giveaway", &cfg, t0 + Duration::from_secs(10))
                .is_none());
        }

        // After cooldown (15 min + 1s), it can trigger again
        let t_after = t0 + Duration::from_secs(15 * 60 + 5);
        assert!(det.process_message("streamer", "u10", "!giveaway", &cfg, t_after).is_none());
        assert!(det.process_message("streamer", "u11", "!giveaway", &cfg, t_after + Duration::from_secs(1)).is_none());
        assert!(det.process_message("streamer", "u12", "!giveaway", &cfg, t_after + Duration::from_secs(2)).is_some());
    }

    #[test]
    fn ignores_blacklisted_commands_and_expired_window() {
        let mut det = GiveawayDetector::new();
        let cfg = test_config();
        let t0 = Instant::now();

        for uid in ["u1", "u2", "u3", "u4"] {
            assert!(det.process_message("streamer", uid, "!drops", &cfg, t0).is_none());
        }

        // Window expiry test: 2 users at t0, 1 user at t0 + 40s (window is 30s) -> count is 1, not 3
        assert!(det.process_message("streamer", "u1", "!raffle", &cfg, t0).is_none());
        assert!(det.process_message("streamer", "u2", "!raffle", &cfg, t0 + Duration::from_secs(1)).is_none());
        assert!(det
            .process_message("streamer", "u3", "!raffle", &cfg, t0 + Duration::from_secs(40))
            .is_none());
    }

    #[test]
    fn exact_short_keyword_mode_works_when_enabled() {
        assert!(extract_candidate_command("participate", "!", false).is_none());
        assert_eq!(
            extract_candidate_command("  Participate  ", "!", true).as_deref(),
            Some("participate")
        );
        assert!(extract_candidate_command("!!!", "!", false).is_none());
    }
}
