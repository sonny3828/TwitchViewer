use std::collections::{HashMap, HashSet};

use crate::models::config::{ChannelConfig, WatchGoalAction, WatchingConfig};
use crate::models::state::ChannelRuntimeState;
use crate::twitch::gql::{ActiveDropCampaign, DropProgressItem};

/// **Couche 1 — Visionnage Actif (Spade `minute-watched`)**:
/// Selects up to `max_active_watching_slots` (default: 2, Twitch channel points limit) live channels.
///
/// Rules:
/// - Only enabled, live channels with a known `broadcast_id` are eligible.
/// - Channels whose `watch_goal` has `NotifyAndSwitch` and is already completed are skipped.
/// - When `prioritize_active_drops` is enabled, **at most 1** Drops-eligible channel is promoted
///   to slot #1 (Twitch only progresses 1 active Drops campaign at a time), and remaining slot(s)
///   are filled strictly by user priority.
pub fn select_watching_slots(
    channels: &[ChannelConfig],
    runtime: &HashMap<String, ChannelRuntimeState>,
    drops: &[DropProgressItem],
    active_campaigns: &[ActiveDropCampaign],
    watching: &WatchingConfig,
) -> HashSet<String> {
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

    let mut eligible: Vec<(usize, bool, String)> = Vec::new();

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

        let is_drop_eligible =
            is_channel_drop_eligible(rt, &active_drop_games, &active_drop_channels);
        eligible.push((ch.priority, is_drop_eligible, ch.channel_id.clone()));
    }

    // Sort all eligible live channels by user priority
    eligible.sort_by_key(|(prio, _, _)| *prio);

    let mut selected: HashSet<String> = HashSet::with_capacity(max_slots);

    // Promote at most 1 highest-priority Drops channel first (1 active Drops campaign at a time)
    if watching.prioritize_active_drops {
        if let Some((_, _, drop_ch_id)) = eligible.iter().find(|(_, is_drop, _)| *is_drop) {
            selected.insert(drop_ch_id.clone());
        }
    }

    // Fill remaining Tier 1 slots strictly by user priority
    for (_, _, ch_id) in eligible {
        if selected.len() >= max_slots {
            break;
        }
        selected.insert(ch_id);
    }

    selected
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

        let cfg = WatchingConfig::default(); // 2 slots + prioritize_active_drops = true

        let selected = select_watching_slots(&channels, &rt, &[], &[], &cfg);
        assert_eq!(selected.len(), 2);
        // 1 highest-priority Drops channel ("3") + 1 highest-priority regular channel ("1")
        assert!(selected.contains("3"));
        assert!(selected.contains("1"));
        assert!(!selected.contains("4"));
    }

    #[test]
    fn tier2_irc_presence_joins_all_enabled_live_channels_without_two_slot_cap() {
        let mut c4 = make_channel("4", 3);
        c4.giveaway_monitor = false; // still joined for third-party bot watchtime!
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
        let selected = select_watching_slots(&channels, &rt, &[], &[], &cfg);
        assert_eq!(selected.len(), 2);
        assert!(!selected.contains("1"));
        assert!(selected.contains("2"));
        assert!(selected.contains("3"));
    }
}
