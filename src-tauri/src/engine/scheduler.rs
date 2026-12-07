use std::collections::{HashMap, HashSet};

use crate::models::config::{ChannelConfig, WatchGoalAction, WatchingConfig};
use crate::models::state::ChannelRuntimeState;
use crate::twitch::gql::{ActiveDropCampaign, DropProgressItem};

/// Number of Spade `minute-watched` minutes lent to a live channel to guarantee
/// Twitch Watch Streak validation (+300 to +450 pts) once per broadcast session.
pub const WATCH_STREAK_LOAN_MINUTES: u32 = 7;

#[derive(Debug, Clone, Default)]
pub struct WatchingSlotAllocation {
    pub active_slots: HashSet<String>,
    pub watch_streak_loan_channel_id: Option<String>,
}

/// **Couche 1 — Visionnage Actif (Spade `minute-watched`)**:
/// Selects up to `max_active_watching_slots` (default: 2, Twitch channel points limit) live channels.
///
/// Rules:
/// - Only enabled, live channels with a known `broadcast_id` are eligible.
/// - Channels whose `watch_goal` has `NotifyAndSwitch` and is already completed are skipped.
/// - When `prioritize_active_drops` is enabled, **at most 1** Drops-eligible channel is promoted
///   into a **protected** slot (1 active Drops campaign at a time; never interrupted by Watch Streak loans).
/// - Remaining slots are filled strictly by user priority.
/// - When `prioritize_watch_streaks` is enabled and all slots are occupied with at least 1 non-Drops
///   slot available, any enabled live channel outside the normal slots that has not yet validated
///   its Watch Streak for its current `broadcast_id` borrows 1 non-Drops slot for 7 minutes (once
///   per live session), then automatically returns the slot to the previous priority channel.
pub fn select_watching_slots(
    channels: &[ChannelConfig],
    runtime: &HashMap<String, ChannelRuntimeState>,
    drops: &[DropProgressItem],
    active_campaigns: &[ActiveDropCampaign],
    watching: &WatchingConfig,
) -> WatchingSlotAllocation {
    let max_slots = watching.max_active_watching_slots.clamp(1, 2);

    let mut active_drop_games: HashSet<&str> = HashSet::new();
    let mut active_drop_channels: HashSet<&str> = HashSet::new();

    for d in drops {
        if !d.is_claimed && d.current_minutes < d.required_minutes {
            if let Some(ref gid) = d.game_id {
                active_drop_games.insert(gid.as_str());
            }
            for ch_id in &d.allowed_channel_ids {
                active_drop_channels.insert(ch_id.as_str());
            }
        }
    }
    for c in active_campaigns {
        if let Some(ref gid) = c.game_id {
            active_drop_games.insert(gid.as_str());
        }
        for ch_id in &c.allowed_channel_ids {
            active_drop_channels.insert(ch_id.as_str());
        }
    }

    struct Eligible<'a> {
        priority: usize,
        is_drop: bool,
        channel_id: String,
        rt: &'a ChannelRuntimeState,
    }

    let mut eligible: Vec<Eligible<'_>> = Vec::new();

    for ch in channels {
        if !ch.enabled {
            continue;
        }
        let Some(rt) = runtime.get(&ch.channel_id) else {
            continue;
        };
        if !rt.is_live || rt.broadcast_id.is_none() {
            continue;
        }
        if let Some(ref goal) = ch.watch_goal {
            if goal.action_on_complete == WatchGoalAction::NotifyAndSwitch
                && rt.watch_goal_completed
            {
                continue;
            }
        }

        let is_drop = is_channel_drop_eligible(rt, &active_drop_games, &active_drop_channels);
        eligible.push(Eligible {
            priority: ch.priority,
            is_drop,
            channel_id: ch.channel_id.clone(),
            rt,
        });
    }

    if watching.prioritize_subscribed {
        eligible.sort_by_key(|e| {
            let sub_rank: u8 = if e.rt.is_subscribed { 0 } else { 1 };
            let tier_desc: u8 = if e.rt.is_subscribed {
                u8::MAX - e.rt.sub_tier.unwrap_or(1)
            } else {
                u8::MAX
            };
            (sub_rank, tier_desc, e.priority)
        });
    } else {
        eligible.sort_by_key(|e| e.priority);
    }

    // 1. Build normal slot assignment (ordered: optional protected Drops slot first, then regular priority)
    let mut protected_drop_id: Option<String> = None;
    let mut normal_regular_ids: Vec<String> = Vec::new();

    if watching.prioritize_active_drops {
        if let Some(drop_ch) = eligible.iter().find(|e| e.is_drop) {
            protected_drop_id = Some(drop_ch.channel_id.clone());
        }
    }

    for e in &eligible {
        let total_selected =
            usize::from(protected_drop_id.is_some()) + normal_regular_ids.len();
        if total_selected >= max_slots {
            break;
        }
        if protected_drop_id.as_deref() == Some(e.channel_id.as_str()) {
            continue;
        }
        normal_regular_ids.push(e.channel_id.clone());
    }

    let mut active_slots: HashSet<String> = HashSet::with_capacity(max_slots);
    if let Some(ref did) = protected_drop_id {
        active_slots.insert(did.clone());
    }
    for id in &normal_regular_ids {
        active_slots.insert(id.clone());
    }

    // 2. Watch Streak 7-minute loan: only if enabled, slots are full, AND at least 1 non-Drops slot exists
    let mut watch_streak_loan_channel_id: Option<String> = None;

    if watching.prioritize_watch_streaks
        && active_slots.len() >= max_slots
        && !normal_regular_ids.is_empty()
    {
        // Candidates: eligible live channels NOT currently in normal slots that haven't completed
        // their 7-minute Watch Streak for their current broadcast_id yet.
        let needs_streak = |e: &Eligible<'_>| -> bool {
            if active_slots.contains(&e.channel_id) {
                return false;
            }
            let Some(ref bid) = e.rt.broadcast_id else {
                return false;
            };
            let already_done = e.rt.watch_streak_completed_broadcast_id.as_deref()
                == Some(bid.as_str());
            !already_done && e.rt.watch_streak_watched_minutes < WATCH_STREAK_LOAN_MINUTES
        };

        // Stick with an already-active loan until its 7 minutes finish, otherwise pick highest priority waiting
        let loan_candidate = eligible
            .iter()
            .find(|e| e.rt.watch_streak_loan_active && needs_streak(e))
            .or_else(|| eligible.iter().find(|e| needs_streak(e)));

        if let Some(cand) = loan_candidate {
            // Replace the lowest-priority non-Drops slot (last item of normal_regular_ids)
            if let Some(displaced_id) = normal_regular_ids.last() {
                active_slots.remove(displaced_id);
                active_slots.insert(cand.channel_id.clone());
                watch_streak_loan_channel_id = Some(cand.channel_id.clone());
            }
        }
    }

    WatchingSlotAllocation {
        active_slots,
        watch_streak_loan_channel_id,
    }
}

/// **Couche 2 — Présence Chat IRC (`JOIN` multiplexé)**:
/// Selects ALL enabled live channels (no 2-slot cap!) to `JOIN` on the single multiplexed
/// IRC WebSocket so third-party bots (StreamElements, Wizebot, Streamlabs...) accumulate
/// watchtime/uptime AND the giveaway detector monitors enabled chats.
/// Channels are automatically excluded (`PART`) as soon as they go offline or are disabled.
pub fn select_irc_presence_channels(
    channels: &[ChannelConfig],
    runtime: &HashMap<String, ChannelRuntimeState>,
    irc_chat_presence_enabled: bool,
    giveaways_enabled: bool,
) -> HashSet<String> {
    let mut logins = HashSet::new();
    for ch in channels {
        if !ch.enabled {
            continue;
        }
        let is_live = runtime
            .get(&ch.channel_id)
            .map(|rt| rt.is_live)
            .unwrap_or(false);
        if !is_live {
            continue;
        }
        let needs_presence = irc_chat_presence_enabled;
        let needs_giveaway = giveaways_enabled && ch.giveaway_monitor;
        if needs_presence || needs_giveaway {
            logins.insert(ch.login.to_lowercase());
        }
    }
    logins
}

pub fn is_channel_drop_eligible(
    rt: &ChannelRuntimeState,
    active_drop_games: &HashSet<&str>,
    active_drop_channels: &HashSet<&str>,
) -> bool {
    if active_drop_channels.contains(rt.channel_id.as_str()) {
        return true;
    }
    if rt.has_active_drops {
        if active_drop_games.is_empty() {
            return true;
        }
        if let Some(ref gid) = rt.game_id {
            if active_drop_games.contains(gid.as_str()) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::config::WatchGoalConfig;

    fn make_channel(id: &str, prio: usize) -> ChannelConfig {
        ChannelConfig {
            login: format!("ch_{id}"),
            channel_id: id.to_string(),
            display_name: format!("Ch {id}"),
            avatar_url: None,
            priority: prio,
            enabled: true,
            giveaway_monitor: true,
            giveaway_auto_send: None,
            watch_goal: None,
        }
    }

    fn make_live(id: &str, drops: bool, game_id: Option<&str>) -> ChannelRuntimeState {
        ChannelRuntimeState {
            channel_id: id.to_string(),
            login: format!("ch_{id}"),
            is_live: true,
            broadcast_id: Some(format!("b_{id}")),
            has_active_drops: drops,
            game_id: game_id.map(String::from),
            ..Default::default()
        }
    }

    #[test]
    fn tier1_caps_at_two_and_promotes_only_one_drops_channel() {
        let channels = vec![
            make_channel("1", 0),
            make_channel("2", 1),
            make_channel("3", 2),
            make_channel("4", 3),
        ];
        let mut rt = HashMap::new();
        rt.insert("1".into(), make_live("1", false, None));
        rt.insert("2".into(), make_live("2", false, None));
        rt.insert("3".into(), make_live("3", true, Some("g1")));
        rt.insert("4".into(), make_live("4", true, Some("g2")));

        let mut cfg = WatchingConfig::default();
        cfg.prioritize_watch_streaks = false;

        let alloc = select_watching_slots(&channels, &rt, &[], &[], &cfg);
        assert_eq!(alloc.active_slots.len(), 2);
        assert!(alloc.active_slots.contains("3"));
        assert!(alloc.active_slots.contains("1"));
        assert!(!alloc.active_slots.contains("4"));
        assert!(alloc.watch_streak_loan_channel_id.is_none());
    }

    #[test]
    fn watch_streak_lends_non_drops_slot_for_7_min_then_returns_it() {
        let channels = vec![
            make_channel("1", 0), // Drops active (protected!)
            make_channel("2", 1), // Regular priority slot
            make_channel("3", 2), // Newly live channel needing Watch Streak
        ];
        let mut rt = HashMap::new();
        rt.insert("1".into(), make_live("1", true, Some("g1")));
        rt.insert("2".into(), make_live("2", false, None));
        rt.insert("3".into(), make_live("3", false, None));

        let cfg = WatchingConfig::default(); // prioritize_active_drops=true, prioritize_watch_streaks=true

        // Before 7 min: ch 3 borrows ch 2's non-Drops slot; ch 1 (Drops) stays protected!
        let alloc1 = select_watching_slots(&channels, &rt, &[], &[], &cfg);
        assert_eq!(alloc1.active_slots.len(), 2);
        assert!(alloc1.active_slots.contains("1"));
        assert!(alloc1.active_slots.contains("3"));
        assert!(!alloc1.active_slots.contains("2"));
        assert_eq!(alloc1.watch_streak_loan_channel_id.as_deref(), Some("3"));

        // After ch 3 completes 7 min on broadcast b_3: slot returns to ch 2 automatically!
        rt.get_mut("3").unwrap().watch_streak_completed_broadcast_id = Some("b_3".into());
        rt.get_mut("3").unwrap().watch_streak_watched_minutes = WATCH_STREAK_LOAN_MINUTES;

        let alloc2 = select_watching_slots(&channels, &rt, &[], &[], &cfg);
        assert_eq!(alloc2.active_slots.len(), 2);
        assert!(alloc2.active_slots.contains("1"));
        assert!(alloc2.active_slots.contains("2"));
        assert!(!alloc2.active_slots.contains("3"));
        assert!(alloc2.watch_streak_loan_channel_id.is_none());
    }

    #[test]
    fn watch_streak_never_interrupts_single_protected_drops_slot() {
        let channels = vec![make_channel("1", 0), make_channel("2", 1)];
        let mut rt = HashMap::new();
        rt.insert("1".into(), make_live("1", true, Some("g1")));
        rt.insert("2".into(), make_live("2", false, None));

        let mut cfg = WatchingConfig::default();
        cfg.max_active_watching_slots = 1;
        cfg.prioritize_active_drops = true;
        cfg.prioritize_watch_streaks = true;

        let alloc = select_watching_slots(&channels, &rt, &[], &[], &cfg);
        assert_eq!(alloc.active_slots.len(), 1);
        assert!(alloc.active_slots.contains("1"));
        assert!(alloc.watch_streak_loan_channel_id.is_none());
    }

    #[test]
    fn tier2_irc_presence_joins_all_enabled_live_channels_without_two_slot_cap() {
        let mut c4 = make_channel("4", 3);
        c4.giveaway_monitor = false;
        let mut c5 = make_channel("5", 4);
        c5.enabled = false;

        let channels = vec![
            make_channel("1", 0),
            make_channel("2", 1),
            make_channel("3", 2),
            c4,
            c5,
        ];
        let mut rt = HashMap::new();
        rt.insert("1".into(), make_live("1", false, None));
        rt.insert("2".into(), make_live("2", false, None));
        rt.insert("3".into(), make_live("3", false, None));
        rt.insert("4".into(), make_live("4", false, None));
        rt.insert("5".into(), make_live("5", false, None));

        let joined = select_irc_presence_channels(&channels, &rt, true, true);
        assert_eq!(joined.len(), 4);
        assert!(joined.contains("ch_1"));
        assert!(joined.contains("ch_2"));
        assert!(joined.contains("ch_3"));
        assert!(joined.contains("ch_4"));
        assert!(!joined.contains("ch_5"));
    }

    #[test]
    fn tier1_skips_completed_notify_and_switch_goal() {
        let mut c1 = make_channel("1", 0);
        c1.watch_goal = Some(WatchGoalConfig {
            target_minutes: 60,
            action_on_complete: WatchGoalAction::NotifyAndSwitch,
        });
        let channels = vec![c1, make_channel("2", 1), make_channel("3", 2)];

        let mut rt = HashMap::new();
        let mut r1 = make_live("1", false, None);
        r1.watch_goal_completed = true;
        rt.insert("1".into(), r1);
        rt.insert("2".into(), make_live("2", false, None));
        rt.insert("3".into(), make_live("3", false, None));

        let cfg = WatchingConfig::default();
        let alloc = select_watching_slots(&channels, &rt, &[], &[], &cfg);
        assert_eq!(alloc.active_slots.len(), 2);
        assert!(!alloc.active_slots.contains("1"));
        assert!(alloc.active_slots.contains("2"));
        assert!(alloc.active_slots.contains("3"));
    }

    #[test]
    fn prioritize_subscribed_ranks_subs_by_tier_then_manual_priority() {
        let channels = vec![
            make_channel("1", 0), // non-sub, highest manual priority
            make_channel("2", 1), // Sub T1
            make_channel("3", 2), // Sub T3
            make_channel("4", 3), // Sub T2
        ];

        let mut rt = HashMap::new();
        rt.insert("1".into(), make_live("1", false, None));

        let mut r2 = make_live("2", false, None);
        r2.is_subscribed = true;
        r2.sub_tier = Some(1);
        rt.insert("2".into(), r2);

        let mut r3 = make_live("3", false, None);
        r3.is_subscribed = true;
        r3.sub_tier = Some(3);
        rt.insert("3".into(), r3);

        let mut r4 = make_live("4", false, None);
        r4.is_subscribed = true;
        r4.sub_tier = Some(2);
        rt.insert("4".into(), r4);

        let mut cfg = WatchingConfig::default();
        cfg.prioritize_watch_streaks = false;
        cfg.prioritize_subscribed = true;

        let alloc = select_watching_slots(&channels, &rt, &[], &[], &cfg);
        assert_eq!(alloc.active_slots.len(), 2);
        // Must pick T3 ("3") and T2 ("4") over T1 ("2") and non-sub ("1")
        assert!(alloc.active_slots.contains("3"));
        assert!(alloc.active_slots.contains("4"));
        assert!(!alloc.active_slots.contains("1"));
        assert!(!alloc.active_slots.contains("2"));
    }
}
