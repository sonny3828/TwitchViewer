use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

use rand::Rng;
use serde::{Deserialize, Serialize};

use crate::models::config::GiveawayConfig;

/// Duration of the Mod/Streamer/Bot announcement boost window (3 minutes).
const MOD_CONTEXT_WINDOW_SECS: u64 = 180;

/// Announcement keywords watched in Mod/Streamer/Bot messages to open a 3-min context window.
const MOD_ANNOUNCEMENT_CUES: &[&str] = &[
    "giveaway",
    "raffle",
    "concours",
    "tirage",
    "gagner",
    "lot",
    "tapez",
    "écrivez",
    "ecrivez",
    "type",
    "enter",
    "join",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GiveawayConfidence {
    /// Level 1: prefixed command (e.g. `!giveaway`).
    Command,
    /// Level 2 plain word triggered with active Mod/Streamer/Bot announcement context.
    ModBoost,
    /// Level 2 plain word matching the user's editable priority keyword whitelist.
    PriorityKeyword,
    /// Level 2 plain word crossing the strict unboosted unique-user threshold.
    PlainWord,
}

#[derive(Debug, Clone)]
pub struct GiveawayTrigger {
    pub channel_login: String,
    pub command: String,
    pub unique_users: usize,
    pub confidence: GiveawayConfidence,
    pub is_plain_word: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Candidate {
    token: String,
    is_plain_word: bool,
}

/// Ultra-lightweight sliding-window giveaway detector (v2).
/// Stores ZERO chat message history — only `(Instant, u64 user_hash)` tuples
/// inside active sliding windows and short 3-minute mod announcement markers,
/// automatically pruned to keep RAM tiny even across 150–300 live channels.
#[derive(Default)]
pub struct GiveawayDetector {
    /// channel_login -> normalized_token -> VecDeque<(seen_at, user_id_hash)>
    windows: HashMap<String, HashMap<String, VecDeque<(Instant, u64)>>>,
    /// (channel_login, normalized_token) -> cooldown_expires_at
    cooldowns: HashMap<(String, String), Instant>,
    /// channel_login -> mod/bot announcement context expires_at (3 minutes)
    mod_context_until: HashMap<String, Instant>,
    /// channel_login -> (sent_at, command) for correlating IRC NOTICE errors
    recent_auto_sends: HashMap<String, (Instant, String)>,
}

impl GiveawayDetector {
    pub fn new() -> Self {
        Self::default()
    }

    /// Backwards-compatible wrapper for simple tests or calls without IRCv3 metadata.
    pub fn process_message(
        &mut self,
        channel_login: &str,
        user_id: &str,
        text: &str,
        config: &GiveawayConfig,
        now: Instant,
    ) -> Option<GiveawayTrigger> {
        self.process_message_v2(channel_login, user_id, text, "", false, config, now)
    }

    /// Processes a single incoming IRC PRIVMSG (v2) with IRCv3 emote filtering,
    /// Mod/Streamer/Bot 3-minute announcement context tracking, EN/FR stopwords,
    /// and priority keyword whitelist.
    #[allow(clippy::too_many_arguments)]
    pub fn process_message_v2(
        &mut self,
        channel_login: &str,
        user_id: &str,
        text: &str,
        emotes_tag: &str,
        is_privileged_announcer: bool,
        config: &GiveawayConfig,
        now: Instant,
    ) -> Option<GiveawayTrigger> {
        if !config.enabled {
            return None;
        }

        let channel = channel_login.to_lowercase();

        // Safeguard 5: Watch Mod / Streamer / Bot messages for giveaway announcement cues
        // to activate a 3-minute high-confidence context window on this channel.
        if is_privileged_announcer && contains_mod_announcement_cue(text) {
            self.mod_context_until
                .insert(channel.clone(), now + Duration::from_secs(MOD_CONTEXT_WINDOW_SECS));
        }

        // Extract Level 1 (`!` command) or Level 2 (isolated plain word with emote safeguard)
        let candidate = extract_candidate_v2(
            text,
            emotes_tag,
            &config.command_prefix,
            config.detect_exact_short_keywords,
        )?;

        // Check blacklist & stopwords
        if is_in_list(&candidate.token, &config.blacklist) {
            return None;
        }
        if candidate.is_plain_word && is_in_list(&candidate.token, &config.plain_stopwords) {
            return None;
        }

        let cooldown_key = (channel.clone(), candidate.token.clone());

        // Check active cooldown for (channel, token)
        if let Some(&expires_at) = self.cooldowns.get(&cooldown_key) {
            if now < expires_at {
                return None;
            } else {
                self.cooldowns.remove(&cooldown_key);
            }
        }

        let (window_dur, threshold, confidence) = if candidate.is_plain_word {
            let has_mod_boost = self
                .mod_context_until
                .get(&channel)
                .map(|&until| now < until)
                .unwrap_or(false);
            let is_priority_kw = is_in_list(&candidate.token, &config.priority_keywords);

            let (thresh, conf) = if has_mod_boost {
                (
                    config.mod_boost_min_unique_users.max(2),
                    GiveawayConfidence::ModBoost,
                )
            } else if is_priority_kw {
                (
                    config.mod_boost_min_unique_users.max(2),
                    GiveawayConfidence::PriorityKeyword,
                )
            } else {
                (
                    config.plain_min_unique_users.max(2),
                    GiveawayConfidence::PlainWord,
                )
            };

            (
                Duration::from_secs(config.plain_window_seconds.max(5)),
                thresh,
                conf,
            )
        } else {
            (
                Duration::from_secs(config.window_seconds.max(5)),
                config.min_unique_users.max(2),
                GiveawayConfidence::Command,
            )
        };

        let user_hash = hash_user_id(user_id);

        let channel_map = self.windows.entry(channel.clone()).or_default();
        let entries = channel_map.entry(candidate.token.clone()).or_default();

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

        if unique_count >= threshold {
            // Trigger ONCE: clear window and arm per-channel+token cooldown
            channel_map.remove(&candidate.token);
            let cooldown_dur = Duration::from_secs(config.cooldown_minutes.max(1) * 60);
            self.cooldowns.insert(cooldown_key, now + cooldown_dur);

            return Some(GiveawayTrigger {
                channel_login: channel,
                command: candidate.token,
                unique_users: unique_count,
                confidence,
                is_plain_word: candidate.is_plain_word,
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

    /// Periodic cleanup to guarantee bounded RAM even across 150–300 busy chats.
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
        self.mod_context_until
            .retain(|_, &mut expires_at| now < expires_at);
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

/// Safeguard 1: Checks whether Twitch IRCv3 `emotes=` ranges cover 100% of non-whitespace
/// characters in `text`. Example tag: `25:0-4,6-10/1902:12-16`.
pub fn is_emote_only_message(text: &str, emotes_tag: &str) -> bool {
    let tag = emotes_tag.trim();
    if tag.is_empty() {
        return false;
    }

    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return false;
    }

    let mut covered = vec![false; chars.len()];
    let mut any_range = false;

    for emote_entry in tag.split('/') {
        let Some((_, ranges_str)) = emote_entry.split_once(':') else {
            continue;
        };
        for range_pair in ranges_str.split(',') {
            let Some((start_s, end_s)) = range_pair.split_once('-') else {
                continue;
            };
            let (Ok(start), Ok(end)) = (start_s.parse::<usize>(), end_s.parse::<usize>()) else {
                continue;
            };
            if start <= end && start < chars.len() {
                any_range = true;
                let clamped_end = end.min(chars.len() - 1);
                for flag in &mut covered[start..=clamped_end] {
                    *flag = true;
                }
            }
        }
    }

    if !any_range {
        return false;
    }

    chars
        .iter()
        .enumerate()
        .all(|(idx, ch)| ch.is_whitespace() || covered[idx])
}

fn contains_mod_announcement_cue(text: &str) -> bool {
    let lower = text.to_lowercase();
    MOD_ANNOUNCEMENT_CUES.iter().any(|cue| {
        lower
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| word == *cue)
    })
}

fn extract_candidate_v2(
    raw_text: &str,
    emotes_tag: &str,
    prefix: &str,
    detect_plain_words: bool,
) -> Option<Candidate> {
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return None;
    }

    let eff_prefix = if prefix.is_empty() { "!" } else { prefix };

    // Level 1: Prefixed command (e.g. `!giveaway`, `!enter 123` -> `!enter`)
    if trimmed.starts_with(eff_prefix) {
        let token = trimmed.split_whitespace().next()?.to_lowercase();
        if token.len() <= eff_prefix.len() || token.len() > 32 {
            return None;
        }
        let body = &token[eff_prefix.len()..];
        if !body.chars().any(|c| c.is_alphanumeric()) {
            return None;
        }
        return Some(Candidate {
            token,
            is_plain_word: false,
        });
    }

    // Level 2: Plain isolated word without `!`
    if detect_plain_words {
        // Safeguard 1: Ignore pure Twitch emote messages
        if is_emote_only_message(raw_text, emotes_tag) {
            return None;
        }

        // Safeguard 2: Strict single isolated token (2..=24 alphanumeric chars, no URL, no @mention)
        if trimmed.split_whitespace().count() != 1 {
            return None;
        }
        if trimmed.starts_with('@') || trimmed.contains("http") || trimmed.contains("://") {
            return None;
        }

        let normalized = trimmed.to_lowercase();
        let char_count = normalized.chars().count();
        if !(2..=24).contains(&char_count) {
            return None;
        }
        if !normalized.chars().all(|c| c.is_alphanumeric()) {
            return None;
        }
        if !normalized.chars().any(|c| c.is_alphabetic()) {
            return None;
        }

        return Some(Candidate {
            token: normalized,
            is_plain_word: true,
        });
    }

    None
}

/// Public helper kept for unit tests and inspection.
pub fn extract_candidate_command(
    raw_text: &str,
    prefix: &str,
    detect_exact_short_keywords: bool,
) -> Option<String> {
    extract_candidate_v2(raw_text, "", prefix, detect_exact_short_keywords).map(|c| c.token)
}

fn is_in_list(token: &str, list: &[String]) -> bool {
    let set: HashSet<&str> = list.iter().map(|s| s.trim()).collect();
    if set.contains(token) {
        return true;
    }
    list.iter()
        .any(|entry| entry.trim().eq_ignore_ascii_case(token))
}

fn hash_user_id(user_id: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    user_id.hash(&mut hasher);
    hasher.finish()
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
            let res = det.process_message(
                "streamer",
                "same_user",
                "!giveaway",
                &cfg,
                t0 + Duration::from_secs(i),
            );
            assert!(res.is_none());
        }
    }

    #[test]
    fn triggers_once_at_unique_threshold_then_respects_cooldown() {
        let mut det = GiveawayDetector::new();
        let cfg = test_config();
        let t0 = Instant::now();

        assert!(det.process_message("streamer", "u1", "!Giveaway", &cfg, t0).is_none());
        assert!(det
            .process_message("streamer", "u2", "  !giveaway  ", &cfg, t0 + Duration::from_secs(2))
            .is_none());

        let trig = det
            .process_message("streamer", "u3", "!GIVEAWAY", &cfg, t0 + Duration::from_secs(4))
            .expect("Should trigger on 3rd unique user");
        assert_eq!(trig.command, "!giveaway");
        assert_eq!(trig.unique_users, 3);
        assert_eq!(trig.confidence, GiveawayConfidence::Command);
        assert!(!trig.is_plain_word);

        // Additional users during cooldown must NOT re-trigger
        for uid in ["u4", "u5", "u6", "u7"] {
            assert!(det
                .process_message("streamer", uid, "!giveaway", &cfg, t0 + Duration::from_secs(10))
                .is_none());
        }

        // After cooldown (15 min + 1s), it can trigger again
        let t_after = t0 + Duration::from_secs(15 * 60 + 5);
        assert!(det.process_message("streamer", "u10", "!giveaway", &cfg, t_after).is_none());
        assert!(det
            .process_message("streamer", "u11", "!giveaway", &cfg, t_after + Duration::from_secs(1))
            .is_none());
        assert!(det
            .process_message("streamer", "u12", "!giveaway", &cfg, t_after + Duration::from_secs(2))
            .is_some());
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
        assert!(det
            .process_message("streamer", "u2", "!raffle", &cfg, t0 + Duration::from_secs(1))
            .is_none());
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
        // Multi-word sentence is rejected in v2 strict single-token mode
        assert!(extract_candidate_command("nice stream bro", "!", true).is_none());
        assert!(extract_candidate_command("two words", "!", true).is_none());
        assert!(extract_candidate_command("https://twitch.tv/foo", "!", true).is_none());
        assert!(extract_candidate_command("12345", "!", true).is_none());
    }

    #[test]
    fn emote_only_messages_are_ignored_in_plain_word_mode() {
        assert!(is_emote_only_message("Kappa", "25:0-4"));
        assert!(is_emote_only_message("Kappa Kappa", "25:0-4,6-10"));
        assert!(!is_emote_only_message("Kappa giveaway", "25:0-4"));
        assert!(!is_emote_only_message("obsidian", ""));

        let mut det = GiveawayDetector::new();
        let mut cfg = test_config();
        cfg.detect_exact_short_keywords = true;
        cfg.plain_min_unique_users = 3;
        let t0 = Instant::now();

        for i in 0..5 {
            let res = det.process_message_v2(
                "sot_ch",
                &format!("u{i}"),
                "Kappa",
                "25:0-4",
                false,
                &cfg,
                t0 + Duration::from_secs(i),
            );
            assert!(res.is_none(), "Emote-only message must be ignored");
        }
    }

    #[test]
    fn stopwords_are_ignored_in_plain_word_mode() {
        let mut det = GiveawayDetector::new();
        let mut cfg = test_config();
        cfg.detect_exact_short_keywords = true;
        cfg.plain_min_unique_users = 3;
        let t0 = Instant::now();

        for i in 0..15 {
            assert!(det
                .process_message_v2(
                    "sot_ch",
                    &format!("u{i}"),
                    "GG",
                    "",
                    false,
                    &cfg,
                    t0 + Duration::from_secs(1),
                )
                .is_none());
            assert!(det
                .process_message_v2(
                    "sot_ch",
                    &format!("u{i}"),
                    "mdr",
                    "",
                    false,
                    &cfg,
                    t0 + Duration::from_secs(1),
                )
                .is_none());
        }
    }

    #[test]
    fn mod_announcement_boosts_plain_word_threshold() {
        let mut det = GiveawayDetector::new();
        let mut cfg = test_config();
        cfg.detect_exact_short_keywords = true;
        cfg.plain_min_unique_users = 12;
        cfg.mod_boost_min_unique_users = 4;
        let t0 = Instant::now();

        // Mod announces giveaway
        assert!(det
            .process_message_v2(
                "pirate",
                "mod1",
                "Concours ! Tapez fregate dans le chat pour gagner !",
                "",
                true,
                &cfg,
                t0,
            )
            .is_none());

        // 4 unique users typing "fregate" should trigger with ModBoost confidence (well below 12)
        for i in 1..4 {
            assert!(det
                .process_message_v2(
                    "pirate",
                    &format!("u{i}"),
                    "fregate",
                    "",
                    false,
                    &cfg,
                    t0 + Duration::from_secs(i),
                )
                .is_none());
        }
        let trig = det
            .process_message_v2(
                "pirate",
                "u4",
                "FREGATE",
                "",
                false,
                &cfg,
                t0 + Duration::from_secs(5),
            )
            .expect("Mod announcement should lower threshold to 4");
        assert_eq!(trig.command, "fregate");
        assert_eq!(trig.confidence, GiveawayConfidence::ModBoost);
        assert!(trig.is_plain_word);
    }

    #[test]
    fn priority_keyword_uses_reduced_threshold_without_mod_cue() {
        let mut det = GiveawayDetector::new();
        let mut cfg = test_config();
        cfg.detect_exact_short_keywords = true;
        cfg.plain_min_unique_users = 12;
        cfg.mod_boost_min_unique_users = 3;
        let t0 = Instant::now();

        for i in 1..3 {
            assert!(det
                .process_message_v2(
                    "pirate",
                    &format!("u{i}"),
                    "obsidian",
                    "",
                    false,
                    &cfg,
                    t0 + Duration::from_secs(i),
                )
                .is_none());
        }
        let trig = det
            .process_message_v2(
                "pirate",
                "u3",
                "Obsidian",
                "",
                false,
                &cfg,
                t0 + Duration::from_secs(4),
            )
            .expect("Priority keyword should trigger at reduced threshold");
        assert_eq!(trig.command, "obsidian");
        assert_eq!(trig.confidence, GiveawayConfidence::PriorityKeyword);
        assert!(trig.is_plain_word);
    }
}
