use std::collections::{HashMap, HashSet};

use crate::models::config::{
    ChannelConfig, ChannelMode, SlotSelectionMode, WatchGoalAction, WatchingConfig,
};
use crate::models::state::ChannelRuntimeState;
use crate::twitch::gql::{ActiveDropCampaign, DropProgressItem};

/// Number of Spade `minute-watched` minutes lent to a live channel to guarantee
/// Twitch Watch Streak validation (+300 to +450 pts) once per broadcast session.
pub const WATCH_STREAK_LOAN_MINUTES: u32 = 7;

/// Single source of truth returned by the Rust watching scheduler.
/// `slot_1` and `slot_2` hold the exact lowercase `channel_login` assigned to each slot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WatchingSlotAllocation {
    pub slot_1: Option<String>,
    pub slot_2: Option<String>,
    pub slot_1_channel_id: Option<String>,
    pub slot_2_channel_id: Option<String>,
    pub active_slots: HashSet<String>,
    pub watch_streak_loan_channel_id: Option<String>,
}

/// **Tier 1 — Active Watching (Spade `minute-watched`)**:
/// Selects up to `max_active_watching_slots` (default: 2, Twitch channel points limit) live channels
/// and outputs explicit ordered `slot_1` and `slot_2` (`Option<String>` channel logins).
///
/// Rules:
/// - Only live channels with a valid `broadcast_id` in `ChannelMode::WatchAndChat` are eligible
///   (`ChatOnly` and `Paused` channels NEVER occupy a watching slot).
/// - Channels whose `watch_goal` has `NotifyAndSwitch` and is already completed are skipped.
/// - **`SlotSelectionMode::Manual`**: strictly preserves `manual_slot_1` in Slot 1 and
///   `manual_slot_2` in Slot 2 as long as each assigned channel is live and eligible; if offline
///   or unassigned, that slot stays free (`None`).
/// - **`SlotSelectionMode::Auto`**: strictly picks the first 2 eligible channels in the exact
///   saved list order (index 0 -> Slot 1, index 1 -> Slot 2), optionally ordering Sub channels
///   first (`prioritize_subscribed`), promoting at most 1 channel matching a real active Drop
///   campaign (`prioritize_active_drops`), or lending Slot 2 for 7 min when `prioritize_watch_streaks`
///   is explicitly enabled.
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
        if !d.is_claimed && (d.required_minutes == 0 || d.current_minutes < d.required_minutes) {
            if let Some(ref gid) = d.game_id {
                if !gid.trim().is_empty() && gid != "0" {
                    active_drop_games.insert(gid.as_str());
                }
            }
            for ch_id in &d.allowed_channel_ids {
                if !ch_id.trim().is_empty() {
                    active_drop_channels.insert(ch_id.as_str());
                }
            }
        }
    }
    for c in active_campaigns {
        if let Some(ref gid) = c.game_id {
            if !gid.trim().is_empty() && gid != "0" {
                active_drop_games.insert(gid.as_str());
            }
        }
        for ch_id in &c.allowed_channel_ids {
            if !ch_id.trim().is_empty() {
                active_drop_channels.insert(ch_id.as_str());
            }
        }
    }

    struct Eligible<'a> {
        list_index: usize,
        is_drop: bool,
        channel_id: String,
        login: String,
        rt: &'a ChannelRuntimeState,
    }

    let mut eligible: Vec<Eligible<'_>> = Vec::new();

    for (idx, ch) in channels.iter().enumerate() {
        if ch.effective_mode() != ChannelMode::WatchAndChat {
            continue;
        }
        let Some(rt) = runtime.get(&ch.channel_id) else {
            continue;
        };
        if !rt.is_live || rt.broadcast_id.as_deref().map_or(true, |b| b.trim().is_empty()) {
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
            list_index: idx,
            is_drop,
            channel_id: ch.channel_id.clone(),
            login: ch.login.to_lowercase(),
            rt,
        });
    }

    // Manual (Locked) mode: strictly honor manual_slot_1 and manual_slot_2 while live & eligible
    if watching.slot_selection_mode == SlotSelectionMode::Manual {
        let find_by_login = |target: &Option<String>| -> Option<&Eligible<'_>> {
            let wanted = target.as_deref()?.trim();
            if wanted.is_empty() {
                return None;
            }
            eligible
                .iter()
                .find(|e| e.login.eq_ignore_ascii_case(wanted))
        };

        let s1 = find_by_login(&watching.manual_slot_1);
        let s2 = if max_slots >= 2 {
            find_by_login(&watching.manual_slot_2).filter(|e| {
                s1.map(|first| first.channel_id != e.channel_id)
                    .unwrap_or(true)
            })
        } else {
            None
        };

        let mut active_slots = HashSet::with_capacity(max_slots);
        if let Some(e) = s1 {
            active_slots.insert(e.channel_id.clone());
        }
        if let Some(e) = s2 {
            active_slots.insert(e.channel_id.clone());
        }

        return WatchingSlotAllocation {
            slot_1: s1.map(|e| e.login.clone()),
            slot_2: s2.map(|e| e.login.clone()),
            slot_1_channel_id: s1.map(|e| e.channel_id.clone()),
            slot_2_channel_id: s2.map(|e| e.channel_id.clone()),
            active_slots,
            watch_streak_loan_channel_id: None,
        };
    }

    // Auto (Priorities) mode: preserve exact saved list order (index 0, 1, 2...)
    // optionally ranking subscribed channels first by tier when `prioritize_subscribed` is enabled.
    if watching.prioritize_subscribed {
        eligible.sort_by_key(|e| {
            let sub_rank: u8 = if e.rt.is_subscribed { 0 } else { 1 };
            let tier_desc: u8 = if e.rt.is_subscribed {
                u8::MAX - e.rt.sub_tier.unwrap_or(1)
            } else {
                u8::MAX
            };
            (sub_rank, tier_desc, e.list_index)
        });
    } else {
        eligible.sort_by_key(|e| e.list_index);
    }

    // 1. Build ordered slot selection:
    //    - Strictly take the first 2 eligible channels (index 0 -> Slot 1, index 1 -> Slot 2).
    //    - If `prioritize_active_drops` is enabled and a real active Drops campaign matches a channel,
    //      promote at most 1 Drops-eligible channel into Slot 1 (protected from Watch Streak loans).
    let mut protected_drop_idx: Option<usize> = None;
    let mut ordered_picks: Vec<usize> = Vec::with_capacity(max_slots);

    if watching.prioritize_active_drops {
        if let Some(drop_pos) = eligible.iter().position(|e| e.is_drop) {
            protected_drop_idx = Some(drop_pos);
            ordered_picks.push(drop_pos);
        }
    }

    for idx in 0..eligible.len() {
        if ordered_picks.len() >= max_slots {
            break;
        }
        if protected_drop_idx == Some(idx) {
            continue;
        }
        ordered_picks.push(idx);
    }

    // 2. Optional Watch Streak 7-minute loan: ONLY when explicitly enabled, all slots are occupied,
    //    AND there is a non-Drops slot available to borrow temporarily.
    let mut watch_streak_loan_channel_id: Option<String> = None;
    let has_non_drops_slot = ordered_picks
        .iter()
        .any(|&idx| protected_drop_idx != Some(idx));

    if watching.prioritize_watch_streaks && ordered_picks.len() >= max_slots && has_non_drops_slot {
        let needs_streak = |idx: usize| -> bool {
            if ordered_picks.contains(&idx) {
                return false;
            }
            let e = &eligible[idx];
            let Some(ref bid) = e.rt.broadcast_id else {
                return false;
            };
            let already_done = e.rt.watch_streak_completed_broadcast_id.as_deref()
                == Some(bid.as_str());
            !already_done && e.rt.watch_streak_watched_minutes < WATCH_STREAK_LOAN_MINUTES
        };

        let loan_pos = (0..eligible.len())
            .find(|&idx| eligible[idx].rt.watch_streak_loan_active && needs_streak(idx))
            .or_else(|| (0..eligible.len()).find(|&idx| needs_streak(idx)));

        if let Some(cand_pos) = loan_pos {
            // Borrow the lowest-priority non-Drops slot (last non-protected entry in ordered_picks)
            if let Some(slot_pos) = ordered_picks
                .iter()
                .rposition(|&idx| protected_drop_idx != Some(idx))
            {
                ordered_picks[slot_pos] = cand_pos;
                watch_streak_loan_channel_id = Some(eligible[cand_pos].channel_id.clone());
            }
        }
    }

    let s1 = ordered_picks.first().map(|&idx| &eligible[idx]);
    let s2 = ordered_picks.get(1).map(|&idx| &eligible[idx]);

    let mut active_slots = HashSet::with_capacity(ordered_picks.len());
    if let Some(e) = s1 {
        active_slots.insert(e.channel_id.clone());
    }
    if let Some(e) = s2 {
        active_slots.insert(e.channel_id.clone());
    }

    WatchingSlotAllocation {
        slot_1: s1.map(|e| e.login.clone()),
        slot_2: s2.map(|e| e.login.clone()),
        slot_1_channel_id: s1.map(|e| e.channel_id.clone()),
        slot_2_channel_id: s2.map(|e| e.channel_id.clone()),
        active_slots,
        watch_streak_loan_channel_id,
    }
}

/// **Tier 2 — Authenticated Multiplexed IRC Chat Presence (`JOIN` queue)**:
/// Selects ALL non-paused channels (Slots 1 & 2, waiting #3+ channels, and `ChatOnly` channels,
/// online AND offline so watchtime/uptime starts at minute 0:00!) in strict priority order:
/// 1. Active watching slots (`slot_1`, `slot_2`)
/// 2. Other live non-paused channels (waiting #3+ and live `ChatOnly`)
/// 3. Offline `ChatOnly` channels
/// 4. Offline `WatchAndChat` channels (when `irc_chat_presence_enabled` or giveaway monitor is active)
///
/// `Paused` channels are strictly excluded (`PART`).
pub fn select_irc_presence_channels(
    channels: &[ChannelConfig],
    runtime: &HashMap<String, ChannelRuntimeState>,
    slot_1: Option<&str>,
    slot_2: Option<&str>,
    irc_chat_presence_enabled: bool,
    giveaways_enabled: bool,
) -> Vec<String> {
    let mut tier_slots: Vec<String> = Vec::new();
    let mut tier_live: Vec<String> = Vec::new();
    let mut tier_offline_chat_only: Vec<String> = Vec::new();
    let mut tier_offline_watch: Vec<String> = Vec::new();

    for ch in channels {
        let mode = ch.effective_mode();
        if mode == ChannelMode::Paused {
            continue;
        }
        let login = ch.login.to_lowercase();
        let is_live = runtime
            .get(&ch.channel_id)
            .map(|rt| rt.is_live)
            .unwrap_or(false);
        let is_active_slot = slot_1.map(|s| s.eq_ignore_ascii_case(&login)).unwrap_or(false)
            || slot_2.map(|s| s.eq_ignore_ascii_case(&login)).unwrap_or(false);

        let want_irc = is_active_slot
            || mode == ChannelMode::ChatOnly
            || irc_chat_presence_enabled
            || (giveaways_enabled && ch.giveaway_monitor);

        if !want_irc {
            continue;
        }

        if is_active_slot {
            tier_slots.push(login);
        } else if is_live {
            tier_live.push(login);
        } else if mode == ChannelMode::ChatOnly {
            tier_offline_chat_only.push(login);
        } else {
            tier_offline_watch.push(login);
        }
    }

    // Ensure Slot 1 precedes Slot 2 when both are present
    tier_slots.sort_by_key(|l| {
        if slot_1.map(|s| s.eq_ignore_ascii_case(l)).unwrap_or(false) {
            0
        } else {
            1
        }
    });

    let mut ordered = Vec::with_capacity(
        tier_slots.len()
            + tier_live.len()
            + tier_offline_chat_only.len()
            + tier_offline_watch.len(),
    );
    ordered.extend(tier_slots);
    ordered.extend(tier_live);
    ordered.extend(tier_offline_chat_only);
    ordered.extend(tier_offline_watch);
    ordered
}

/// Returns true ONLY when a channel matches a **real active Drop campaign**
/// (explicitly listed in `allowed_channel_ids`, or streaming a game with an active Drop
/// campaign while having Drops enabled). Never promotes a channel purely on an arbitrary
/// `"Drops"` stream tag when no real Drop campaign is active.
pub fn is_channel_drop_eligible(
    rt: &ChannelRuntimeState,
    active_drop_games: &HashSet<&str>,
    active_drop_channels: &HashSet<&str>,
) -> bool {
    if active_drop_channels.contains(rt.channel_id.as_str()) {
        return true;
    }
    if rt.has_active_drops {
        if let Some(ref gid) = rt.game_id {
            if !gid.trim().is_empty() && active_drop_games.contains(gid.as_str()) {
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
            mode: Some(ChannelMode::WatchAndChat),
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

    fn make_campaign(id: &str, game_id: Option<&str>, ch_ids: Vec<&str>) -> ActiveDropCampaign {
        ActiveDropCampaign {
            id: id.to_string(),
            name: format!("Campaign {id}"),
            game_id: game_id.map(String::from),
            game_name: None,
            image_url: None,
            start_at: None,
            end_at: None,
            allowed_channel_ids: ch_ids.into_iter().map(String::from).collect(),
            allow_is_enabled: false,
        }
    }

    #[test]
    fn auto_mode_strictly_selects_first_two_eligible_channels_never_1_and_3() {
        let channels = vec![
            make_channel("1", 0),
            make_channel("2", 1),
            make_channel("3", 2),
        ];
        let mut rt = HashMap::new();
        rt.insert("1".into(), make_live("1", false, None));
        rt.insert("2".into(), make_live("2", false, None));
        // Even if ch #3 has a random "Drops" tag, with NO real active Drop campaign it MUST NOT jump ahead of #2!
        rt.insert("3".into(), make_live("3", true, Some("g_random")));

        let cfg = WatchingConfig::default();
        let alloc = select_watching_slots(&channels, &rt, &[], &[], &cfg);
        assert_eq!(alloc.slot_1.as_deref(), Some("ch_1"));
        assert_eq!(alloc.slot_2.as_deref(), Some("ch_2"));
        assert_eq!(alloc.active_slots.len(), 2);
        assert!(alloc.active_slots.contains("1"));
        assert!(alloc.active_slots.contains("2"));
        assert!(!alloc.active_slots.contains("3"));
    }

    #[test]
    fn chat_only_and_paused_channels_never_occupy_watching_slots() {
        let mut c2 = make_channel("2", 1);
        c2.set_mode(ChannelMode::ChatOnly);
        let mut c3 = make_channel("3", 2);
        c3.set_mode(ChannelMode::Paused);

        let channels = vec![make_channel("1", 0), c2, c3, make_channel("4", 3)];
        let mut rt = HashMap::new();
        rt.insert("1".into(), make_live("1", false, None));
        rt.insert("2".into(), make_live("2", false, None));
        rt.insert("3".into(), make_live("3", false, None));
        rt.insert("4".into(), make_live("4", false, None));

        let cfg = WatchingConfig::default();
        let alloc = select_watching_slots(&channels, &rt, &[], &[], &cfg);
        assert_eq!(alloc.slot_1.as_deref(), Some("ch_1"));
        assert_eq!(alloc.slot_2.as_deref(), Some("ch_4"));

        let irc = select_irc_presence_channels(
            &channels,
            &rt,
            alloc.slot_1.as_deref(),
            alloc.slot_2.as_deref(),
            true,
            true,
        );
        assert!(irc.iter().any(|c| c == "ch_1"));
        assert!(irc.iter().any(|c| c == "ch_2")); // ChatOnly joins IRC!
        assert!(!irc.iter().any(|c| c == "ch_3")); // Paused does NOT join IRC!
        assert!(irc.iter().any(|c| c == "ch_4"));
        // Active slots (ch_1, ch_4) are queued BEFORE other channels (ch_2)
        assert_eq!(&irc[0..2], &["ch_1".to_string(), "ch_4".to_string()]);
    }

    #[test]
    fn manual_mode_locks_assigned_slots_strictly_while_online() {
        let channels = vec![
            make_channel("1", 0),
            make_channel("2", 1),
            make_channel("3", 2),
        ];
        let mut rt = HashMap::new();
        rt.insert("1".into(), make_live("1", false, None));
        rt.insert("2".into(), make_live("2", false, None));
        rt.insert("3".into(), make_live("3", false, None));

        let mut cfg = WatchingConfig::default();
        cfg.slot_selection_mode = SlotSelectionMode::Manual;
        cfg.manual_slot_1 = Some("ch_3".into());
        cfg.manual_slot_2 = Some("ch_1".into());

        let alloc = select_watching_slots(&channels, &rt, &[], &[], &cfg);
        assert_eq!(alloc.slot_1.as_deref(), Some("ch_3"));
        assert_eq!(alloc.slot_2.as_deref(), Some("ch_1"));

        // If ch_3 goes offline, Slot 1 becomes None (free) instead of auto-switching
        rt.get_mut("3").unwrap().is_live = false;
        let alloc2 = select_watching_slots(&channels, &rt, &[], &[], &cfg);
        assert_eq!(alloc2.slot_1, None);
        assert_eq!(alloc2.slot_2.as_deref(), Some("ch_1"));
    }

    #[test]
    fn tier1_caps_at_two_and_promotes_only_one_real_drops_channel() {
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

        let campaigns = vec![
            make_campaign("c1", Some("g1"), vec![]),
            make_campaign("c2", Some("g2"), vec![]),
        ];

        let mut cfg = WatchingConfig::default();
        cfg.prioritize_watch_streaks = false;

        let alloc = select_watching_slots(&channels, &rt, &[], &campaigns, &cfg);
        assert_eq!(alloc.slot_1.as_deref(), Some("ch_3"));
        assert_eq!(alloc.slot_2.as_deref(), Some("ch_1"));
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
        let campaigns = vec![make_campaign("c1", Some("g1"), vec![])];

        let mut cfg = WatchingConfig::default();
        cfg.prioritize_watch_streaks = true;

        let alloc1 = select_watching_slots(&channels, &rt, &[], &campaigns, &cfg);
        assert_eq!(alloc1.slot_1.as_deref(), Some("ch_1"));
        assert_eq!(alloc1.slot_2.as_deref(), Some("ch_3"));
        assert_eq!(alloc1.watch_streak_loan_channel_id.as_deref(), Some("3"));

        rt.get_mut("3").unwrap().watch_streak_completed_broadcast_id = Some("b_3".into());
        rt.get_mut("3").unwrap().watch_streak_watched_minutes = WATCH_STREAK_LOAN_MINUTES;

        let alloc2 = select_watching_slots(&channels, &rt, &[], &campaigns, &cfg);
        assert_eq!(alloc2.slot_1.as_deref(), Some("ch_1"));
        assert_eq!(alloc2.slot_2.as_deref(), Some("ch_2"));
        assert!(alloc2.watch_streak_loan_channel_id.is_none());
    }

    #[test]
    fn watch_streak_never_interrupts_single_protected_drops_slot() {
        let channels = vec![make_channel("1", 0), make_channel("2", 1)];
        let mut rt = HashMap::new();
        rt.insert("1".into(), make_live("1", true, Some("g1")));
        rt.insert("2".into(), make_live("2", false, None));
        let campaigns = vec![make_campaign("c1", Some("g1"), vec![])];

        let mut cfg = WatchingConfig::default();
        cfg.max_active_watching_slots = 1;
        cfg.prioritize_active_drops = true;
        cfg.prioritize_watch_streaks = true;

        let alloc = select_watching_slots(&channels, &rt, &[], &campaigns, &cfg);
        assert_eq!(alloc.slot_1.as_deref(), Some("ch_1"));
        assert_eq!(alloc.slot_2, None);
        assert!(alloc.watch_streak_loan_channel_id.is_none());
    }

    #[test]
    fn tier2_irc_presence_joins_all_non_paused_channels_including_offline_prioritizing_slots() {
        let mut c4 = make_channel("4", 3);
        c4.set_mode(ChannelMode::ChatOnly);
        let mut c5 = make_channel("5", 4);
        c5.set_mode(ChannelMode::Paused);

        let channels = vec![
            make_channel("1", 0), // offline WatchAndChat
            make_channel("2", 1), // live Slot 1
            make_channel("3", 2), // live waiting #3
            c4,                   // offline ChatOnly
            c5,                   // live Paused (must be excluded)
        ];
        let mut rt = HashMap::new();
        rt.insert("2".into(), make_live("2", false, None));
        rt.insert("3".into(), make_live("3", false, None));
        rt.insert("5".into(), make_live("5", false, None));

        let joined = select_irc_presence_channels(&channels, &rt, Some("ch_2"), None, true, true);
        // Priority order: Slot 1 (ch_2) -> live waiting (ch_3) -> offline ChatOnly (ch_4) -> offline WatchAndChat (ch_1)
        assert_eq!(
            joined,
            vec![
                "ch_2".to_string(),
                "ch_3".to_string(),
                "ch_4".to_string(),
                "ch_1".to_string()
            ]
        );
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
        assert_eq!(alloc.slot_1.as_deref(), Some("ch_2"));
        assert_eq!(alloc.slot_2.as_deref(), Some("ch_3"));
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
        assert_eq!(alloc.slot_1.as_deref(), Some("ch_3"));
        assert_eq!(alloc.slot_2.as_deref(), Some("ch_4"));
    }
}
