use std::time::Duration;

use chrono::{DateTime, Utc};
use rand::Rng;
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{AppError, AppResult};
use crate::storage::secrets::StoredSession;
use crate::twitch::constants::{
    CLIENT_ID_WEB, DEFAULT_USER_AGENT, GQL_MAX_BATCH_SIZE, GQL_URL, HASH_CLAIM_COMMUNITY_POINTS,
    HASH_CLAIM_DROP_REWARDS, HASH_CLAIM_MOMENT, HASH_DROPS_INVENTORY, HASH_JOIN_RAID,
    HASH_VIEWER_DROPS_DASHBOARD,
};

/// Batch size for lightweight Radar live-status queries (no points/drops payload).
const GQL_RADAR_BATCH_SIZE: usize = 30;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RadarLiveBatchItem {
    pub login: String,
    pub display_name: String,
    pub is_live: bool,
    pub title: Option<String>,
    pub game_name: Option<String>,
    pub viewer_count: Option<u64>,
    pub language: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TwitchCategorySuggestion {
    pub id: String,
    pub name: String,
    pub display_name: String,
    pub slug: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RadarCategoryStream {
    pub login: String,
    pub display_name: String,
    pub title: String,
    pub viewer_count: u64,
    pub language: Option<String>,
    pub game_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TwitchUserProfile {
    pub id: String,
    pub login: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelGqlSnapshot {
    pub channel_id: String,
    pub login: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub is_live: bool,
    pub broadcast_id: Option<String>,
    pub title: Option<String>,
    pub game_id: Option<String>,
    pub game_name: Option<String>,
    pub viewer_count: Option<u64>,
    pub has_drops_tag: bool,
    pub points_balance: Option<u64>,
    pub available_claim_id: Option<String>,
    pub is_subscribed: bool,
    pub sub_tier: Option<u8>,
}

#[derive(Debug, Clone)]
pub struct ActiveChannelPointsItem {
    pub channel_id: String,
    pub login: String,
    pub balance: Option<u64>,
    pub available_claim_id: Option<String>,
    pub is_subscribed: bool,
    pub sub_tier: Option<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DropProgressItem {
    pub drop_id: String,
    pub drop_instance_id: Option<String>,
    pub campaign_id: String,
    pub campaign_name: String,
    pub game_id: Option<String>,
    pub game_name: String,
    pub benefit_name: String,
    pub image_url: Option<String>,
    pub current_minutes: u32,
    pub required_minutes: u32,
    pub is_claimed: bool,
    pub end_at: Option<DateTime<Utc>>,
    pub allowed_channel_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveDropCampaign {
    pub id: String,
    pub name: String,
    pub game_id: Option<String>,
    pub game_name: String,
    pub end_at: Option<DateTime<Utc>>,
    pub allowed_channel_ids: Vec<String>,
}

#[derive(Clone)]
pub struct TwitchGqlClient {
    http: Client,
}

impl TwitchGqlClient {
    pub fn new(http: Client) -> Self {
        Self { http }
    }

    pub fn build_http_client() -> AppResult<Client> {
        let client = Client::builder()
            .user_agent(DEFAULT_USER_AGENT)
            .gzip(true)
            .pool_max_idle_per_host(4)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(20))
            .build()?;
        Ok(client)
    }

    /// Resolves a Twitch login to its channel ID, display name, and avatar URL.
    pub async fn fetch_user_by_login(
        &self,
        session: &StoredSession,
        login: &str,
    ) -> AppResult<TwitchUserProfile> {
        let clean = login.trim().to_lowercase();
        let query = r#"query($login: String!) {
            user(login: $login) {
                id
                login
                displayName
                profileImageURL(width: 70)
            }
        }"#;

        let payload = json!({
            "query": query,
            "variables": { "login": clean }
        });

        let data = self.post_single(session, &payload).await?;
        let user = data
            .get("data")
            .and_then(|d| d.get("user"))
            .filter(|u| !u.is_null())
            .ok_or_else(|| AppError::Twitch(format!("Chaîne Twitch introuvable : '{clean}'")))?;

        Ok(TwitchUserProfile {
            id: str_field(user, "id").unwrap_or_default(),
            login: str_field(user, "login").unwrap_or(clean),
            display_name: str_field(user, "displayName").unwrap_or_default(),
            avatar_url: str_field(user, "profileImageURL"),
        })
    }

    /// Fetches live status, metadata, drops tag, available bonus chest, and channel points balance
    /// for ALL channels (including offline channels!) in batched GraphQL HTTP POSTs (up to 25 per POST).
    pub async fn fetch_channels_batch(
        &self,
        session: &StoredSession,
        logins: &[String],
    ) -> AppResult<Vec<ChannelGqlSnapshot>> {
        if logins.is_empty() {
            return Ok(Vec::new());
        }

        let query = r#"query($login: String!) {
            user(login: $login) {
                id
                login
                displayName
                profileImageURL(width: 70)
                stream {
                    id
                    title
                    viewersCount
                    type
                    game {
                        id
                        name
                    }
                    freeformTags {
                        name
                    }
                }
                self {
                    subscriptionBenefit {
                        tier
                    }
                }
                channel {
                    self {
                        communityPoints {
                            balance
                            availableClaim {
                                id
                            }
                            activeMultipliers {
                                factor
                                reasonCode
                            }
                        }
                    }
                }
            }
        }"#;

        let mut results = Vec::with_capacity(logins.len());

        for chunk in logins.chunks(GQL_MAX_BATCH_SIZE) {
            let ops: Vec<Value> = chunk
                .iter()
                .map(|login| {
                    json!({
                        "query": query,
                        "variables": { "login": login.to_lowercase() }
                    })
                })
                .collect();

            let responses = self.post_batch(session, &ops).await?;

            for resp in responses {
                let Some(user) = resp
                    .get("data")
                    .and_then(|d| d.get("user"))
                    .filter(|u| !u.is_null())
                else {
                    continue;
                };

                let id = match str_field(user, "id") {
                    Some(v) if !v.is_empty() => v,
                    _ => continue,
                };
                let login = str_field(user, "login").unwrap_or_default().to_lowercase();
                let display_name = str_field(user, "displayName").unwrap_or_else(|| login.clone());
                let avatar_url = str_field(user, "profileImageURL");

                let stream = user.get("stream").filter(|s| !s.is_null());
                let is_live = stream
                    .and_then(|s| str_field(s, "type"))
                    .map(|t| t.eq_ignore_ascii_case("live"))
                    .unwrap_or_else(|| stream.is_some());

                let broadcast_id = stream.and_then(|s| str_field(s, "id"));
                let title = stream.and_then(|s| str_field(s, "title"));
                let viewer_count = stream
                    .and_then(|s| s.get("viewersCount"))
                    .and_then(Value::as_u64);
                let game = stream
                    .and_then(|s| s.get("game"))
                    .filter(|g| !g.is_null());
                let game_id = game.and_then(|g| str_field(g, "id"));
                let game_name = game.and_then(|g| str_field(g, "name"));

                let has_drops_tag = stream
                    .and_then(|s| s.get("freeformTags"))
                    .and_then(Value::as_array)
                    .map(|tags| {
                        tags.iter().any(|t| {
                            str_field(t, "name")
                                .map(|n| n.to_lowercase().contains("drop"))
                                .unwrap_or(false)
                        })
                    })
                    .unwrap_or(false);

                let cp = user
                    .get("channel")
                    .and_then(|c| c.get("self"))
                    .and_then(|s| s.get("communityPoints"));

                let points_balance = cp.and_then(|c| c.get("balance")).and_then(Value::as_u64);
                let available_claim_id = cp
                    .and_then(|c| c.get("availableClaim"))
                    .and_then(|a| str_field(a, "id"));
                let (is_subscribed, sub_tier) = parse_subscription_from_user_gql(user);

                results.push(ChannelGqlSnapshot {
                    channel_id: id,
                    login,
                    display_name,
                    avatar_url,
                    is_live,
                    broadcast_id,
                    title,
                    game_id,
                    game_name,
                    viewer_count,
                    has_drops_tag,
                    points_balance,
                    available_claim_id,
                    is_subscribed,
                    sub_tier,
                });
            }
        }

        Ok(results)
    }

    /// Lightweight batched GQL fallback polling ONLY active watching channels (~1-2 ops)
    /// to detect available bonus chests (`availableClaim.id`) and refresh points balance
    /// every 2–3 minutes even if Hermes misses a push frame.
    pub async fn fetch_active_channel_points_context(
        &self,
        session: &StoredSession,
        logins: &[String],
    ) -> AppResult<Vec<ActiveChannelPointsItem>> {
        if logins.is_empty() {
            return Ok(Vec::new());
        }

        let query = r#"query ChannelPointsContext($login: String!) {
            user(login: $login) {
                id
                login
                self {
                    subscriptionBenefit {
                        tier
                    }
                }
                channel {
                    self {
                        communityPoints {
                            balance
                            availableClaim {
                                id
                            }
                            activeMultipliers {
                                factor
                                reasonCode
                            }
                        }
                    }
                }
            }
        }"#;

        let ops: Vec<Value> = logins
            .iter()
            .map(|login| {
                json!({
                    "operationName": "ChannelPointsContext",
                    "query": query,
                    "variables": { "login": login.to_lowercase() }
                })
            })
            .collect();

        let responses = self.post_batch(session, &ops).await?;
        let mut out = Vec::with_capacity(responses.len());

        for resp in responses {
            let Some(user) = resp
                .get("data")
                .and_then(|d| d.get("user"))
                .filter(|u| !u.is_null())
            else {
                continue;
            };
            let Some(id) = str_field(user, "id").filter(|s| !s.is_empty()) else {
                continue;
            };
            let login = str_field(user, "login").unwrap_or_default().to_lowercase();
            let cp = user
                .get("channel")
                .and_then(|c| c.get("self"))
                .and_then(|s| s.get("communityPoints"));
            let balance = cp.and_then(|c| c.get("balance")).and_then(Value::as_u64);
            let available_claim_id = cp
                .and_then(|c| c.get("availableClaim"))
                .and_then(|a| str_field(a, "id"));
            let (is_subscribed, sub_tier) = parse_subscription_from_user_gql(user);
            out.push(ActiveChannelPointsItem {
                channel_id: id,
                login,
                balance,
                available_claim_id,
                is_subscribed,
                sub_tier,
            });
        }

        Ok(out)
    }

    /// Claims a channel points bonus chest (+50 pts).
    /// Uses persisted query first, with automatic fallback to an inline GraphQL mutation
    /// if Twitch rotates the persisted query hash.
    pub async fn claim_community_points(
        &self,
        session: &StoredSession,
        channel_id: &str,
        claim_id: &str,
    ) -> AppResult<Option<u64>> {
        let persisted_payload = json!({
            "operationName": "ClaimCommunityPoints",
            "variables": {
                "input": {
                    "channelID": channel_id,
                    "claimID": claim_id
                }
            },
            "extensions": {
                "persistedQuery": {
                    "version": 1,
                    "sha256Hash": HASH_CLAIM_COMMUNITY_POINTS
                }
            }
        });

        let mut data = self.post_single(session, &persisted_payload).await?;

        let persisted_not_found = data
            .get("errors")
            .and_then(Value::as_array)
            .map(|errs| {
                errs.iter().any(|e| {
                    e.get("message")
                        .and_then(Value::as_str)
                        .map(|m| m.contains("PersistedQueryNotFound"))
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false);

        if persisted_not_found {
            tracing::warn!("ClaimCommunityPoints persisted hash rejected; falling back to inline GraphQL mutation.");
            let inline_payload = json!({
                "operationName": "ClaimCommunityPoints",
                "query": r#"mutation ClaimCommunityPoints($input: ClaimCommunityPointsInput!) {
                    claimCommunityPoints(input: $input) {
                        currentPoints
                        error {
                            code
                        }
                    }
                }"#,
                "variables": {
                    "input": {
                        "channelID": channel_id,
                        "claimID": claim_id
                    }
                }
            });
            data = self.post_single(session, &inline_payload).await?;
        }

        if let Some(err) = data
            .pointer("/data/claimCommunityPoints/error/code")
            .and_then(Value::as_str)
        {
            return Err(AppError::Twitch(format!(
                "ClaimCommunityPoints refusé : {err}"
            )));
        }
        if let Some(errors) = data.get("errors").and_then(Value::as_array) {
            if !errors.is_empty() {
                return Err(AppError::Twitch(format!(
                    "Erreur GQL ClaimCommunityPoints : {:?}",
                    errors
                )));
            }
        }

        let new_balance = data
            .pointer("/data/claimCommunityPoints/currentPoints")
            .and_then(Value::as_u64);
        Ok(new_balance)
    }

    /// Fetches the user's current Twitch Drops inventory (in-progress and claimable drops).
    pub async fn fetch_drops_inventory(
        &self,
        session: &StoredSession,
    ) -> AppResult<Vec<DropProgressItem>> {
        let payload = json!({
            "operationName": "Inventory",
            "variables": {
                "fetchRewardCampaigns": false
            },
            "extensions": {
                "persistedQuery": {
                    "version": 1,
                    "sha256Hash": HASH_DROPS_INVENTORY
                }
            }
        });

        let data = self.post_single(session, &payload).await?;
        let mut items = Vec::new();

        let campaigns = data
            .pointer("/data/currentUser/inventory/dropCampaignsInProgress")
            .and_then(Value::as_array);

        if let Some(campaigns) = campaigns {
            for camp in campaigns {
                let campaign_id = str_field(camp, "id").unwrap_or_default();
                let campaign_name = str_field(camp, "name").unwrap_or_default();
                let game_id = camp.pointer("/game/id").and_then(Value::as_str).map(String::from);
                let game_name = camp
                    .pointer("/game/displayName")
                    .or_else(|| camp.pointer("/game/name"))
                    .and_then(Value::as_str)
                    .unwrap_or("Jeu inconnu")
                    .to_string();
                let end_at = str_field(camp, "endAt")
                    .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
                    .map(|dt| dt.with_timezone(&Utc));

                let allowed_channel_ids: Vec<String> = camp
                    .pointer("/allow/channels")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|c| str_field(c, "id"))
                            .collect()
                    })
                    .unwrap_or_default();

                if let Some(drops) = camp.get("timeBasedDrops").and_then(Value::as_array) {
                    for drop in drops {
                        let drop_id = str_field(drop, "id").unwrap_or_default();
                        let required_minutes = drop
                            .get("requiredMinutesWatched")
                            .and_then(Value::as_u64)
                            .unwrap_or(0) as u32;
                        let current_minutes = drop
                            .pointer("/self/currentMinutesWatched")
                            .and_then(Value::as_u64)
                            .unwrap_or(0) as u32;
                        let is_claimed = drop
                            .pointer("/self/isClaimed")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let drop_instance_id = drop
                            .pointer("/self/dropInstanceID")
                            .and_then(Value::as_str)
                            .map(String::from);

                        let benefit = drop
                            .get("benefitEdges")
                            .and_then(Value::as_array)
                            .and_then(|arr| arr.first())
                            .and_then(|e| e.get("benefit"));
                        let benefit_name = benefit
                            .and_then(|b| str_field(b, "name"))
                            .or_else(|| str_field(drop, "name"))
                            .unwrap_or_else(|| "Twitch Drop".to_string());
                        let image_url = benefit.and_then(|b| str_field(b, "imageAssetURL"));

                        items.push(DropProgressItem {
                            drop_id,
                            drop_instance_id,
                            campaign_id: campaign_id.clone(),
                            campaign_name: campaign_name.clone(),
                            game_id: game_id.clone(),
                            game_name: game_name.clone(),
                            benefit_name,
                            image_url,
                            current_minutes,
                            required_minutes,
                            is_claimed,
                            end_at,
                            allowed_channel_ids: allowed_channel_ids.clone(),
                        });
                    }
                }
            }
        }

        Ok(items)
    }

    /// Fetches currently active Drop campaigns from Twitch Drops Dashboard.
    pub async fn fetch_active_drop_campaigns(
        &self,
        session: &StoredSession,
    ) -> AppResult<Vec<ActiveDropCampaign>> {
        let payload = json!({
            "operationName": "ViewerDropsDashboard",
            "variables": {
                "fetchRewardCampaigns": false
            },
            "extensions": {
                "persistedQuery": {
                    "version": 1,
                    "sha256Hash": HASH_VIEWER_DROPS_DASHBOARD
                }
            }
        });

        let data = self.post_single(session, &payload).await?;
        let mut out = Vec::new();
        if let Some(campaigns) = data
            .pointer("/data/currentUser/dropCampaigns")
            .and_then(Value::as_array)
        {
            for camp in campaigns {
                let status = str_field(camp, "status").unwrap_or_default();
                if !status.eq_ignore_ascii_case("ACTIVE") {
                    continue;
                }
                let id = str_field(camp, "id").unwrap_or_default();
                let name = str_field(camp, "name").unwrap_or_default();
                let game_id = camp.pointer("/game/id").and_then(Value::as_str).map(String::from);
                let game_name = camp
                    .pointer("/game/displayName")
                    .or_else(|| camp.pointer("/game/name"))
                    .and_then(Value::as_str)
                    .unwrap_or("Jeu inconnu")
                    .to_string();
                let end_at = str_field(camp, "endAt")
                    .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
                    .map(|dt| dt.with_timezone(&Utc));

                out.push(ActiveDropCampaign {
                    id,
                    name,
                    game_id,
                    game_name,
                    end_at,
                    allowed_channel_ids: Vec::new(),
                });
            }
        }
        Ok(out)
    }

    /// Claims a completed Twitch Drop reward using its `dropInstanceID`.
    pub async fn claim_drop_reward(
        &self,
        session: &StoredSession,
        drop_instance_id: &str,
    ) -> AppResult<bool> {
        let payload = json!({
            "operationName": "DropsPage_ClaimDropRewards",
            "variables": {
                "input": {
                    "dropInstanceID": drop_instance_id
                }
            },
            "extensions": {
                "persistedQuery": {
                    "version": 1,
                    "sha256Hash": HASH_CLAIM_DROP_REWARDS
                }
            }
        });

        let data = self.post_single(session, &payload).await?;
        if let Some(errors) = data.get("errors").and_then(Value::as_array) {
            if !errors.is_empty() {
                return Err(AppError::Twitch(format!(
                    "Échec réclamation Drop : {:?}",
                    errors
                )));
            }
        }
        let status = data
            .pointer("/data/claimDropRewards/status")
            .and_then(Value::as_str)
            .unwrap_or("ELIGIBLE_FOR_ALL");
        Ok(status == "ELIGIBLE_FOR_ALL" || status == "DROP_INSTANCE_ALREADY_CLAIMED")
    }

    /// Participates in an active channel raid via `JoinRaid`.
    /// Tries the persisted query hash first, then falls back to an inline GraphQL mutation
    /// if the persisted query fails (`PersistedQueryNotFound` / `PersistedQueryNotSupported`
    /// or empty `data`), and surfaces any GraphQL error cleanly.
    pub async fn join_raid(&self, session: &StoredSession, raid_id: &str) -> AppResult<()> {
        let raid_id = raid_id.trim();
        if raid_id.is_empty() {
            return Err(AppError::Twitch("JoinRaid: missing raidID".to_string()));
        }

        let persisted_payload = json!({
            "operationName": "JoinRaid",
            "variables": {
                "input": {
                    "raidID": raid_id
                }
            },
            "extensions": {
                "persistedQuery": {
                    "version": 1,
                    "sha256Hash": HASH_JOIN_RAID
                }
            }
        });

        let mut data = self.post_single(session, &persisted_payload).await?;

        let persisted_failed = data
            .get("errors")
            .and_then(Value::as_array)
            .map(|errs| {
                errs.iter().any(|e| {
                    e.get("message")
                        .and_then(Value::as_str)
                        .map(|m| {
                            m.contains("PersistedQueryNotFound")
                                || m.contains("PersistedQueryNotSupported")
                        })
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false);

        let empty_data_no_errors = data.get("errors").is_none()
            && data
                .pointer("/data/joinRaid")
                .is_none();

        if persisted_failed || empty_data_no_errors {
            tracing::warn!(
                "JoinRaid persisted query rejected or returned empty data; falling back to inline GraphQL mutation."
            );
            let inline_payload = json!({
                "operationName": "JoinRaid",
                "query": r#"mutation JoinRaid($input: JoinRaidInput!) {
                    joinRaid(input: $input) {
                        __typename
                    }
                }"#,
                "variables": {
                    "input": {
                        "raidID": raid_id
                    }
                }
            });
            data = self.post_single(session, &inline_payload).await?;
        }

        if let Some(errors) = data.get("errors").and_then(Value::as_array) {
            if !errors.is_empty() {
                let messages: Vec<&str> = errors
                    .iter()
                    .filter_map(|e| e.get("message").and_then(Value::as_str))
                    .collect();
                let summary = if messages.is_empty() {
                    format!("{errors:?}")
                } else {
                    messages.join("; ")
                };
                return Err(AppError::Twitch(format!("JoinRaid: {summary}")));
            }
        }

        if data.pointer("/data/joinRaid").is_none()
            || data.pointer("/data/joinRaid").is_some_and(Value::is_null)
        {
            return Err(AppError::Twitch(
                "JoinRaid returned an empty/null payload".to_string(),
            ));
        }

        Ok(())
    }

    /// Claims a channel Community Moment.
    pub async fn claim_moment(&self, session: &StoredSession, moment_id: &str) -> AppResult<()> {
        let payload = json!({
            "operationName": "CommunityMomentCallout_Claim",
            "variables": {
                "input": {
                    "momentID": moment_id
                }
            },
            "extensions": {
                "persistedQuery": {
                    "version": 1,
                    "sha256Hash": HASH_CLAIM_MOMENT
                }
            }
        });
        let _ = self.post_single(session, &payload).await?;
        Ok(())
    }

    /// Lightweight public batched live-status check for Radar personal lists (chunks of 30).
    /// Uses zero OAuth credentials and fetches ZERO channel points data.
    pub async fn fetch_radar_channels_live_batch(
        &self,
        logins: &[String],
    ) -> AppResult<Vec<RadarLiveBatchItem>> {
        if logins.is_empty() {
            return Ok(Vec::new());
        }

        let query = r#"query($login: String!) {
            user(login: $login) {
                login
                displayName
                stream {
                    id
                    title
                    viewersCount
                    language
                    game {
                        name
                    }
                }
            }
        }"#;

        let mut results = Vec::with_capacity(logins.len());

        for chunk in logins.chunks(GQL_RADAR_BATCH_SIZE) {
            let ops: Vec<Value> = chunk
                .iter()
                .map(|login| {
                    json!({
                        "query": query,
                        "variables": { "login": login.to_lowercase() }
                    })
                })
                .collect();

            let body = Value::Array(ops);
            let val = self.send_public_with_backoff(&body).await?;
            let responses = match val {
                Value::Array(arr) => arr,
                other => vec![other],
            };

            for (idx, resp) in responses.into_iter().enumerate() {
                let fallback_login = chunk
                    .get(idx)
                    .map(|s| s.to_lowercase())
                    .unwrap_or_default();
                let Some(user) = resp
                    .get("data")
                    .and_then(|d| d.get("user"))
                    .filter(|u| !u.is_null())
                else {
                    if !fallback_login.is_empty() {
                        results.push(RadarLiveBatchItem {
                            display_name: fallback_login.clone(),
                            login: fallback_login,
                            is_live: false,
                            title: None,
                            game_name: None,
                            viewer_count: None,
                            language: None,
                        });
                    }
                    continue;
                };

                let login = str_field(user, "login")
                    .map(|s| s.to_lowercase())
                    .unwrap_or(fallback_login);
                let display_name = str_field(user, "displayName").unwrap_or_else(|| login.clone());
                let stream = user.get("stream").filter(|s| !s.is_null());
                let is_live = stream.is_some();

                results.push(RadarLiveBatchItem {
                    login,
                    display_name,
                    is_live,
                    title: stream.and_then(|s| str_field(s, "title")),
                    game_name: stream
                        .and_then(|s| s.pointer("/game/name"))
                        .and_then(Value::as_str)
                        .map(String::from),
                    viewer_count: stream
                        .and_then(|s| s.get("viewersCount"))
                        .and_then(Value::as_u64),
                    language: stream.and_then(|s| str_field(s, "language")),
                });
            }
        }

        Ok(results)
    }

    /// Searches Twitch game/category names anonymously for the Radar category picker.
    pub async fn search_twitch_categories(
        &self,
        query: &str,
    ) -> AppResult<Vec<TwitchCategorySuggestion>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }

        let gql = r#"query($q: String!) {
            searchCategories(query: $q, first: 8) {
                edges {
                    node {
                        id
                        name
                        displayName
                        slug
                    }
                }
            }
        }"#;
        let payload = json!({
            "query": gql,
            "variables": { "q": trimmed }
        });

        let data = self.send_public_with_backoff(&payload).await?;
        let mut out = Vec::new();
        if let Some(edges) = data
            .pointer("/data/searchCategories/edges")
            .and_then(Value::as_array)
        {
            for edge in edges {
                let Some(node) = edge.get("node").filter(|n| !n.is_null()) else {
                    continue;
                };
                let id = str_field(node, "id").unwrap_or_default();
                let name = str_field(node, "name").unwrap_or_default();
                let display_name = str_field(node, "displayName").unwrap_or_else(|| name.clone());
                let slug = str_field(node, "slug");
                if !name.is_empty() {
                    out.push(TwitchCategorySuggestion {
                        id,
                        name,
                        display_name,
                        slug,
                    });
                }
            }
        }

        // Exact fallback via `game(name:)` if search returned nothing
        if out.is_empty() {
            let exact_payload = json!({
                "query": r#"query($name: String!) { game(name: $name) { id name displayName } }"#,
                "variables": { "name": trimmed }
            });
            if let Ok(exact_data) = self.send_public_with_backoff(&exact_payload).await {
                if let Some(game) = exact_data
                    .pointer("/data/game")
                    .filter(|g| !g.is_null())
                {
                    let name = str_field(game, "name").unwrap_or_else(|| trimmed.to_string());
                    let display_name =
                        str_field(game, "displayName").unwrap_or_else(|| name.clone());
                    out.push(TwitchCategorySuggestion {
                        id: str_field(game, "id").unwrap_or_default(),
                        name,
                        display_name,
                        slug: None,
                    });
                }
            }
        }

        Ok(out)
    }

    /// Fetches live streams in a Twitch game category sorted by viewer count (public GQL, cursor paginated).
    pub async fn fetch_category_live_streams(
        &self,
        game_name: &str,
        min_viewers: u64,
        max_pages: usize,
    ) -> AppResult<Vec<RadarCategoryStream>> {
        let query = r#"query($name: String!, $first: Int!, $after: Cursor) {
            game(name: $name) {
                id
                name
                displayName
                streams(first: $first, after: $after, options: { sort: VIEWER_COUNT }) {
                    pageInfo {
                        hasNextPage
                    }
                    edges {
                        cursor
                        node {
                            id
                            title
                            viewersCount
                            language
                            broadcaster {
                                login
                                displayName
                            }
                        }
                    }
                }
            }
        }"#;

        let mut streams = Vec::new();
        let mut cursor: Option<String> = None;
        let pages = max_pages.clamp(1, 5);

        for _ in 0..pages {
            let payload = json!({
                "query": query,
                "variables": {
                    "name": game_name,
                    "first": 50,
                    "after": cursor
                }
            });

            let data = self.send_public_with_backoff(&payload).await?;
            let Some(game) = data.pointer("/data/game").filter(|g| !g.is_null()) else {
                if streams.is_empty() {
                    return Err(AppError::Twitch(format!(
                        "Category not found on Twitch: {game_name}"
                    )));
                }
                break;
            };

            let canonical_name = str_field(game, "displayName")
                .or_else(|| str_field(game, "name"))
                .unwrap_or_else(|| game_name.to_string());

            let edges = game
                .pointer("/streams/edges")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();

            if edges.is_empty() {
                break;
            }

            let mut lowest_viewers_on_page = u64::MAX;
            for edge in &edges {
                if let Some(c) = str_field(edge, "cursor") {
                    cursor = Some(c);
                }
                let Some(node) = edge.get("node").filter(|n| !n.is_null()) else {
                    continue;
                };
                let login = node
                    .pointer("/broadcaster/login")
                    .and_then(Value::as_str)
                    .map(|s| s.to_lowercase())
                    .unwrap_or_default();
                if login.is_empty() {
                    continue;
                }
                let display_name = node
                    .pointer("/broadcaster/displayName")
                    .and_then(Value::as_str)
                    .map(String::from)
                    .unwrap_or_else(|| login.clone());
                let title = str_field(node, "title").unwrap_or_default();
                let viewer_count = node
                    .get("viewersCount")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                lowest_viewers_on_page = lowest_viewers_on_page.min(viewer_count);
                let language = str_field(node, "language");

                streams.push(RadarCategoryStream {
                    login,
                    display_name,
                    title,
                    viewer_count,
                    language,
                    game_name: canonical_name.clone(),
                });
            }

            let has_next = game
                .pointer("/streams/pageInfo/hasNextPage")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !has_next || cursor.is_none() || (min_viewers > 0 && lowest_viewers_on_page < min_viewers)
            {
                break;
            }
        }

        Ok(streams)
    }

    /// Sends an anonymous public GraphQL request using Twitch's public Web Client-ID (no OAuth token).
    async fn send_public_with_backoff(&self, body: &Value) -> AppResult<Value> {
        let max_attempts = 3u32;
        let mut last_err: Option<AppError> = None;

        for attempt in 0..max_attempts {
            let resp = self
                .http
                .post(GQL_URL)
                .header("Client-Id", CLIENT_ID_WEB)
                .json(body)
                .send()
                .await;

            match resp {
                Ok(r) if r.status().is_success() => {
                    return Ok(r.json::<Value>().await?);
                }
                Ok(r) if r.status() == StatusCode::TOO_MANY_REQUESTS || r.status().is_server_error() => {
                    let status = r.status();
                    let retry_after = r
                        .headers()
                        .get("retry-after")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| s.parse::<u64>().ok());
                    let delay = compute_backoff_ms(attempt, retry_after);
                    last_err = Some(AppError::Twitch(format!("Twitch public GQL HTTP {status}")));
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                }
                Ok(r) => {
                    let status = r.status();
                    let text = r.text().await.unwrap_or_default();
                    return Err(AppError::Twitch(format!(
                        "Twitch public GQL error ({status}): {text}"
                    )));
                }
                Err(err) => {
                    let delay = compute_backoff_ms(attempt, None);
                    last_err = Some(AppError::Http(err));
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                }
            }
        }

        Err(last_err.unwrap_or_else(|| AppError::Twitch("Public GQL request failed".to_string())))
    }

    async fn post_single(&self, session: &StoredSession, body: &Value) -> AppResult<Value> {
        let val = self.send_with_backoff(session, body).await?;
        Ok(val)
    }

    async fn post_batch(&self, session: &StoredSession, ops: &[Value]) -> AppResult<Vec<Value>> {
        let body = Value::Array(ops.to_vec());
        let val = self.send_with_backoff(session, &body).await?;
        match val {
            Value::Array(arr) => Ok(arr),
            other => Ok(vec![other]),
        }
    }

    /// Sends a GraphQL request with exponential backoff + jitter on 429, 5xx, or transient network errors.
    async fn send_with_backoff(&self, session: &StoredSession, body: &Value) -> AppResult<Value> {
        let max_attempts = 4u32;
        let mut last_err: Option<AppError> = None;

        for attempt in 0..max_attempts {
            let resp = self
                .http
                .post(GQL_URL)
                .header("Client-Id", &session.client_id)
                .header("Authorization", format!("OAuth {}", session.access_token))
                .json(body)
                .send()
                .await;

            match resp {
                Ok(r) if r.status().is_success() => {
                    return Ok(r.json::<Value>().await?);
                }
                Ok(r) if r.status() == StatusCode::UNAUTHORIZED => {
                    return Err(AppError::Auth(
                        "Token OAuth rejeté par Twitch GQL (401 Unauthorized).".to_string(),
                    ));
                }
                Ok(r) if r.status() == StatusCode::TOO_MANY_REQUESTS || r.status().is_server_error() => {
                    let status = r.status();
                    let retry_after = r
                        .headers()
                        .get("retry-after")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| s.parse::<u64>().ok());
                    let delay = compute_backoff_ms(attempt, retry_after);
                    tracing::warn!(
                        "Twitch GQL returned {} (attempt {}/{}), backing off {}ms",
                        status,
                        attempt + 1,
                        max_attempts,
                        delay
                    );
                    last_err = Some(AppError::Twitch(format!("Twitch GQL HTTP {status}")));
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                }
                Ok(r) => {
                    let status = r.status();
                    let text = r.text().await.unwrap_or_default();
                    return Err(AppError::Twitch(format!(
                        "Erreur Twitch GQL ({status}) : {text}"
                    )));
                }
                Err(err) => {
                    let delay = compute_backoff_ms(attempt, None);
                    tracing::warn!(
                        "Twitch GQL network error (attempt {}/{}): {}, retrying in {}ms",
                        attempt + 1,
                        max_attempts,
                        err,
                        delay
                    );
                    last_err = Some(AppError::Http(err));
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                }
            }
        }

        Err(last_err.unwrap_or_else(|| AppError::Twitch("Échec requête GQL".to_string())))
    }
}

fn compute_backoff_ms(attempt: u32, retry_after_secs: Option<u64>) -> u64 {
    if let Some(secs) = retry_after_secs {
        return (secs.min(60)) * 1000;
    }
    let base = 750u64.saturating_mul(1u64 << attempt.min(5));
    let jitter: u64 = rand::thread_rng().gen_range(0..=400);
    (base + jitter).min(30_000)
}

fn str_field(obj: &Value, key: &str) -> Option<String> {
    obj.get(key).and_then(Value::as_str).map(String::from)
}

/// Extracts `(is_subscribed, sub_tier)` from a Twitch GraphQL `user` node.
/// Checks `user.self.subscriptionBenefit.tier` ("1000" -> T1, "2000" -> T2, "3000" -> T3)
/// and falls back / cross-checks `channel.self.communityPoints.activeMultipliers`.
pub fn parse_subscription_from_user_gql(user: &Value) -> (bool, Option<u8>) {
    if let Some(benefit) = user
        .pointer("/self/subscriptionBenefit")
        .filter(|v| !v.is_null())
    {
        let tier = benefit
            .get("tier")
            .and_then(Value::as_str)
            .and_then(parse_sub_tier_code);
        return (true, tier);
    }

    if let Some(multipliers) = user
        .pointer("/channel/self/communityPoints/activeMultipliers")
        .and_then(Value::as_array)
    {
        let mut best_tier: Option<u8> = None;
        for m in multipliers {
            let reason = m
                .get("reasonCode")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_uppercase();
            let factor = m.get("factor").and_then(Value::as_f64).unwrap_or(0.0);

            let detected = if reason.contains("SUB_T3") || (reason.contains("SUB") && factor >= 0.95)
            {
                Some(3)
            } else if reason.contains("SUB_T2") || (reason.contains("SUB") && factor >= 0.35) {
                Some(2)
            } else if reason.contains("SUB_T1") || (reason.contains("SUB") && factor >= 0.15) {
                Some(1)
            } else {
                None
            };

            if let Some(t) = detected {
                best_tier = Some(best_tier.map_or(t, |cur| cur.max(t)));
            }
        }
        if best_tier.is_some() {
            return (true, best_tier);
        }
    }

    (false, None)
}

fn parse_sub_tier_code(code: &str) -> Option<u8> {
    match code.trim() {
        "1000" | "1" => Some(1),
        "2000" | "2" => Some(2),
        "3000" | "3" => Some(3),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_respects_retry_after_and_caps() {
        assert_eq!(compute_backoff_ms(0, Some(5)), 5000);
        assert_eq!(compute_backoff_ms(0, Some(999)), 60_000);
        let d0 = compute_backoff_ms(0, None);
        let d2 = compute_backoff_ms(2, None);
        assert!(d0 >= 750 && d0 <= 1150);
        assert!(d2 >= 3000 && d2 <= 3400);
    }

    #[test]
    fn parses_subscription_tier_from_gql_benefit_and_multipliers() {
        let u_t1 = json!({ "self": { "subscriptionBenefit": { "tier": "1000" } } });
        assert_eq!(parse_subscription_from_user_gql(&u_t1), (true, Some(1)));

        let u_t2 = json!({ "self": { "subscriptionBenefit": { "tier": "2000" } } });
        assert_eq!(parse_subscription_from_user_gql(&u_t2), (true, Some(2)));

        let u_t3 = json!({ "self": { "subscriptionBenefit": { "tier": "3000" } } });
        assert_eq!(parse_subscription_from_user_gql(&u_t3), (true, Some(3)));

        let u_mult = json!({
            "self": { "subscriptionBenefit": null },
            "channel": {
                "self": {
                    "communityPoints": {
                        "activeMultipliers": [
                            { "factor": 0.4, "reasonCode": "SUB_T2" }
                        ]
                    }
                }
            }
        });
        assert_eq!(parse_subscription_from_user_gql(&u_mult), (true, Some(2)));

        let u_none = json!({ "self": { "subscriptionBenefit": null } });
        assert_eq!(parse_subscription_from_user_gql(&u_none), (false, None));
    }
}
