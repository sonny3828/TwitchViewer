use std::collections::{HashMap, HashSet};

use crate::models::config::{
    ChannelConfig, DropsConflictPolicy, SlotSelectionMode, WatchGoalAction, WatchingConfig,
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
        if !ch.is_enabled() {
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
/// Selects ALL active (`enabled == true`) channels (online AND offline so `!myuptime` starts at 0:00)
/// in strict priority order:
/// 1. Active watching slots (`slot_1`, `slot_2`)
/// 2. Other live active channels
/// 3. Offline active channels
///
/// Paused (`enabled == false`) channels are strictly excluded (`PART`).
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
    let mut tier_offline: Vec<String> = Vec::new();

    for ch in channels {
        if !ch.is_enabled() {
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
            || irc_chat_presence_enabled
            || (giveaways_enabled && ch.giveaway_monitor);

        if !want_irc {
            continue;
        }

        if is_active_slot {
            tier_slots.push(login);
        } else if is_live {
            tier_live.push(login);
        } else {
            tier_offline.push(login);
        }
    }

    tier_slots.sort_by_key(|l| {
        if slot_1.map(|s| s.eq_ignore_ascii_case(l)).unwrap_or(false) {
            0
        } else {
            1
        }
    });

    let mut ordered = Vec::with_capacity(tier_slots.len() + tier_live.len() + tier_offline.len());
    ordered.extend(tier_slots);
    ordered.extend(tier_live);
    ordered.extend(tier_offline);
    ordered
}

/// Result of evaluating whether a live channel is genuinely eligible for an active Twitch Drop campaign.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChannelDropEligibility {
    pub has_active_drops: bool,
    pub campaign_id: Option<String>,
    pub campaign_name: Option<String>,
    pub is_account_connected: bool,
    pub requires_account_link: bool,
    pub account_link_url: Option<String>,
}

/// Evaluates whether a live channel matches a **real active Drop campaign**
/// (checking `allow.isEnabled`, `allow.channels`, `game_id`, `has_drops_tag`, and unclaimed drops).
/// Never marks a channel eligible solely from an arbitrary `"Drops"` stream tag without a real campaign.
pub fn evaluate_channel_drop_eligibility(
    rt: &ChannelRuntimeState,
    drops: &[DropProgressItem],
    active_campaigns: &[ActiveDropCampaign],
) -> ChannelDropEligibility {
    if !rt.is_live {
        return ChannelDropEligibility::default();
    }

    // Track campaigns whose known time-based drops are 100% claimed, or have already progressed/linked
    let mut campaign_has_any_drop: HashSet<&str> = HashSet::new();
    let mut campaign_has_unclaimed_drop: HashSet<&str> = HashSet::new();
    let mut campaign_progressed_or_linked: HashSet<&str> = HashSet::new();
    for d in drops {
        if !d.campaign_id.is_empty() {
            campaign_has_any_drop.insert(d.campaign_id.as_str());
            if !d.is_claimed {
                campaign_has_unclaimed_drop.insert(d.campaign_id.as_str());
            }
            if d.current_minutes > 0 || d.is_claimed || d.is_account_connected {
                campaign_progressed_or_linked.insert(d.campaign_id.as_str());
            }
        }
    }

    let is_campaign_incomplete = |camp_id: &str| -> bool {
        if camp_id.is_empty() || !campaign_has_any_drop.contains(camp_id) {
            true
        } else {
            campaign_has_unclaimed_drop.contains(camp_id)
        }
    };

    let rt_game = rt
        .game_id
        .as_deref()
        .map(str::trim)
        .filter(|g| !g.is_empty() && *g != "0");

    // 1. Check active campaigns (from DropsHighlightService_AvailableDrops + ViewerDropsDashboard)
    for camp in active_campaigns {
        if !camp.is_farmable || camp.is_completed || !is_campaign_incomplete(&camp.id) {
            continue;
        }
        let explicitly_allowed = camp
            .allowed_channel_ids
            .iter()
            .any(|id| id == &rt.channel_id);
        let camp_game = camp
            .game_id
            .as_deref()
            .map(str::trim)
            .filter(|g| !g.is_empty() && *g != "0");

        let matched = if explicitly_allowed {
            // Channel explicitly listed by allow.channels or DropsHighlightService_AvailableDrops
            camp_game.is_none() || camp_game == rt_game
        } else if camp.allowed_channel_ids.is_empty() && camp.allow_is_enabled {
            match camp_game {
                Some(gid) => rt_game == Some(gid) && (rt.has_drops_tag || rt.has_active_drops),
                None => rt.has_drops_tag,
            }
        } else {
            false
        };

        if matched {
            let fallback_name = camp
                .game_name
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| camp.name.clone());
            let requires_link = camp.requires_account_link
                && !camp.is_account_connected
                && !campaign_progressed_or_linked.contains(camp.id.as_str());
            return ChannelDropEligibility {
                has_active_drops: true,
                campaign_id: if camp.id.is_empty() {
                    None
                } else {
                    Some(camp.id.clone())
                },
                campaign_name: if !camp.name.trim().is_empty() {
                    Some(camp.name.clone())
                } else if !fallback_name.trim().is_empty() {
                    Some(fallback_name)
                } else {
                    None
                },
                is_account_connected: camp.is_account_connected,
                requires_account_link: requires_link,
                account_link_url: camp.account_link_url.clone(),
            };
        }
    }

    // 2. Fallback check against unclaimed in-progress DropProgressItems (e.g. inventory-only badge drops)
    for d in drops {
        if d.is_claimed || !d.is_farmable {
            continue;
        }
        let explicitly_allowed = d
            .allowed_channel_ids
            .iter()
            .any(|id| id == &rt.channel_id);
        let drop_game = d
            .game_id
            .as_deref()
            .map(str::trim)
            .filter(|g| !g.is_empty() && *g != "0");

        let matched = if explicitly_allowed {
            drop_game.is_none() || drop_game == rt_game
        } else if d.allowed_channel_ids.is_empty() && d.allow_is_enabled {
            match drop_game {
                Some(gid) => rt_game == Some(gid) && (rt.has_drops_tag || rt.has_active_drops),
                None => rt.has_drops_tag,
            }
        } else {
            false
        };

        if matched {
            let requires_link = d.requires_account_link
                && !d.is_account_connected
                && d.current_minutes == 0
                && !d.is_claimed
                && !campaign_progressed_or_linked.contains(d.campaign_id.as_str());
            return ChannelDropEligibility {
                has_active_drops: true,
                campaign_id: if d.campaign_id.is_empty() {
                    None
                } else {
                    Some(d.campaign_id.clone())
                },
                campaign_name: if !d.campaign_name.trim().is_empty() {
                    Some(d.campaign_name.clone())
                } else {
                    Some(d.benefit_name.clone())
                },
                is_account_connected: d.is_account_connected,
                requires_account_link: requires_link,
                account_link_url: d.account_link_url.clone(),
            };
        }
    }

    ChannelDropEligibility::default()
}

/// Resolution result for Drops focus across Slot 1 and Slot 2.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DropsConflictResolution {
    pub drops_conflict: bool,
    pub selected_drops_channel: Option<String>,
}

/// Computes `drops_conflict` and `selected_drops_channel` across the 2 active watching slots:
/// - Neither slot has active Drops -> `drops_conflict = false`, `selected = None`
/// - Exactly one slot has active Drops -> `drops_conflict = false`, auto-selects that slot
/// - Both slots have active Drops:
///   - If `current_selected` already matches Slot 1 or Slot 2 -> preserve choice (`drops_conflict = false`)
///   - Else if `policy == AutoSlot1` -> auto-select Slot 1 (`drops_conflict = false`)
///   - Else (`policy == Ask`) -> `drops_conflict = true`, `selected = None` (awaiting user decision)
pub fn resolve_drops_conflict(
    slot_1_login: Option<&str>,
    slot_1_has_drops: bool,
    slot_2_login: Option<&str>,
    slot_2_has_drops: bool,
    current_selected: Option<&str>,
    policy: DropsConflictPolicy,
) -> DropsConflictResolution {
    let s1 = slot_1_login.filter(|_| slot_1_has_drops).map(str::to_lowercase);
    let s2 = slot_2_login.filter(|_| slot_2_has_drops).map(str::to_lowercase);

    match (s1, s2) {
        (None, None) => DropsConflictResolution {
            drops_conflict: false,
            selected_drops_channel: None,
        },
        (Some(l1), None) => DropsConflictResolution {
            drops_conflict: false,
            selected_drops_channel: Some(l1),
        },
        (None, Some(l2)) => DropsConflictResolution {
            drops_conflict: false,
            selected_drops_channel: Some(l2),
        },
        (Some(l1), Some(l2)) => {
            if let Some(cur) = current_selected {
                if cur.eq_ignore_ascii_case(&l1) {
                    return DropsConflictResolution {
                        drops_conflict: false,
                        selected_drops_channel: Some(l1),
                    };
                }
                if cur.eq_ignore_ascii_case(&l2) {
                    return DropsConflictResolution {
                        drops_conflict: false,
                        selected_drops_channel: Some(l2),
                    };
                }
            }
            match policy {
                DropsConflictPolicy::AutoSlot1 => DropsConflictResolution {
                    drops_conflict: false,
                    selected_drops_channel: Some(l1),
                },
                DropsConflictPolicy::Ask => DropsConflictResolution {
                    drops_conflict: true,
                    selected_drops_channel: None,
                },
            }
        }
    }
}

/// Spade foreground/background focus decision for a single watching slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpadeFocusDecision {
    pub drops_focus: bool,
    pub hidden: bool,
}

/// Determines `hidden` and `drops_focus` for a Spade `minute-watched` beacon:
/// - On the channel that holds Drops focus (or when only 1 slot has active Drops): `drops_focus = true`, `hidden = false`.
/// - When one slot has active Drops and the other slot does NOT: the non-Drops slot sends `hidden = true`
///   so Twitch strictly sees only ONE foreground stream while the non-Drops slot keeps earning 100% channel points & chests.
/// - When BOTH slots have active Drops simultaneously:
///   - The chosen channel receives `hidden = false`, `drops_focus = true`.
///   - The non-chosen channel receives `hidden = true`, `drops_focus = false` (still earns 100% channel points & chests without conflicting with Drops).
///   - While a conflict is still unresolved (`selected_drops_channel == None`), Slot 2 temporarily sends `hidden = true` so Twitch never sees two conflicting foreground Drops streams.
/// - When NEITHER slot has active Drops: both send `drops_focus = false`, `hidden = false`.
pub fn compute_spade_focus(
    slot_num: u8,
    login: &str,
    slot_has_active_drops: bool,
    other_slot_has_active_drops: bool,
    selected_drops_channel: Option<&str>,
) -> SpadeFocusDecision {
    if !slot_has_active_drops {
        return SpadeFocusDecision {
            drops_focus: false,
            hidden: other_slot_has_active_drops,
        };
    }

    if !other_slot_has_active_drops {
        return SpadeFocusDecision {
            drops_focus: true,
            hidden: false,
        };
    }

    // Both slots have active Drops simultaneously
    match selected_drops_channel {
        Some(chosen) if chosen.eq_ignore_ascii_case(login) => SpadeFocusDecision {
            drops_focus: true,
            hidden: false,
        },
        Some(_) => SpadeFocusDecision {
            drops_focus: false,
            hidden: true,
        },
        None => SpadeFocusDecision {
            drops_focus: false,
            hidden: slot_num == 2,
        },
    }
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
    if rt.has_active_drops || rt.has_drops_tag {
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
            legacy_mode: None,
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
            has_drops_tag: drops,
            has_active_drops: drops,
            game_id: game_id.map(String::from),
            ..Default::default()
        }
    }

    fn make_campaign(id: &str, game_id: Option<&str>, ch_ids: Vec<&str>) -> ActiveDropCampaign {
        ActiveDropCampaign {
            id: id.to_string(),
            name: format!("Campaign {id}"),
            description: None,
            game_id: game_id.map(String::from),
            game_name: None,
            image_url: None,
            account_link_url: None,
            details_url: None,
            campaign_type: crate::twitch::gql::DropCampaignType::Watch,
            is_farmable: true,
            is_completed: false,
            required_subs: None,
            start_at: None,
            end_at: None,
            allowed_channel_ids: ch_ids.into_iter().map(String::from).collect(),
            allowed_channel_logins: Vec::new(),
            allow_is_enabled: true,
            is_account_connected: true,
            requires_account_link: false,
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
    fn paused_channels_never_occupy_slots_or_irc_and_legacy_modes_migrate_cleanly() {
        let mut c2 = make_channel("2", 1);
        c2.legacy_mode = Some("chat_only".into()); // migrates to enabled = true
        let mut c3 = make_channel("3", 2);
        c3.legacy_mode = Some("paused".into()); // migrates to enabled = false

        let channels = vec![make_channel("1", 0), c2, c3, make_channel("4", 3)];
        let mut rt = HashMap::new();
        rt.insert("1".into(), make_live("1", false, None));
        rt.insert("2".into(), make_live("2", false, None));
        rt.insert("3".into(), make_live("3", false, None));
        rt.insert("4".into(), make_live("4", false, None));

        let cfg = WatchingConfig::default();
        let alloc = select_watching_slots(&channels, &rt, &[], &[], &cfg);
        assert_eq!(alloc.slot_1.as_deref(), Some("ch_1"));
        assert_eq!(alloc.slot_2.as_deref(), Some("ch_2"));

        let irc = select_irc_presence_channels(
            &channels,
            &rt,
            alloc.slot_1.as_deref(),
            alloc.slot_2.as_deref(),
            true,
            true,
        );
        assert!(irc.iter().any(|c| c == "ch_1"));
        assert!(irc.iter().any(|c| c == "ch_2"));
        assert!(!irc.iter().any(|c| c == "ch_3")); // Paused excluded!
        assert!(irc.iter().any(|c| c == "ch_4")); // Active non-slot channel joins IRC!
        assert_eq!(&irc[0..2], &["ch_1".to_string(), "ch_2".to_string()]);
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
        let c4 = make_channel("4", 3);
        let mut c5 = make_channel("5", 4);
        c5.enabled = false;

        let channels = vec![
            make_channel("1", 0), // offline active
            make_channel("2", 1), // live Slot 1
            make_channel("3", 2), // live non-slot (CHAT)
            c4,                   // offline active
            c5,                   // live Paused (must be excluded)
        ];
        let mut rt = HashMap::new();
        rt.insert("2".into(), make_live("2", false, None));
        rt.insert("3".into(), make_live("3", false, None));
        rt.insert("5".into(), make_live("5", false, None));

        let joined = select_irc_presence_channels(&channels, &rt, Some("ch_2"), None, true, true);
        // Priority order: Slot 1 (ch_2) -> other live (ch_3) -> offline active (ch_1, ch_4)
        assert_eq!(
            joined,
            vec![
                "ch_2".to_string(),
                "ch_3".to_string(),
                "ch_1".to_string(),
                "ch_4".to_string()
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

    #[test]
    fn resolves_dual_slot_drops_conflict_for_ask_and_auto_slot1_policies() {
        // Neither has drops
        assert_eq!(
            resolve_drops_conflict(Some("a"), false, Some("b"), false, None, DropsConflictPolicy::Ask),
            DropsConflictResolution {
                drops_conflict: false,
                selected_drops_channel: None
            }
        );

        // Only Slot 2 has drops -> auto-selects Slot 2, no conflict
        assert_eq!(
            resolve_drops_conflict(Some("a"), false, Some("b"), true, None, DropsConflictPolicy::Ask),
            DropsConflictResolution {
                drops_conflict: false,
                selected_drops_channel: Some("b".into())
            }
        );

        // Both have drops + Ask policy + no prior choice -> conflict!
        assert_eq!(
            resolve_drops_conflict(Some("a"), true, Some("b"), true, None, DropsConflictPolicy::Ask),
            DropsConflictResolution {
                drops_conflict: true,
                selected_drops_channel: None
            }
        );

        // Both have drops + user already selected "b" -> preserved, no conflict
        assert_eq!(
            resolve_drops_conflict(Some("a"), true, Some("b"), true, Some("b"), DropsConflictPolicy::Ask),
            DropsConflictResolution {
                drops_conflict: false,
                selected_drops_channel: Some("b".into())
            }
        );

        // Both have drops + AutoSlot1 policy -> auto-selects Slot 1, no conflict
        assert_eq!(
            resolve_drops_conflict(Some("a"), true, Some("b"), true, None, DropsConflictPolicy::AutoSlot1),
            DropsConflictResolution {
                drops_conflict: false,
                selected_drops_channel: Some("a".into())
            }
        );

        // Previous choice ("c") left the slots -> new conflict triggered!
        assert_eq!(
            resolve_drops_conflict(Some("a"), true, Some("b"), true, Some("c"), DropsConflictPolicy::Ask),
            DropsConflictResolution {
                drops_conflict: true,
                selected_drops_channel: None
            }
        );
    }

    #[test]
    fn computes_spade_hidden_flag_correctly_for_single_and_dual_drops() {
        // Single Drops slot -> drops_focus=true, hidden=false
        assert_eq!(
            compute_spade_focus(1, "a", true, false, Some("a")),
            SpadeFocusDecision { drops_focus: true, hidden: false }
        );
        // Non-Drops slot while the OTHER slot has active Drops -> hidden=true (still earns 100% points, zero Drops conflict!)
        assert_eq!(
            compute_spade_focus(2, "b", false, true, Some("a")),
            SpadeFocusDecision { drops_focus: false, hidden: true }
        );
        // Non-Drops slot when NEITHER slot has Drops -> hidden=false
        assert_eq!(
            compute_spade_focus(2, "b", false, false, None),
            SpadeFocusDecision { drops_focus: false, hidden: false }
        );
        // Dual Drops conflict resolved in favor of Slot 2 -> Slot 1 hidden=true, Slot 2 hidden=false
        assert_eq!(
            compute_spade_focus(1, "a", true, true, Some("b")),
            SpadeFocusDecision { drops_focus: false, hidden: true }
        );
        assert_eq!(
            compute_spade_focus(2, "b", true, true, Some("b")),
            SpadeFocusDecision { drops_focus: true, hidden: false }
        );
    }

    #[test]
    fn evaluates_channel_drop_eligibility_with_allow_channels_and_account_link() {
        let mut rt = make_live("42", false, Some("490377"));
        rt.has_active_drops = false;
        let mut camp = make_campaign("camp-1", Some("490377"), vec!["42"]);
        camp.name = "Sea of Thieves Drops".into();
        camp.is_account_connected = false;
        camp.requires_account_link = true;
        camp.account_link_url = Some("https://www.seaofthieves.com/twitch-drops".into());

        let match_ok = evaluate_channel_drop_eligibility(&rt, &[], &[camp.clone()]);
        assert!(match_ok.has_active_drops);
        assert_eq!(match_ok.campaign_name.as_deref(), Some("Sea of Thieves Drops"));
        assert!(!match_ok.is_account_connected);
        assert!(match_ok.requires_account_link);

        // Channel not in allow.channels -> not eligible
        let mut rt_other = make_live("99", true, Some("490377"));
        rt_other.has_active_drops = false;
        let match_no = evaluate_channel_drop_eligibility(&rt_other, &[], &[camp]);
        assert!(!match_no.has_active_drops);
    }
}
