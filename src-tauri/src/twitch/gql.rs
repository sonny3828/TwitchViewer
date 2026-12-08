use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use rand::Rng;
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::{mpsc, RwLock};

use crate::error::{AppError, AppResult};
use crate::storage::secrets::StoredSession;
use crate::twitch::constants::{
    ANDROID_USER_AGENT, CLIENT_ID_ANDROID, CLIENT_ID_DEVICE_TV, CLIENT_ID_WEB, DEFAULT_USER_AGENT,
    GQL_MAX_BATCH_SIZE, GQL_URL, HASH_CLAIM_COMMUNITY_POINTS, HASH_CLAIM_DROP_REWARDS,
    HASH_CLAIM_MOMENT, HASH_DROPS_AVAILABLE, HASH_DROPS_CAMPAIGN_DETAILS, HASH_DROPS_DASHBOARD,
    HASH_DROPS_INVENTORY, HASH_DROP_CURRENT_SESSION, HASH_JOIN_RAID, HASH_PLAYBACK_ACCESS_TOKEN,
    PUBLIC_DROPS_CATALOG_URL,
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

#[derive(Debug, Clone)]
pub struct ActiveStreamSnapshot {
    pub channel_id: String,
    pub login: String,
    pub is_live: bool,
    pub broadcast_id: Option<String>,
    pub game_id: Option<String>,
    pub game_name: Option<String>,
}

/// Parsed non-sensitive metadata from the signed JSON inside `streamPlaybackAccessToken.value`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlaybackTokenMetadata {
    pub user_id: Option<String>,
    pub channel: Option<String>,
    pub platform: Option<String>,
    pub player_type: Option<String>,
    pub forbidden: bool,
    pub forbidden_reason: Option<String>,
}

/// Authenticated Twitch live stream playback access token used to open an Usher HLS playlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackAccessToken {
    pub value: String,
    pub signature: String,
    pub client_id_used: String,
    pub user_agent_used: String,
    pub token_user_id: Option<String>,
    pub user_id_authenticated: bool,
    pub forbidden: bool,
    pub forbidden_reason: Option<String>,
}

/// Live Twitch `channel.chatters` presence snapshot returned by public Android GraphQL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChattersCheckResult {
    pub total_count: usize,
    pub sampled_count: usize,
    pub user_present: bool,
    /// `true` when Twitch returned the complete chatter list (`sampled_count >= total_count`),
    /// `false` on large rooms where GQL caps `viewers` to a 100-user sample.
    pub is_complete_list: bool,
}

/// Live server-side Twitch Drops session state returned by `DropCurrentSessionContext`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropCurrentSession {
    pub drop_id: String,
    pub current_minutes_watched: u32,
    pub required_minutes_watched: u32,
    pub channel_id: Option<String>,
    pub game_name: Option<String>,
}

fn default_true() -> bool {
    true
}

/// Classification of a Twitch Drop / Reward campaign based on its unlock condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DropCampaignType {
    /// Classic watch-time Twitch Drops (`requiredMinutesWatched > 0` and `requiredSubs == 0`).
    Watch,
    /// Subscription / gift-sub reward campaign (`requiredSubs > 0`, `RewardCampaign`, Support a Streamer).
    SubGift,
    /// Non-watch-time / special condition campaign (`eventBasedDrops`, 0 minutes, external action).
    Other,
}

impl Default for DropCampaignType {
    fn default() -> Self {
        Self::Watch
    }
}

/// A claimed Drop reward record from Twitch's `currentUser.inventory.gameEventDrops`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaimedBenefitRecord {
    pub benefit_id: String,
    pub name: Option<String>,
    pub total_count: u32,
    pub last_awarded_at: Option<DateTime<Utc>>,
}

/// Full result of Twitch's `Inventory` GraphQL query (`dropCampaignsInProgress` + `gameEventDrops`).
#[derive(Debug, Clone, Default)]
pub struct DropsInventoryResult {
    pub in_progress_drops: Vec<DropProgressItem>,
    pub claimed_benefits: HashMap<String, ClaimedBenefitRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DropProgressItem {
    pub drop_id: String,
    pub drop_instance_id: Option<String>,
    /// Benefit IDs from `benefitEdges[].benefit.id` used to cross-match against `inventory.gameEventDrops`.
    #[serde(default)]
    pub benefit_ids: Vec<String>,
    pub campaign_id: String,
    pub campaign_name: String,
    #[serde(default)]
    pub game_id: Option<String>,
    #[serde(default)]
    pub game_name: Option<String>,
    pub benefit_name: String,
    #[serde(default)]
    pub image_url: Option<String>,
    #[serde(default)]
    pub campaign_image_url: Option<String>,
    #[serde(default)]
    pub campaign_description: Option<String>,
    #[serde(default)]
    pub account_link_url: Option<String>,
    #[serde(default)]
    pub details_url: Option<String>,
    pub current_minutes: u32,
    pub required_minutes: u32,
    #[serde(default)]
    pub required_subs: Option<u32>,
    #[serde(default)]
    pub campaign_type: DropCampaignType,
    #[serde(default = "default_true")]
    pub is_farmable: bool,
    pub is_claimed: bool,
    #[serde(default)]
    pub start_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub end_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub allowed_channel_ids: Vec<String>,
    #[serde(default)]
    pub allowed_channel_logins: Vec<String>,
    #[serde(default)]
    pub allow_is_enabled: bool,
    /// True when Twitch explicitly reports the user's external game account as connected.
    #[serde(default)]
    pub is_account_connected: bool,
    /// True ONLY when all 4 conditions hold: valid external `accountLinkURL` (non-empty `http(s)://`,
    /// not `twitch.tv/drops`), `game.is_some()`, `self.isAccountConnected == Some(false)`, and no drop
    /// in the campaign has progressed or been claimed yet.
    #[serde(default)]
    pub requires_account_link: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveDropCampaign {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub game_id: Option<String>,
    #[serde(default)]
    pub game_name: Option<String>,
    #[serde(default)]
    pub image_url: Option<String>,
    #[serde(default)]
    pub account_link_url: Option<String>,
    #[serde(default)]
    pub details_url: Option<String>,
    #[serde(default)]
    pub campaign_type: DropCampaignType,
    #[serde(default = "default_true")]
    pub is_farmable: bool,
    /// True when 100% of this campaign's drops are claimed (either via `dropCampaignsInProgress`
    /// or cross-matched against `inventory.gameEventDrops`).
    #[serde(default)]
    pub is_completed: bool,
    #[serde(default)]
    pub required_subs: Option<u32>,
    #[serde(default)]
    pub start_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub end_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub allowed_channel_ids: Vec<String>,
    #[serde(default)]
    pub allowed_channel_logins: Vec<String>,
    #[serde(default)]
    pub allow_is_enabled: bool,
    #[serde(default)]
    pub is_account_connected: bool,
    #[serde(default)]
    pub requires_account_link: bool,
}

/// Result of querying Twitch's `ViewerDropsDashboard` across persisted & inline strategies.
#[derive(Debug, Clone, Default)]
pub struct DashboardFetchOutcome {
    pub campaigns: Vec<ActiveDropCampaign>,
    pub drops: Vec<DropProgressItem>,
    /// Strategy + profile label that succeeded (e.g. `"persisted(false)@android"`), if any.
    pub winning_source: Option<String>,
    /// Concise per-attempt diagnostic trace for Debug Mode / empty-dashboard troubleshooting.
    pub diagnostic_trace: String,
}

/// Error details returned when the optional public Drops catalog fallback fails
/// (including HTTP 429 `Retry-After` seconds so callers enforce a strict cooldown).
#[derive(Debug, Clone)]
pub struct PublicCatalogError {
    pub status: Option<u16>,
    pub retry_after_secs: Option<u64>,
    pub message: String,
}

/// A verified live Twitch channel candidate eligible for a Drops campaign Auto-Farm slot.
#[derive(Debug, Clone)]
pub struct DropsLiveCandidate {
    pub channel_id: String,
    pub login: String,
    pub display_name: String,
    pub broadcast_id: String,
    pub game_id: Option<String>,
    pub game_name: Option<String>,
    pub title: Option<String>,
    pub viewer_count: u64,
    pub has_drops_tag: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct GqlDropGame {
    id: Option<String>,
    name: Option<String>,
    display_name: Option<String>,
    #[serde(rename = "boxArtURL")]
    box_art_url: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct GqlDropChannel {
    id: Option<String>,
    #[allow(dead_code)]
    name: Option<String>,
    #[allow(dead_code)]
    display_name: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct GqlDropAllow {
    is_enabled: Option<bool>,
    channels: Option<Vec<Option<GqlDropChannel>>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct GqlDropBenefit {
    id: Option<String>,
    name: Option<String>,
    #[serde(rename = "imageAssetURL")]
    image_asset_url: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct GqlDropBenefitEdge {
    benefit: Option<GqlDropBenefit>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct GqlDropSelfEdge {
    current_minutes_watched: Option<u32>,
    #[serde(rename = "dropInstanceID")]
    drop_instance_id: Option<String>,
    is_claimed: Option<bool>,
    #[allow(dead_code)]
    has_preconditions_met: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct GqlTimeBasedDrop {
    id: Option<String>,
    name: Option<String>,
    start_at: Option<String>,
    end_at: Option<String>,
    required_minutes_watched: Option<u32>,
    #[serde(alias = "requiredSubscriptions")]
    required_subs: Option<u32>,
    benefit_edges: Option<Vec<Option<GqlDropBenefitEdge>>>,
    #[serde(rename = "self")]
    self_edge: Option<GqlDropSelfEdge>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct GqlEventBasedDrop {
    id: Option<String>,
    name: Option<String>,
    start_at: Option<String>,
    end_at: Option<String>,
    #[serde(alias = "requiredSubscriptions")]
    required_subs: Option<u32>,
    benefit_edges: Option<Vec<Option<GqlDropBenefitEdge>>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct GqlDropCampaignSelfEdge {
    is_account_connected: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct GqlDropCampaign {
    #[serde(rename = "__typename")]
    typename: Option<String>,
    id: Option<String>,
    name: Option<String>,
    description: Option<String>,
    status: Option<String>,
    start_at: Option<String>,
    end_at: Option<String>,
    #[serde(rename = "accountLinkURL")]
    account_link_url: Option<String>,
    #[serde(rename = "detailsURL")]
    details_url: Option<String>,
    #[serde(rename = "imageURL")]
    image_url: Option<String>,
    #[serde(alias = "requiredSubscriptions")]
    required_subs: Option<u32>,
    #[serde(rename = "self")]
    self_edge: Option<GqlDropCampaignSelfEdge>,
    game: Option<GqlDropGame>,
    allow: Option<GqlDropAllow>,
    time_based_drops: Option<Vec<Option<GqlTimeBasedDrop>>>,
    event_based_drops: Option<Vec<Option<GqlEventBasedDrop>>>,
}

#[derive(Clone)]
pub struct TwitchGqlClient {
    http: Client,
    device_id: String,
    client_session_id: String,
    error_sink: Arc<RwLock<Option<mpsc::UnboundedSender<(String, String)>>>>,
}

impl TwitchGqlClient {
    pub fn new(http: Client, device_id: String, client_session_id: String) -> Self {
        Self {
            http,
            device_id,
            client_session_id,
            error_sink: Arc::new(RwLock::new(None)),
        }
    }

    /// Registers a global sink invoked whenever Twitch GraphQL returns HTTP 200 OK
    /// with a non-empty JSON `"errors"` array (`(operation_name, error_summary)`).
    pub async fn set_error_sink(&self, tx: mpsc::UnboundedSender<(String, String)>) {
        *self.error_sink.write().await = Some(tx);
    }

    async fn report_http200_errors(&self, req_body: &Value, resp_val: &Value) {
        let found = extract_http200_gql_errors(req_body, resp_val);
        if found.is_empty() {
            return;
        }
        let sink = self.error_sink.read().await.clone();
        for (op_name, detail) in found {
            tracing::warn!("[GraphQL] HTTP 200 error in {op_name}: {detail}");
            if let Some(ref tx) = sink {
                let _ = tx.send((op_name, detail));
            }
        }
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

    /// Lightweight batched check for the 1–2 active watching channels right before
    /// sending Spade `minute-watched` heartbeats, guaranteeing fresh `broadcast_id`,
    /// live status, and valid `game_id`/`game_name` even after stream restarts.
    pub async fn fetch_active_stream_metadata(
        &self,
        session: &StoredSession,
        logins: &[String],
    ) -> AppResult<Vec<ActiveStreamSnapshot>> {
        if logins.is_empty() {
            return Ok(Vec::new());
        }

        let query = r#"query ActiveStreamMeta($login: String!) {
            user(login: $login) {
                id
                login
                stream {
                    id
                    type
                    game {
                        id
                        name
                    }
                }
            }
        }"#;

        let ops: Vec<Value> = logins
            .iter()
            .map(|login| {
                json!({
                    "operationName": "ActiveStreamMeta",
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
            let Some(channel_id) = str_field(user, "id").filter(|s| !s.is_empty()) else {
                continue;
            };
            let login = str_field(user, "login").unwrap_or_default().to_lowercase();
            let stream = user.get("stream").filter(|s| !s.is_null());
            let is_live = stream
                .and_then(|s| str_field(s, "type"))
                .map(|t| t.eq_ignore_ascii_case("live"))
                .unwrap_or_else(|| stream.is_some());
            let broadcast_id = stream.and_then(|s| str_field(s, "id")).filter(|s| !s.is_empty());
            let game = stream
                .and_then(|s| s.get("game"))
                .filter(|g| !g.is_null());
            let game_id = game.and_then(|g| str_field(g, "id")).filter(|s| !s.is_empty());
            let game_name = game.and_then(|g| str_field(g, "name")).filter(|s| !s.is_empty());

            out.push(ActiveStreamSnapshot {
                channel_id,
                login,
                is_live,
                broadcast_id,
                game_id,
                game_name,
            });
        }

        Ok(out)
    }

    /// Fetches the user's current Twitch Drops inventory (`dropCampaignsInProgress` AND
    /// `gameEventDrops`) using a direct inline GraphQL query with automatic `Web` / `Android` /
    /// `Session` profile fallback (falling back to persisted `HASH_DROPS_INVENTORY` if needed).
    pub async fn fetch_drops_inventory(
        &self,
        session: &StoredSession,
    ) -> AppResult<DropsInventoryResult> {
        let inline_payload = json!({
            "operationName": "Inventory",
            "query": r#"query Inventory {
                currentUser {
                    id
                    inventory {
                        dropCampaignsInProgress {
                            id
                            name
                            description
                            status
                            startAt
                            endAt
                            accountLinkURL
                            imageURL
                            self {
                                isAccountConnected
                            }
                            game {
                                id
                                name
                                displayName
                                boxArtURL
                            }
                            allow {
                                isEnabled
                                channels {
                                    id
                                    name
                                    displayName
                                }
                            }
                            timeBasedDrops {
                                id
                                name
                                startAt
                                endAt
                                requiredMinutesWatched
                                benefitEdges {
                                    benefit {
                                        id
                                        name
                                        imageAssetURL
                                    }
                                }
                                self {
                                    currentMinutesWatched
                                    dropInstanceID
                                    isClaimed
                                    hasPreconditionsMet
                                }
                            }
                        }
                        gameEventDrops {
                            id
                            name
                            totalCount
                            lastAwardedAt
                        }
                    }
                }
            }"#
        });

        let mut data = self
            .post_drops_inline_cascade(session, &inline_payload, "Inventory", true)
            .await?;

        if data
            .pointer("/data/currentUser")
            .map_or(true, Value::is_null)
        {
            // Fallback to persisted Inventory query if inline was rejected on all profiles
            let persisted_payload = json!({
                "operationName": "Inventory",
                "variables": { "fetchRewardCampaigns": false },
                "extensions": {
                    "persistedQuery": {
                        "version": 1,
                        "sha256Hash": HASH_DROPS_INVENTORY
                    }
                }
            });
            data = self
                .post_drops_single(session, &persisted_payload, "Inventory")
                .await?;
        }

        check_gql_errors(&data, "Inventory")?;

        if data
            .pointer("/data/currentUser")
            .map_or(true, Value::is_null)
        {
            return Err(AppError::Twitch(
                "Inventory GraphQL returned empty/null currentUser".to_string(),
            ));
        }

        let in_progress_drops = if let Some(campaigns_val) = data
            .pointer("/data/currentUser/inventory/dropCampaignsInProgress")
            .filter(|v| v.is_array())
        {
            let (_, items) = parse_drop_campaigns(campaigns_val, None, false, "Inventory")?;
            items
        } else {
            Vec::new()
        };

        let claimed_benefits = data
            .pointer("/data/currentUser/inventory/gameEventDrops")
            .map(parse_game_event_drops)
            .unwrap_or_default();

        Ok(DropsInventoryResult {
            in_progress_drops,
            claimed_benefits,
        })
    }

    /// Queries Twitch's `DropCurrentSessionContext` for an actively watched channel ID.
    /// Directly reports whether Twitch's backend currently registers live Drop progress for this user.
    pub async fn fetch_drop_current_session(
        &self,
        session: &StoredSession,
        channel_id: &str,
    ) -> AppResult<Option<DropCurrentSession>> {
        let ch_id = channel_id.trim();
        if ch_id.is_empty() {
            return Ok(None);
        }

        let persisted_payload = json!({
            "operationName": "DropCurrentSessionContext",
            "variables": {
                "channelID": ch_id,
                "channelLogin": ""
            },
            "extensions": {
                "persistedQuery": {
                    "version": 1,
                    "sha256Hash": HASH_DROP_CURRENT_SESSION
                }
            }
        });

        let mut data = self
            .post_drops_single(session, &persisted_payload, "DropCurrentSessionContext")
            .await?;

        if is_persisted_query_rejected(&data)
            || data
                .pointer("/data/currentUser")
                .map_or(true, Value::is_null)
        {
            let inline_payload = json!({
                "operationName": "DropCurrentSessionContext",
                "query": r#"query DropCurrentSessionContext($channelID: String, $channelLogin: String) {
                    currentUser {
                        id
                        dropCurrentSession(channelID: $channelID, channelLogin: $channelLogin) {
                            dropID
                            currentMinutesWatched
                            requiredMinutesWatched
                            channel {
                                id
                                displayName
                            }
                            game {
                                id
                                displayName
                            }
                        }
                    }
                }"#,
                "variables": {
                    "channelID": ch_id,
                    "channelLogin": ""
                }
            });
            data = self
                .post_drops_single(session, &inline_payload, "DropCurrentSessionContext")
                .await?;
        }

        check_gql_errors(&data, "DropCurrentSessionContext")?;
        Ok(parse_drop_current_session(&data))
    }

    /// Fetches ALL currently `ACTIVE` Drop campaigns on Twitch from `ViewerDropsDashboard`.
    ///
    /// Executes a comprehensive multi-strategy cascade across `Android`, `Session`, and `Web`
    /// client profiles, stopping immediately once ANY attempt yields `> 0` `ACTIVE` campaigns
    /// (never early-returning an empty `[]` while untried strategies remain):
    /// 1. Persisted `ViewerDropsDashboard` (`HASH_DROPS_DASHBOARD`, `fetchRewardCampaigns: false`)
    ///    — exact TwitchDropsMiner protocol.
    /// 2. Persisted `ViewerDropsDashboard` (`HASH_DROPS_DASHBOARD`, `fetchRewardCampaigns: true`).
    /// 3. Lightweight summary inline `ViewerDropsDashboard` (zero persisted-hash dependency).
    /// 4. Full rich inline `ViewerDropsDashboard` (including `allow.channels` & `timeBasedDrops`).
    pub async fn fetch_active_drop_campaigns(
        &self,
        session: &StoredSession,
    ) -> AppResult<DashboardFetchOutcome> {
        let persisted_false_payload = json!({
            "operationName": "ViewerDropsDashboard",
            "variables": { "fetchRewardCampaigns": false },
            "extensions": {
                "persistedQuery": {
                    "version": 1,
                    "sha256Hash": HASH_DROPS_DASHBOARD
                }
            }
        });

        let persisted_true_payload = json!({
            "operationName": "ViewerDropsDashboard",
            "variables": { "fetchRewardCampaigns": true },
            "extensions": {
                "persistedQuery": {
                    "version": 1,
                    "sha256Hash": HASH_DROPS_DASHBOARD
                }
            }
        });

        let summary_inline_payload = json!({
            "operationName": "ViewerDropsDashboard",
            "query": r#"query ViewerDropsDashboard {
                currentUser {
                    id
                    dropCampaigns {
                        __typename
                        id
                        name
                        description
                        status
                        startAt
                        endAt
                        accountLinkURL
                        detailsURL
                        imageURL
                        self {
                            isAccountConnected
                        }
                        game {
                            id
                            name
                            displayName
                            boxArtURL
                        }
                    }
                }
            }"#
        });

        let rich_inline_payload = json!({
            "operationName": "ViewerDropsDashboard",
            "query": r#"query ViewerDropsDashboard {
                currentUser {
                    id
                    dropCampaigns {
                        __typename
                        id
                        name
                        description
                        status
                        startAt
                        endAt
                        accountLinkURL
                        detailsURL
                        imageURL
                        self {
                            isAccountConnected
                        }
                        game {
                            id
                            name
                            displayName
                            boxArtURL
                        }
                        allow {
                            isEnabled
                            channels {
                                id
                                name
                                displayName
                            }
                        }
                        timeBasedDrops {
                            id
                            name
                            startAt
                            endAt
                            requiredMinutesWatched
                            requiredSubs
                            benefitEdges {
                                benefit {
                                    id
                                    name
                                    imageAssetURL
                                }
                            }
                        }
                        eventBasedDrops {
                            id
                            name
                            benefitEdges {
                                benefit {
                                    id
                                    name
                                    imageAssetURL
                                }
                            }
                        }
                    }
                }
            }"#
        });

        let strategies: [(&str, &Value, [GqlClientProfile; 3]); 4] = [
            (
                "persisted(false)",
                &persisted_false_payload,
                [
                    GqlClientProfile::Android,
                    GqlClientProfile::Session,
                    GqlClientProfile::Web,
                ],
            ),
            (
                "persisted(true)",
                &persisted_true_payload,
                [
                    GqlClientProfile::Android,
                    GqlClientProfile::Session,
                    GqlClientProfile::Web,
                ],
            ),
            (
                "inline_summary",
                &summary_inline_payload,
                [
                    GqlClientProfile::Android,
                    GqlClientProfile::Web,
                    GqlClientProfile::Session,
                ],
            ),
            (
                "inline_rich",
                &rich_inline_payload,
                [
                    GqlClientProfile::Web,
                    GqlClientProfile::Session,
                    GqlClientProfile::Android,
                ],
            ),
        ];

        let mut trace_parts: Vec<String> = Vec::new();
        let mut saw_valid_empty_response = false;
        let mut last_err: Option<AppError> = None;

        for (strategy_label, payload, profiles) in strategies {
            for profile in profiles {
                if profile == GqlClientProfile::Session
                    && (session.client_id == CLIENT_ID_ANDROID
                        || session.client_id == CLIENT_ID_WEB)
                {
                    continue;
                }
                let profile_label = match profile {
                    GqlClientProfile::Android => "android",
                    GqlClientProfile::Web => "web",
                    GqlClientProfile::Session => "session",
                };
                let attempt_tag = format!("{strategy_label}@{profile_label}");

                match self.send_raw_with_backoff(session, profile, payload).await {
                    Ok((data, _used_cid)) => {
                        if is_empty_data_glitch(&data) {
                            trace_parts.push(format!("{attempt_tag}: empty_data"));
                            continue;
                        }
                        if let Err(err) = check_gql_errors(&data, "ViewerDropsDashboard") {
                            let short = err.to_string();
                            trace_parts.push(format!("{attempt_tag}: err({short})"));
                            last_err = Some(err);
                            // If persisted query hash is explicitly rejected, skip remaining profiles for this strategy
                            if is_persisted_query_rejected(&data) {
                                break;
                            }
                            continue;
                        }
                        if data
                            .pointer("/data/currentUser")
                            .map_or(true, Value::is_null)
                        {
                            trace_parts.push(format!("{attempt_tag}: currentUser=null"));
                            continue;
                        }
                        let Some(campaigns_val) = data
                            .pointer("/data/currentUser/dropCampaigns")
                            .filter(|v| v.is_array())
                        else {
                            trace_parts.push(format!("{attempt_tag}: dropCampaigns=null"));
                            continue;
                        };

                        match parse_drop_campaigns_with_stats(
                            campaigns_val,
                            None,
                            true,
                            "ViewerDropsDashboard",
                        ) {
                            Ok((campaigns, drops, stats)) => {
                                trace_parts.push(format!(
                                    "{attempt_tag}: raw={} active={}{}",
                                    stats.raw_total,
                                    campaigns.len(),
                                    if stats.status_breakdown.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" [{}]", stats.status_breakdown)
                                    }
                                ));
                                if !campaigns.is_empty() {
                                    return Ok(DashboardFetchOutcome {
                                        campaigns,
                                        drops,
                                        winning_source: Some(attempt_tag),
                                        diagnostic_trace: trace_parts.join(" | "),
                                    });
                                }
                                saw_valid_empty_response = true;
                            }
                            Err(err) => {
                                trace_parts.push(format!("{attempt_tag}: parse_err({err})"));
                                last_err = Some(err);
                            }
                        }
                    }
                    Err(err) => {
                        trace_parts.push(format!("{attempt_tag}: http_err({err})"));
                        last_err = Some(err);
                    }
                }
            }
        }

        let diagnostic_trace = trace_parts.join(" | ");
        if saw_valid_empty_response {
            return Ok(DashboardFetchOutcome {
                campaigns: Vec::new(),
                drops: Vec::new(),
                winning_source: None,
                diagnostic_trace,
            });
        }

        if let Some(err) = last_err {
            return Err(AppError::Twitch(format!(
                "{err} [trace: {diagnostic_trace}]"
            )));
        }

        Err(AppError::Twitch(format!(
            "ViewerDropsDashboard GraphQL returned no dropCampaigns across all profiles [trace: {diagnostic_trace}]"
        )))
    }

    /// Fetches public metadata for ALL currently `ACTIVE` Twitch Drop campaigns from the
    /// cookie-less, token-free public catalog (`PUBLIC_DROPS_CATALOG_URL`).
    ///
    /// Used ONLY as a fallback when Twitch restricts `ViewerDropsDashboard` on the active OAuth
    /// Client-ID (e.g. Smart TV Device Code Flow returning `dropCampaigns: null` or Web returning
    /// `IntegrityCheckFailed`). Zero Twitch tokens or cookies are ever sent to this endpoint;
    /// Twitch remains 100% authoritative for Inventory progress, watch heartbeats, and claims.
    /// Detailed failure metadata from the cookie-less public Drops catalog fallback
    /// (exposes HTTP status & `Retry-After` so callers enforce a strict cooldown on `HTTP 429`).
    pub async fn fetch_public_drops_catalog(
        &self,
        api_key: Option<&str>,
    ) -> Result<(Vec<ActiveDropCampaign>, Vec<DropProgressItem>), PublicCatalogError> {
        let mut req = self
            .http
            .get(PUBLIC_DROPS_CATALOG_URL)
            .header("Accept", "application/json")
            .header("User-Agent", "TwitchViewer-DropsCatalog/1.12");

        if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
            req = req.header("X-API-Key", key);
        }

        let resp = req.send().await.map_err(|err| PublicCatalogError {
            status: None,
            retry_after_secs: None,
            message: err.to_string(),
        })?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let retry_after_secs = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .filter(|&s| s > 0);
            return Err(PublicCatalogError {
                status: Some(status),
                retry_after_secs,
                message: format!("HTTP {status}"),
            });
        }

        let payload = resp.json::<Value>().await.map_err(|err| PublicCatalogError {
            status: None,
            retry_after_secs: None,
            message: err.to_string(),
        })?;
        parse_public_drops_catalog(&payload, Utc::now()).map_err(|err| PublicCatalogError {
            status: None,
            retry_after_secs: None,
            message: err.to_string(),
        })
    }

    /// Fetches detailed campaign metadata (`timeBasedDrops`, `allow.channels`, `game`,
    /// `isAccountConnected`, `accountLinkURL`) for a single active campaign ID via
    /// `DropCampaignDetails`.
    #[allow(dead_code)]
    pub async fn fetch_drop_campaign_details(
        &self,
        session: &StoredSession,
        campaign_id: &str,
    ) -> AppResult<(Vec<ActiveDropCampaign>, Vec<DropProgressItem>)> {
        let cid = campaign_id.trim();
        if cid.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        self.fetch_drop_campaign_details_batch(session, &[cid.to_string()])
            .await
    }

    /// Fetches `DropCampaignDetails` for many active campaigns in fast batched HTTP/2 POSTs
    /// (20 campaigns per request — matching TwitchDropsMiner).
    /// Tries persisted `HASH_DROPS_CAMPAIGN_DETAILS` (`channelLogin: user_id`, then `login`),
    /// then falls back to inline `DropCampaignDetails` across `Android` -> `Session` -> `Web`.
    pub async fn fetch_drop_campaign_details_batch(
        &self,
        session: &StoredSession,
        campaign_ids: &[String],
    ) -> AppResult<(Vec<ActiveDropCampaign>, Vec<DropProgressItem>)> {
        if campaign_ids.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }

        let login_lower = session.login.to_lowercase();
        let user_id_str = session.user_id.trim().to_string();
        let inline_query = r#"query DropCampaignDetails($dropID: ID!, $channelLogin: String!) {
            user(login: $channelLogin) {
                dropCampaign(id: $dropID) {
                    __typename
                    id
                    name
                    description
                    status
                    startAt
                    endAt
                    accountLinkURL
                    detailsURL
                    imageURL
                    self {
                        isAccountConnected
                    }
                    game {
                        id
                        name
                        displayName
                        boxArtURL
                    }
                    allow {
                        isEnabled
                        channels {
                            id
                            name
                            displayName
                        }
                    }
                    timeBasedDrops {
                        id
                        name
                        startAt
                        endAt
                        requiredMinutesWatched
                        requiredSubs
                        benefitEdges {
                            benefit {
                                id
                                name
                                imageAssetURL
                            }
                        }
                        self {
                            currentMinutesWatched
                            dropInstanceID
                            isClaimed
                        }
                    }
                    eventBasedDrops {
                        id
                        name
                        benefitEdges {
                            benefit {
                                id
                                name
                                imageAssetURL
                            }
                        }
                    }
                }
            }
        }"#;

        let mut all_campaigns = Vec::new();
        let mut all_drops = Vec::new();
        let mut first_err: Option<AppError> = None;

        for chunk in campaign_ids.chunks(20) {
            let mut candidate_bodies: Vec<Value> = Vec::with_capacity(3);
            // 1. TwitchDropsMiner exact persisted DropCampaignDetails with `channelLogin = user_id`
            if !user_id_str.is_empty() {
                candidate_bodies.push(Value::Array(
                    chunk
                        .iter()
                        .map(|cid| {
                            json!({
                                "operationName": "DropCampaignDetails",
                                "variables": {
                                    "dropID": cid,
                                    "channelLogin": user_id_str
                                },
                                "extensions": {
                                    "persistedQuery": {
                                        "version": 1,
                                        "sha256Hash": HASH_DROPS_CAMPAIGN_DETAILS
                                    }
                                }
                            })
                        })
                        .collect(),
                ));
            }
            // 2. Persisted DropCampaignDetails with `channelLogin = login`
            if !login_lower.is_empty() && login_lower != user_id_str {
                candidate_bodies.push(Value::Array(
                    chunk
                        .iter()
                        .map(|cid| {
                            json!({
                                "operationName": "DropCampaignDetails",
                                "variables": {
                                    "dropID": cid,
                                    "channelLogin": login_lower
                                },
                                "extensions": {
                                    "persistedQuery": {
                                        "version": 1,
                                        "sha256Hash": HASH_DROPS_CAMPAIGN_DETAILS
                                    }
                                }
                            })
                        })
                        .collect(),
                ));
            }
            // 3. Inline DropCampaignDetails fallback (zero persisted-hash dependency)
            candidate_bodies.push(Value::Array(
                chunk
                    .iter()
                    .map(|cid| {
                        json!({
                            "operationName": "DropCampaignDetails",
                            "query": inline_query,
                            "variables": {
                                "dropID": cid,
                                "channelLogin": login_lower
                            }
                        })
                    })
                    .collect(),
            ));

            let mut responses: Vec<Value> = Vec::new();
            let mut chunk_err: Option<AppError> = None;

            'body_loop: for body in &candidate_bodies {
                for profile in [
                    GqlClientProfile::Android,
                    GqlClientProfile::Session,
                    GqlClientProfile::Web,
                ] {
                    if profile == GqlClientProfile::Session
                        && (session.client_id == CLIENT_ID_ANDROID
                            || session.client_id == CLIENT_ID_WEB)
                    {
                        continue;
                    }
                    match self.send_raw_with_backoff(session, profile, body).await {
                        Ok((Value::Array(arr), _)) => {
                            let any_valid = arr.iter().any(|item| {
                                item.pointer("/data/user/dropCampaign")
                                    .is_some_and(|v| !v.is_null())
                            });
                            if any_valid {
                                responses = arr;
                                chunk_err = None;
                                break 'body_loop;
                            }
                            if let Some(err_item) =
                                arr.iter().find(|it| it.get("errors").is_some())
                            {
                                let persisted_rejected = is_persisted_query_rejected(err_item);
                                if let Err(e) = check_gql_errors(err_item, "DropCampaignDetails") {
                                    chunk_err = Some(e);
                                }
                                if persisted_rejected {
                                    break;
                                }
                            }
                        }
                        Ok((other, _)) => {
                            if let Err(e) = check_gql_errors(&other, "DropCampaignDetails") {
                                chunk_err = Some(e);
                            }
                        }
                        Err(e) => {
                            chunk_err = Some(e);
                        }
                    }
                }
            }

            if responses.is_empty() {
                if let Some(e) = chunk_err {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
                continue;
            }

            let mut raw_camps = Vec::new();
            for item in responses {
                if let Some(camp_val) = item
                    .pointer("/data/user/dropCampaign")
                    .filter(|v| !v.is_null())
                {
                    raw_camps.push(camp_val.clone());
                } else if let Err(e) = check_gql_errors(&item, "DropCampaignDetails") {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }

            if !raw_camps.is_empty() {
                let wrapped = Value::Array(raw_camps);
                match parse_drop_campaigns(&wrapped, None, true, "DropCampaignDetails") {
                    Ok((camps, drops)) => {
                        all_campaigns.extend(camps);
                        all_drops.extend(drops);
                    }
                    Err(e) => {
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    }
                }
            }
        }

        if all_campaigns.is_empty() && all_drops.is_empty() {
            if let Some(err) = first_err {
                return Err(err);
            }
        }

        Ok((all_campaigns, all_drops))
    }

    /// Finds live Twitch streams eligible for a Drops campaign, sorted by suitability and viewers.
    /// - When `allowed_logins` / `allowed_ids` are non-empty (restricted campaign), checks which of
    ///   those specific channels are currently live via batched GraphQL.
    /// - Otherwise queries live streams in the campaign's game category filtered by Twitch's
    ///   `DropsEnabled` tag (`c2542d6d-cd10-4532-919b-3d19f30a768b`), falling back to category
    ///   streams if tag filtering yields empty results.
    pub async fn fetch_live_channels_for_drops_campaign(
        &self,
        session: &StoredSession,
        allowed_logins: &[String],
        allowed_ids: &[String],
        game_id: Option<&str>,
        game_name: Option<&str>,
        exclude_logins: &[String],
    ) -> AppResult<Vec<DropsLiveCandidate>> {
        let excluded: HashSet<String> = exclude_logins
            .iter()
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();

        // 1. Restricted campaign (`allow.channels` non-empty)
        if !allowed_logins.is_empty() || !allowed_ids.is_empty() {
            let mut candidates: Vec<DropsLiveCandidate> = Vec::new();
            let mut seen_ids: HashSet<String> = HashSet::new();

            if !allowed_logins.is_empty() {
                let query_by_login = r#"query($login: String!) {
                    user(login: $login) {
                        id
                        login
                        displayName
                        stream {
                            id
                            title
                            viewersCount
                            type
                            game {
                                id
                                displayName
                            }
                            freeformTags {
                                name
                            }
                        }
                    }
                }"#;
                let filtered: Vec<String> = allowed_logins
                    .iter()
                    .map(|l| l.trim().to_lowercase())
                    .filter(|l| !l.is_empty() && !excluded.contains(l))
                    .take(90)
                    .collect();

                for chunk in filtered.chunks(GQL_MAX_BATCH_SIZE) {
                    let ops: Vec<Value> = chunk
                        .iter()
                        .map(|login| {
                            json!({
                                "query": query_by_login,
                                "variables": { "login": login }
                            })
                        })
                        .collect();
                    if let Ok(responses) = self.post_batch(session, &ops).await {
                        for resp in responses {
                            if let Some(cand) = parse_user_live_candidate(&resp, &excluded) {
                                if seen_ids.insert(cand.channel_id.clone()) {
                                    candidates.push(cand);
                                }
                            }
                        }
                    }
                }
            } else {
                let query_by_id = r#"query($id: ID!) {
                    user(id: $id) {
                        id
                        login
                        displayName
                        stream {
                            id
                            title
                            viewersCount
                            type
                            game {
                                id
                                displayName
                            }
                            freeformTags {
                                name
                            }
                        }
                    }
                }"#;
                let limited: Vec<&String> = allowed_ids.iter().take(90).collect();
                for chunk in limited.chunks(GQL_MAX_BATCH_SIZE) {
                    let ops: Vec<Value> = chunk
                        .iter()
                        .map(|id| {
                            json!({
                                "query": query_by_id,
                                "variables": { "id": id }
                            })
                        })
                        .collect();
                    if let Ok(responses) = self.post_batch(session, &ops).await {
                        for resp in responses {
                            if let Some(cand) = parse_user_live_candidate(&resp, &excluded) {
                                if seen_ids.insert(cand.channel_id.clone()) {
                                    candidates.push(cand);
                                }
                            }
                        }
                    }
                }
            }

            candidates.sort_by(|a, b| {
                let a_game_match = game_id
                    .map(|gid| a.game_id.as_deref() == Some(gid))
                    .unwrap_or(true);
                let b_game_match = game_id
                    .map(|gid| b.game_id.as_deref() == Some(gid))
                    .unwrap_or(true);
                b_game_match
                    .cmp(&a_game_match)
                    .then_with(|| b.has_drops_tag.cmp(&a.has_drops_tag))
                    .then_with(|| b.viewer_count.cmp(&a.viewer_count))
            });
            return Ok(candidates);
        }

        // 2. Open category campaign -> search ALL live Twitch streams in the game category
        //    using Twitch's real `systemFilters: [DROPS_ENABLED]` filter first, then falling
        //    back to unfiltered category streams (and global streams if `game` is null).
        let game_query_by_name_drops = r#"query($name: String!) {
            game(name: $name) {
                id
                displayName
                streams(first: 30, options: { sort: VIEWER_COUNT, systemFilters: [DROPS_ENABLED] }) {
                    edges {
                        node {
                            id
                            title
                            viewersCount
                            broadcaster {
                                id
                                login
                                displayName
                            }
                            game {
                                id
                                displayName
                            }
                            freeformTags {
                                name
                            }
                        }
                    }
                }
            }
        }"#;

        let game_query_by_id_drops = r#"query($id: ID!) {
            game(id: $id) {
                id
                displayName
                streams(first: 30, options: { sort: VIEWER_COUNT, systemFilters: [DROPS_ENABLED] }) {
                    edges {
                        node {
                            id
                            title
                            viewersCount
                            broadcaster {
                                id
                                login
                                displayName
                            }
                            game {
                                id
                                displayName
                            }
                            freeformTags {
                                name
                            }
                        }
                    }
                }
            }
        }"#;

        let game_query_by_name_all = r#"query($name: String!) {
            game(name: $name) {
                id
                displayName
                streams(first: 30, options: { sort: VIEWER_COUNT }) {
                    edges {
                        node {
                            id
                            title
                            viewersCount
                            broadcaster {
                                id
                                login
                                displayName
                            }
                            game {
                                id
                                displayName
                            }
                            freeformTags {
                                name
                            }
                        }
                    }
                }
            }
        }"#;

        let game_query_by_id_all = r#"query($id: ID!) {
            game(id: $id) {
                id
                displayName
                streams(first: 30, options: { sort: VIEWER_COUNT }) {
                    edges {
                        node {
                            id
                            title
                            viewersCount
                            broadcaster {
                                id
                                login
                                displayName
                            }
                            game {
                                id
                                displayName
                            }
                            freeformTags {
                                name
                            }
                        }
                    }
                }
            }
        }"#;

        let clean_name = game_name.map(str::trim).filter(|s| !s.is_empty());
        let clean_id = game_id
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "0");

        let mut candidates: Vec<DropsLiveCandidate> = Vec::new();

        if clean_name.is_some() || clean_id.is_some() {
            for drops_only in [true, false] {
                let (q_name, q_id) = if drops_only {
                    (game_query_by_name_drops, game_query_by_id_drops)
                } else {
                    (game_query_by_name_all, game_query_by_id_all)
                };

                if let Some(gname) = clean_name {
                    let payload = json!({
                        "query": q_name,
                        "variables": { "name": gname }
                    });
                    if let Ok(data) = self.post_directory_query(session, &payload).await {
                        let found =
                            parse_directory_drops_candidates(&data, &excluded, drops_only);
                        if !found.is_empty() {
                            candidates = found;
                            break;
                        }
                    }
                }

                if let Some(gid) = clean_id {
                    let payload = json!({
                        "query": q_id,
                        "variables": { "id": gid }
                    });
                    if let Ok(data) = self.post_directory_query(session, &payload).await {
                        let found =
                            parse_directory_drops_candidates(&data, &excluded, drops_only);
                        if !found.is_empty() {
                            candidates = found;
                            break;
                        }
                    }
                }
            }
        } else {
            // Global Twitch campaign without a specific game (e.g. Twitch global badge event)
            let global_queries = [
                (
                    true,
                    r#"query {
                        streams(first: 30, options: { sort: VIEWER_COUNT, systemFilters: [DROPS_ENABLED] }) {
                            edges {
                                node {
                                    id
                                    title
                                    viewersCount
                                    broadcaster { id login displayName }
                                    game { id displayName }
                                    freeformTags { name }
                                }
                            }
                        }
                    }"#,
                ),
                (
                    false,
                    r#"query {
                        streams(first: 30, options: { sort: VIEWER_COUNT }) {
                            edges {
                                node {
                                    id
                                    title
                                    viewersCount
                                    broadcaster { id login displayName }
                                    game { id displayName }
                                    freeformTags { name }
                                }
                            }
                        }
                    }"#,
                ),
            ];
            for (drops_only, q) in global_queries {
                let payload = json!({ "query": q });
                if let Ok(data) = self.post_directory_query(session, &payload).await {
                    let found = parse_directory_drops_candidates(&data, &excluded, drops_only);
                    if !found.is_empty() {
                        candidates = found;
                        break;
                    }
                }
            }
        }

        candidates.sort_by(|a, b| {
            b.has_drops_tag
                .cmp(&a.has_drops_tag)
                .then_with(|| b.viewer_count.cmp(&a.viewer_count))
        });
        Ok(candidates)
    }

    /// Executes a public directory GraphQL query with automatic fallback to an authenticated
    /// session request if public edge returns an empty `{"data":{}}` glitch or fails.
    async fn post_directory_query(
        &self,
        session: &StoredSession,
        payload: &Value,
    ) -> AppResult<Value> {
        match self.send_public_with_backoff(payload).await {
            Ok(val) if !is_empty_data_glitch(&val) => Ok(val),
            _ => self.post_single(session, payload).await,
        }
    }

    /// Queries `DropsHighlightService_AvailableDrops` (`channel(id: $channelID).viewerDropCampaigns`)
    /// in a single batched POST for live monitored channels. Tries the persisted query first,
    /// falls back to inline GQL if rejected, and surfaces GraphQL errors instead of silently dropping them.
    pub async fn fetch_channel_drop_campaigns(
        &self,
        session: &StoredSession,
        channel_ids: &[String],
    ) -> AppResult<(
        Vec<ActiveDropCampaign>,
        Vec<DropProgressItem>,
        HashMap<String, Vec<ActiveDropCampaign>>,
    )> {
        if channel_ids.is_empty() {
            return Ok((Vec::new(), Vec::new(), HashMap::new()));
        }

        let inline_query = r#"query DropsHighlightService_AvailableDrops($channelID: ID!) {
            channel(id: $channelID) {
                id
                viewerDropCampaigns {
                    id
                    name
                    status
                    startAt
                    endAt
                    accountLinkURL
                    imageURL
                    self {
                        isAccountConnected
                    }
                    game {
                        id
                        name
                        displayName
                    }
                    allow {
                        isEnabled
                        channels {
                            id
                            name
                            displayName
                        }
                    }
                    timeBasedDrops {
                        id
                        name
                        startAt
                        endAt
                        requiredMinutesWatched
                        benefitEdges {
                            benefit {
                                id
                                name
                                imageAssetURL
                            }
                        }
                        self {
                            currentMinutesWatched
                            dropInstanceID
                            isClaimed
                            hasPreconditionsMet
                        }
                    }
                }
            }
        }"#;

        let mut all_campaigns = Vec::new();
        let mut all_drops = Vec::new();
        let mut per_channel: HashMap<String, Vec<ActiveDropCampaign>> = HashMap::new();
        let mut first_gql_error: Option<AppError> = None;
        let mut any_succeeded = false;

        for chunk in channel_ids.chunks(GQL_MAX_BATCH_SIZE) {
            let persisted_ops: Vec<Value> = chunk
                .iter()
                .map(|ch_id| {
                    json!({
                        "operationName": "DropsHighlightService_AvailableDrops",
                        "variables": { "channelID": ch_id },
                        "extensions": {
                            "persistedQuery": {
                                "version": 1,
                                "sha256Hash": HASH_DROPS_AVAILABLE
                            }
                        }
                    })
                })
                .collect();

            let mut responses = self
                .post_drops_batch(
                    session,
                    &persisted_ops,
                    "DropsHighlightService_AvailableDrops",
                )
                .await?;

            if responses.iter().any(is_persisted_query_rejected) {
                let inline_ops: Vec<Value> = chunk
                    .iter()
                    .map(|ch_id| {
                        json!({
                            "operationName": "DropsHighlightService_AvailableDrops",
                            "query": inline_query,
                            "variables": { "channelID": ch_id }
                        })
                    })
                    .collect();
                responses = self
                    .post_drops_batch(
                        session,
                        &inline_ops,
                        "DropsHighlightService_AvailableDrops",
                    )
                    .await?;
            }

            for (idx, resp) in responses.into_iter().enumerate() {
                if let Err(err) = check_gql_errors(&resp, "DropsHighlightService_AvailableDrops") {
                    tracing::warn!("DropsHighlightService_AvailableDrops item error: {err}");
                    if first_gql_error.is_none() {
                        first_gql_error = Some(err);
                    }
                    continue;
                }
                any_succeeded = true;
                let fallback_ch_id = chunk.get(idx).cloned();
                let Some(channel_node) = resp
                    .get("data")
                    .and_then(|d| d.get("channel"))
                    .filter(|c| !c.is_null())
                else {
                    continue;
                };
                let ch_id = str_field(channel_node, "id")
                    .filter(|s| !s.is_empty())
                    .or(fallback_ch_id);
                let Some(campaigns_val) = channel_node
                    .get("viewerDropCampaigns")
                    .filter(|v| !v.is_null())
                else {
                    if let Some(cid) = ch_id {
                        per_channel.entry(cid).or_default();
                    }
                    continue;
                };
                let (camps, drops) = parse_drop_campaigns(
                    campaigns_val,
                    ch_id.as_deref(),
                    true,
                    "DropsHighlightService_AvailableDrops",
                )?;
                if let Some(cid) = ch_id {
                    per_channel.entry(cid).or_default().extend(camps.clone());
                }
                all_campaigns.extend(camps);
                all_drops.extend(drops);
            }
        }

        if !any_succeeded {
            if let Some(err) = first_gql_error {
                return Err(err);
            }
        }

        Ok((all_campaigns, all_drops, per_channel))
    }

    /// Claims a completed Twitch Drop reward using its `dropInstanceID`.
    /// Tries the persisted query first and automatically falls back to an inline GraphQL
    /// mutation when Twitch rejects or rotates the persisted query hash (`PersistedQueryNotFound`).
    pub async fn claim_drop_reward(
        &self,
        session: &StoredSession,
        drop_instance_id: &str,
    ) -> AppResult<bool> {
        let drop_instance_id = drop_instance_id.trim();
        if drop_instance_id.is_empty() {
            return Err(AppError::Twitch(
                "DropsPage_ClaimDropRewards: missing dropInstanceID".to_string(),
            ));
        }

        let persisted_payload = json!({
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

        let mut data = self
            .post_drops_single(session, &persisted_payload, "DropsPage_ClaimDropRewards")
            .await?;

        let persisted_failed = is_persisted_query_rejected(&data);
        let empty_data_no_errors = data.get("errors").is_none()
            && data.pointer("/data/claimDropRewards").is_none();

        if persisted_failed || empty_data_no_errors {
            tracing::warn!(
                "DropsPage_ClaimDropRewards persisted hash rejected or empty; falling back to inline GraphQL mutation."
            );
            let inline_payload = json!({
                "operationName": "DropsPage_ClaimDropRewards",
                "query": r#"mutation DropsPage_ClaimDropRewards($input: ClaimDropRewardsInput!) {
                    claimDropRewards(input: $input) {
                        status
                    }
                }"#,
                "variables": {
                    "input": {
                        "dropInstanceID": drop_instance_id
                    }
                }
            });
            data = self
                .post_drops_single(session, &inline_payload, "DropsPage_ClaimDropRewards")
                .await?;
        }

        check_gql_errors(&data, "DropsPage_ClaimDropRewards")?;

        let Some(status) = data
            .pointer("/data/claimDropRewards/status")
            .and_then(Value::as_str)
        else {
            return Err(AppError::Twitch(
                "DropsPage_ClaimDropRewards returned an empty/null status".to_string(),
            ));
        };

        Ok(status == "ELIGIBLE_FOR_ALL" || status == "DROP_INSTANCE_ALREADY_CLAIMED")
    }

    /// Initializes an authenticated live Twitch playback session via `PlaybackAccessToken`
    /// (`isLive: true`, `login: <channel>`, `isVod: false`, `vodID: ""`, `playerType: "site"`,
    /// `platform: "web"`).
    ///
    /// Crucial Drops safeguard: inspects the signed JSON inside `streamPlaybackAccessToken.value`
    /// to verify that `"user_id"` is populated (NOT `null`/anonymous) and `!authorization.forbidden`.
    /// If a `Client-Id` profile yields an anonymous (`user_id: null`) token, automatically tries
    /// the next compatible profile (including the exact `session.client_id`) so Usher HLS chunk
    /// `HEAD` requests are strictly authenticated to the signed-in Twitch account.
    pub async fn fetch_playback_access_token(
        &self,
        session: &StoredSession,
        channel_login: &str,
    ) -> AppResult<PlaybackAccessToken> {
        let login = channel_login.trim().to_lowercase();
        if login.is_empty() {
            return Err(AppError::Twitch(
                "PlaybackAccessToken: empty channel login".to_string(),
            ));
        }

        let persisted_payload = json!({
            "operationName": "PlaybackAccessToken",
            "variables": build_playback_access_token_variables(&login),
            "extensions": {
                "persistedQuery": {
                    "version": 1,
                    "sha256Hash": HASH_PLAYBACK_ACCESS_TOKEN
                }
            }
        });
        let inline_payload = json!({
            "operationName": "PlaybackAccessToken_Template",
            "query": r#"query PlaybackAccessToken_Template($login: String!, $isLive: Boolean!, $vodID: ID!, $isVod: Boolean!, $playerType: String!, $platform: String!) {
                streamPlaybackAccessToken(channelName: $login, params: { platform: $platform, playerBackend: "mediaplayer", playerType: $playerType }) @include(if: $isLive) {
                    value
                    signature
                    __typename
                }
                videoPlaybackAccessToken(id: $vodID, params: { platform: $platform, playerBackend: "mediaplayer", playerType: $playerType }) @include(if: $isVod) {
                    value
                    signature
                    __typename
                }
            }"#,
            "variables": build_playback_access_token_variables(&login)
        });

        let profiles = playback_profile_order(&session.client_id);
        let mut fallback_token: Option<PlaybackAccessToken> = None;
        let mut last_err: Option<AppError> = None;

        for profile in profiles {
            let attempt = self
                .send_with_backoff_profile_cid(session, profile, &persisted_payload, false)
                .await;

            let (mut data, mut cid_used) = match attempt {
                Ok(pair) => pair,
                Err(err) => {
                    tracing::warn!(
                        "[GraphQL] PlaybackAccessToken profile {:?} failed for '{login}': {err}",
                        profile
                    );
                    last_err = Some(err);
                    continue;
                }
            };

            if is_persisted_query_rejected(&data) || !has_valid_playback_token(&data) {
                match self
                    .send_with_backoff_profile_cid(session, profile, &inline_payload, false)
                    .await
                {
                    Ok((inline_data, inline_cid)) => {
                        data = inline_data;
                        cid_used = inline_cid;
                    }
                    Err(err) => {
                        last_err = Some(err);
                        continue;
                    }
                }
            }

            if let Err(err) = check_gql_errors(&data, "PlaybackAccessToken") {
                last_err = Some(err);
                continue;
            }

            let Some(value) = data
                .pointer("/data/streamPlaybackAccessToken/value")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
            else {
                last_err = Some(AppError::Twitch(format!(
                    "PlaybackAccessToken returned empty value for '{login}'"
                )));
                continue;
            };
            let Some(signature) = data
                .pointer("/data/streamPlaybackAccessToken/signature")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
            else {
                last_err = Some(AppError::Twitch(format!(
                    "PlaybackAccessToken returned empty signature for '{login}'"
                )));
                continue;
            };

            let meta = parse_playback_token_metadata(&value);
            let user_id_authenticated = meta
                .user_id
                .as_deref()
                .map(|uid| !uid.is_empty() && uid != "0")
                .unwrap_or(false);
            let user_agent_used = if cid_used == CLIENT_ID_ANDROID {
                ANDROID_USER_AGENT.to_string()
            } else {
                DEFAULT_USER_AGENT.to_string()
            };

            let candidate = PlaybackAccessToken {
                value,
                signature,
                client_id_used: cid_used,
                user_agent_used,
                token_user_id: meta.user_id,
                user_id_authenticated,
                forbidden: meta.forbidden,
                forbidden_reason: meta.forbidden_reason,
            };

            if candidate.user_id_authenticated && !candidate.forbidden {
                return Ok(candidate);
            }

            tracing::warn!(
                "[GraphQL] PlaybackAccessToken for '{login}' via client_id={} returned user_id_authenticated={} forbidden={}; trying next profile.",
                candidate.client_id_used,
                candidate.user_id_authenticated,
                candidate.forbidden
            );
            if fallback_token.is_none() {
                fallback_token = Some(candidate);
            }
        }

        if let Some(tok) = fallback_token {
            return Ok(tok);
        }

        Err(last_err.unwrap_or_else(|| {
            AppError::Twitch(format!(
                "PlaybackAccessToken failed for '{login}' across all profiles"
            ))
        }))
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

    /// Queries Twitch's `user(login: $login).channel.chatters` via public Android GraphQL
    /// (zero OAuth risk, zero Web Kasada integrity failure) to verify whether `target_user_login`
    /// appears in the channel's official live Twitch chatters list.
    pub async fn fetch_channel_chatters_presence(
        &self,
        channel_login: &str,
        target_user_login: &str,
    ) -> AppResult<ChattersCheckResult> {
        let ch_login = channel_login.trim().trim_start_matches('#').to_lowercase();
        let target = target_user_login.trim().to_lowercase();
        if ch_login.is_empty() || target.is_empty() {
            return Err(AppError::Twitch(
                "Chatters presence check: empty channel or target user login".to_string(),
            ));
        }

        let payload = json!({
            "query": r#"query($login: String!) {
                user(login: $login) {
                    id
                    channel {
                        id
                        chatters {
                            count
                            broadcasters { login }
                            moderators { login }
                            vips { login }
                            staff { login }
                            viewers { login }
                        }
                    }
                }
            }"#,
            "variables": { "login": ch_login }
        });

        let resp = self
            .http
            .post(GQL_URL)
            .header("Client-Id", CLIENT_ID_ANDROID)
            .header("User-Agent", ANDROID_USER_AGENT)
            .header("X-Device-Id", &self.device_id)
            .json(&payload)
            .send()
            .await?;

        if !resp.status().is_success() {
            return Err(AppError::Twitch(format!(
                "Chatters GQL HTTP {}",
                resp.status().as_u16()
            )));
        }
        let val: Value = resp.json().await?;
        check_gql_errors(&val, "ChannelChatters")?;
        parse_channel_chatters_presence(&val, &target).ok_or_else(|| {
            AppError::Twitch(format!(
                "ChannelChatters returned null chatters for '{ch_login}'"
            ))
        })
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
                .header("X-Device-Id", &self.device_id)
                .json(body)
                .send()
                .await;

            match resp {
                Ok(r) if r.status().is_success() => {
                    let val = r.json::<Value>().await?;
                    if attempt == 0 && is_empty_data_glitch(&val) {
                        let delay = compute_backoff_ms(attempt, None).min(900);
                        tokio::time::sleep(Duration::from_millis(delay)).await;
                        continue;
                    }
                    self.report_http200_errors(body, &val).await;
                    return Ok(val);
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
        self.send_with_backoff_profile(session, GqlClientProfile::Session, body, true)
            .await
    }

    async fn post_batch(&self, session: &StoredSession, ops: &[Value]) -> AppResult<Vec<Value>> {
        let body = Value::Array(ops.to_vec());
        let val = self
            .send_with_backoff_profile(session, GqlClientProfile::Session, &body, true)
            .await?;
        match val {
            Value::Array(arr) => Ok(arr),
            other => Ok(vec![other]),
        }
    }

    /// Sends a Drops GraphQL operation using Twitch's Android mobile `Client-Id`
    /// (`kd1unb4b3q4t58fwlpcbzcbnm76a8fp`) and matching Android `User-Agent` (without Web
    /// `Origin`/`Referer`/`Client-Integrity` headers) to bypass Kasada `IntegrityCheckFailed`
    /// rejections (TwitchDropsMiner method). Automatically retries with `GqlClientProfile::Session`
    /// if Android Client-Id is rejected (`401`/`403`) or returns a `null` `currentUser`.
    /// Sends an inline Drops GraphQL query trying `Web` (`kimne78kx3ncx6brgo4mv6wki5h1ko`) first
    /// (or `Android` first when `web_first == false`), automatically falling back across
    /// `Web` -> `Android` -> `Session` whenever Twitch returns `IntegrityCheckFailed`, HTTP 401/403,
    /// GraphQL errors, or `currentUser: null`.
    async fn post_drops_inline_cascade(
        &self,
        session: &StoredSession,
        body: &Value,
        op_name: &str,
        web_first: bool,
    ) -> AppResult<Value> {
        let profiles = if web_first {
            [
                GqlClientProfile::Web,
                GqlClientProfile::Android,
                GqlClientProfile::Session,
            ]
        } else {
            [
                GqlClientProfile::Android,
                GqlClientProfile::Web,
                GqlClientProfile::Session,
            ]
        };

        let mut last_val: Option<Value> = None;
        let mut last_err: Option<AppError> = None;

        for profile in profiles {
            if profile == GqlClientProfile::Session
                && (session.client_id == CLIENT_ID_WEB || session.client_id == CLIENT_ID_ANDROID)
            {
                continue;
            }
            match self.send_raw_with_backoff(session, profile, body).await {
                Ok((val, used_cid)) => {
                    let has_errors = val
                        .get("errors")
                        .and_then(Value::as_array)
                        .is_some_and(|a| !a.is_empty());
                    let null_user = val
                        .pointer("/data/currentUser")
                        .map_or(true, Value::is_null);
                    let empty_dashboard = op_name == "ViewerDropsDashboard"
                        && val
                            .pointer("/data/currentUser/dropCampaigns")
                            .and_then(Value::as_array)
                            .map_or(true, Vec::is_empty);

                    if !has_errors && !null_user && !empty_dashboard {
                        return Ok(val);
                    }
                    tracing::debug!(
                        "[GraphQL] {op_name} with Client-Id={used_cid} yielded has_errors={has_errors} null_user={null_user} empty_dashboard={empty_dashboard}; trying next profile."
                    );
                    last_val = Some(val);
                }
                Err(err) => {
                    tracing::debug!("[GraphQL] {op_name} failed on profile {profile:?}: {err}");
                    last_err = Some(err);
                }
            }
        }

        if let Some(val) = last_val {
            Ok(val)
        } else {
            Err(last_err.unwrap_or_else(|| {
                AppError::Twitch(format!("{op_name} failed across all GraphQL client profiles"))
            }))
        }
    }

    async fn post_drops_single(
        &self,
        session: &StoredSession,
        body: &Value,
        op_name: &str,
    ) -> AppResult<Value> {
        match self
            .send_with_backoff_profile(session, GqlClientProfile::Android, body, false)
            .await
        {
            Ok(val) => {
                let null_current_user = val
                    .get("data")
                    .and_then(|d| d.get("currentUser"))
                    .is_some_and(Value::is_null);
                if null_current_user && session.client_id != CLIENT_ID_ANDROID {
                    tracing::warn!(
                        "[GraphQL] {op_name}: Android Client-Id returned null currentUser; retrying with session Client-Id ({})",
                        session.client_id
                    );
                    return self
                        .send_with_backoff_profile(session, GqlClientProfile::Session, body, false)
                        .await;
                }
                Ok(val)
            }
            Err(err)
                if session.client_id != CLIENT_ID_ANDROID
                    && is_client_id_auth_rejection(&err) =>
            {
                tracing::warn!(
                    "[GraphQL] {op_name}: Android Client-Id rejected ({err}); retrying with session Client-Id ({})",
                    session.client_id
                );
                self.send_with_backoff_profile(session, GqlClientProfile::Session, body, false)
                    .await
            }
            Err(err) => Err(err),
        }
    }

    async fn post_drops_batch(
        &self,
        session: &StoredSession,
        ops: &[Value],
        op_name: &str,
    ) -> AppResult<Vec<Value>> {
        let body = Value::Array(ops.to_vec());
        let val = self.post_drops_single(session, &body, op_name).await?;
        match val {
            Value::Array(arr) => Ok(arr),
            other => Ok(vec![other]),
        }
    }

    async fn send_with_backoff_profile(
        &self,
        session: &StoredSession,
        profile: GqlClientProfile,
        body: &Value,
        emit_http200_sink: bool,
    ) -> AppResult<Value> {
        let (val, _) = self
            .send_with_backoff_profile_cid(session, profile, body, emit_http200_sink)
            .await?;
        Ok(val)
    }

    /// Sends a GraphQL request with exponential backoff + jitter on 429, 5xx, or transient network errors.
    /// Automatically retries ONCE with `GqlClientProfile::Android` if a non-Android request returns
    /// `failed integrity check` / `IntegrityCheckFailed`.
    async fn send_with_backoff_profile_cid(
        &self,
        session: &StoredSession,
        profile: GqlClientProfile,
        body: &Value,
        emit_http200_sink: bool,
    ) -> AppResult<(Value, String)> {
        let (val, used_cid) = self
            .send_raw_with_backoff(session, profile, body)
            .await?;

        if profile != GqlClientProfile::Android && has_integrity_check_failed(&val) {
            tracing::warn!(
                "[GraphQL] IntegrityCheckFailed detected; retrying once with Android Client-Id ({CLIENT_ID_ANDROID})."
            );
            let (retry_val, retry_cid) = self
                .send_raw_with_backoff(session, GqlClientProfile::Android, body)
                .await?;
            if emit_http200_sink {
                self.report_http200_errors(body, &retry_val).await;
            }
            return Ok((retry_val, retry_cid));
        }

        if emit_http200_sink {
            self.report_http200_errors(body, &val).await;
        }
        Ok((val, used_cid))
    }

    async fn send_raw_with_backoff(
        &self,
        session: &StoredSession,
        profile: GqlClientProfile,
        body: &Value,
    ) -> AppResult<(Value, String)> {
        let max_attempts = 4u32;
        let mut last_err: Option<AppError> = None;
        let (effective_cid, user_agent, origin_url): (&str, &str, Option<&str>) = match profile {
            GqlClientProfile::Android => (CLIENT_ID_ANDROID, ANDROID_USER_AGENT, None),
            GqlClientProfile::Web => (
                CLIENT_ID_WEB,
                DEFAULT_USER_AGENT,
                Some("https://www.twitch.tv"),
            ),
            GqlClientProfile::Session => {
                let cid = if session.client_id.trim().is_empty() {
                    CLIENT_ID_WEB
                } else {
                    session.client_id.trim()
                };
                let origin = if cid == CLIENT_ID_DEVICE_TV {
                    Some("https://android.tv.twitch.tv")
                } else if cid == CLIENT_ID_ANDROID {
                    None
                } else {
                    Some("https://www.twitch.tv")
                };
                (cid, DEFAULT_USER_AGENT, origin)
            }
        };

        let mut retried_empty_data = false;

        for attempt in 0..max_attempts {
            let mut req = self
                .http
                .post(GQL_URL)
                .header("Accept", "*/*")
                .header("Accept-Language", "en-US")
                .header("Pragma", "no-cache")
                .header("Cache-Control", "no-cache")
                .header("User-Agent", user_agent)
                .header("Client-Id", effective_cid)
                .header("Authorization", format!("OAuth {}", session.access_token))
                .header("Client-Session-Id", &self.client_session_id)
                .header("X-Device-Id", &self.device_id);

            if let Some(origin) = origin_url {
                req = req.header("Origin", origin).header("Referer", origin);
            }

            let resp = req.json(body).send().await;

            match resp {
                Ok(r) if r.status().is_success() => {
                    let val = r.json::<Value>().await?;
                    if !retried_empty_data && is_empty_data_glitch(&val) {
                        retried_empty_data = true;
                        let delay = compute_backoff_ms(attempt, None).min(1200);
                        tracing::debug!(
                            "Twitch GQL returned empty {{data:{{}}}} on Client-Id={effective_cid}; retrying once in {delay}ms"
                        );
                        tokio::time::sleep(Duration::from_millis(delay)).await;
                        continue;
                    }
                    return Ok((val, effective_cid.to_string()));
                }
                Ok(r) if r.status() == StatusCode::UNAUTHORIZED => {
                    return Err(AppError::Auth(
                        "Token OAuth rejeté par Twitch GQL (401 Unauthorized).".to_string(),
                    ));
                }
                Ok(r) if r.status() == StatusCode::FORBIDDEN => {
                    let text = r.text().await.unwrap_or_default();
                    return Err(AppError::Auth(format!(
                        "Client-Id ou token refusé par Twitch GQL (403 Forbidden) : {text}"
                    )));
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GqlClientProfile {
    Android,
    Web,
    Session,
}

fn playback_profile_order(session_client_id: &str) -> Vec<GqlClientProfile> {
    let trimmed = session_client_id.trim();
    if trimmed == CLIENT_ID_ANDROID {
        vec![GqlClientProfile::Android, GqlClientProfile::Web]
    } else if trimmed == CLIENT_ID_WEB {
        vec![GqlClientProfile::Web, GqlClientProfile::Android]
    } else {
        vec![
            GqlClientProfile::Android,
            GqlClientProfile::Session,
            GqlClientProfile::Web,
        ]
    }
}

/// Parses non-sensitive metadata from the signed JSON string in `streamPlaybackAccessToken.value`.
pub fn parse_playback_token_metadata(raw_value: &str) -> PlaybackTokenMetadata {
    let Ok(val) = serde_json::from_str::<Value>(raw_value) else {
        return PlaybackTokenMetadata::default();
    };
    let user_id = val.get("user_id").and_then(|v| {
        if v.is_null() {
            None
        } else if let Some(n) = v.as_u64() {
            Some(n.to_string())
        } else if let Some(i) = v.as_i64() {
            if i > 0 {
                Some(i.to_string())
            } else {
                None
            }
        } else {
            v.as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
        }
    });
    let channel = str_field(&val, "channel");
    let platform = str_field(&val, "platform");
    let player_type = str_field(&val, "player_type");
    let forbidden = val
        .pointer("/authorization/forbidden")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let forbidden_reason = val
        .pointer("/authorization/reason")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);

    PlaybackTokenMetadata {
        user_id,
        channel,
        platform,
        player_type,
        forbidden,
        forbidden_reason,
    }
}

/// Parses `data.user.channel.chatters` to verify whether `target_user_login` is listed in Twitch's
/// official chatters list and whether the returned list is complete or a 100-viewer sample.
pub fn parse_channel_chatters_presence(
    data: &Value,
    target_user_login: &str,
) -> Option<ChattersCheckResult> {
    let chatters = data
        .pointer("/data/user/channel/chatters")
        .filter(|v| !v.is_null())?;
    let total_count = chatters
        .get("count")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;

    let target = target_user_login.trim().to_lowercase();
    let mut seen: HashSet<String> = HashSet::new();
    let mut user_present = false;

    for bucket in ["broadcasters", "moderators", "vips", "staff", "viewers"] {
        if let Some(arr) = chatters.get(bucket).and_then(Value::as_array) {
            for entry in arr {
                if let Some(login) = entry
                    .get("login")
                    .and_then(Value::as_str)
                    .map(|s| s.trim().to_lowercase())
                    .filter(|s| !s.is_empty())
                {
                    if login == target {
                        user_present = true;
                    }
                    seen.insert(login);
                }
            }
        }
    }

    let sampled_count = seen.len();
    let is_complete_list = total_count == 0 || sampled_count >= total_count;

    Some(ChattersCheckResult {
        total_count,
        sampled_count,
        user_present,
        is_complete_list,
    })
}

/// Parses `data.currentUser.dropCurrentSession` from a `DropCurrentSessionContext` response.
pub fn parse_drop_current_session(data: &Value) -> Option<DropCurrentSession> {
    let node = data
        .pointer("/data/currentUser/dropCurrentSession")
        .filter(|v| !v.is_null())?;
    let drop_id = node
        .get("dropID")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();
    let current_minutes_watched = node
        .get("currentMinutesWatched")
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let required_minutes_watched = node
        .get("requiredMinutesWatched")
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let channel_id = node
        .pointer("/channel/id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let game_name = node
        .pointer("/game/displayName")
        .or_else(|| node.pointer("/game/name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);

    Some(DropCurrentSession {
        drop_id,
        current_minutes_watched,
        required_minutes_watched,
        channel_id,
        game_name,
    })
}

pub fn build_playback_access_token_variables(channel_login: &str) -> Value {
    json!({
        "isLive": true,
        "login": channel_login.trim().to_lowercase(),
        "isVod": false,
        "vodID": "",
        "playerType": "site",
        "platform": "web"
    })
}

pub fn has_valid_playback_token(data: &Value) -> bool {
    let val_ok = data
        .pointer("/data/streamPlaybackAccessToken/value")
        .and_then(Value::as_str)
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let sig_ok = data
        .pointer("/data/streamPlaybackAccessToken/signature")
        .and_then(Value::as_str)
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    val_ok && sig_ok
}

pub fn has_integrity_check_failed(resp_val: &Value) -> bool {
    let check_item = |item: &Value| -> bool {
        item.get("errors")
            .and_then(Value::as_array)
            .map(|errs| {
                errs.iter().any(|e| {
                    let msg_hit = e
                        .get("message")
                        .and_then(Value::as_str)
                        .map(|m| {
                            let lower = m.to_ascii_lowercase();
                            lower.contains("failed integrity check")
                                || lower.contains("integritycheckfailed")
                        })
                        .unwrap_or(false);
                    let code_hit = e
                        .pointer("/extensions/code")
                        .and_then(Value::as_str)
                        .map(|c| c.eq_ignore_ascii_case("IntegrityCheckFailed"))
                        .unwrap_or(false);
                    msg_hit || code_hit
                })
            })
            .unwrap_or(false)
    };

    match resp_val {
        Value::Array(arr) => arr.iter().any(check_item),
        single => check_item(single),
    }
}

fn is_client_id_auth_rejection(err: &AppError) -> bool {
    matches!(err, AppError::Auth(_))
}

fn compute_backoff_ms(attempt: u32, retry_after_secs: Option<u64>) -> u64 {
    if let Some(secs) = retry_after_secs {
        return (secs.min(60)) * 1000;
    }
    let base = 750u64.saturating_mul(1u64 << attempt.min(5));
    let jitter: u64 = rand::thread_rng().gen_range(0..=400);
    (base + jitter).min(30_000)
}

/// Global HTTP 200 GraphQL error inspector supporting both single and batched payloads.
/// Returns `(operation_name, error_summary)` pairs for every response item containing `"errors"`.
pub fn extract_http200_gql_errors(req_body: &Value, resp_val: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();

    let inspect_one = |req_item: Option<&Value>, resp_item: &Value, out: &mut Vec<(String, String)>| {
        let Some(errors) = resp_item.get("errors").and_then(Value::as_array) else {
            return;
        };
        if errors.is_empty() {
            return;
        }
        let op_name = resp_item
            .pointer("/extensions/operationName")
            .and_then(Value::as_str)
            .or_else(|| req_item.and_then(|r| r.get("operationName")).and_then(Value::as_str))
            .unwrap_or("GraphQL")
            .to_string();

        let messages: Vec<String> = errors
            .iter()
            .map(|e| {
                let msg = e
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("Unknown GraphQL error");
                if let Some(code) = e.pointer("/extensions/code").and_then(Value::as_str) {
                    format!("{msg} ({code})")
                } else {
                    msg.to_string()
                }
            })
            .collect();

        out.push((op_name, messages.join("; ")));
    };

    match resp_val {
        Value::Array(resp_arr) => {
            let req_arr = req_body.as_array();
            for (idx, resp_item) in resp_arr.iter().enumerate() {
                let req_item = req_arr.and_then(|a| a.get(idx));
                inspect_one(req_item, resp_item, &mut out);
            }
        }
        single => {
            inspect_one(Some(req_body), single, &mut out);
        }
    }

    out
}

fn check_gql_errors(data: &Value, op_name: &str) -> AppResult<()> {
    if let Some(errors) = data.get("errors").and_then(Value::as_array) {
        if !errors.is_empty() {
            let messages: Vec<String> = errors
                .iter()
                .map(|e| {
                    let msg = e
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("Unknown GQL error");
                    if let Some(code) = e.pointer("/extensions/code").and_then(Value::as_str) {
                        format!("{msg} ({code})")
                    } else {
                        msg.to_string()
                    }
                })
                .collect();
            return Err(AppError::Twitch(format!(
                "{op_name}: {}",
                messages.join("; ")
            )));
        }
    }
    Ok(())
}

/// Detects Twitch edge/Kasada empty-data glitch (`{"data":{}}` with no `errors` and no fields).
pub fn is_empty_data_glitch(val: &Value) -> bool {
    let check_obj = |obj: &Value| -> bool {
        let has_errors = obj
            .get("errors")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty());
        !has_errors
            && obj
                .get("data")
                .and_then(Value::as_object)
                .is_some_and(|m| m.is_empty())
    };
    match val {
        Value::Array(arr) => !arr.is_empty() && arr.iter().all(check_obj),
        single => check_obj(single),
    }
}

fn is_persisted_query_rejected(data: &Value) -> bool {
    data.get("errors")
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
        .unwrap_or(false)
}

fn parse_rfc3339_opt(raw: Option<&str>) -> Option<DateTime<Utc>> {
    raw.and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.with_timezone(&Utc))
}

fn non_empty(opt: Option<String>) -> Option<String> {
    opt.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Returns true only for a valid external account-linking URL (`http://` or `https://`)
/// that does NOT merely point back to Twitch's own Drops pages (`twitch.tv/drops`).
pub fn is_valid_external_account_link_url(url: Option<&str>) -> bool {
    let Some(trimmed) = url.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let lower = trimmed.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://"))
        && !lower.contains("twitch.tv/drops")
}

/// Strictly evaluates whether a Twitch Drop campaign requires external account linking.
/// Returns `true` ONLY when ALL 4 conditions are satisfied:
/// 1. `accountLinkURL` is a valid external `http(s)://` URL (and not `twitch.tv/drops`).
/// 2. Campaign is attached to an external game (`has_game == true`; native Twitch badges never require linking).
/// 3. `self.isAccountConnected` is explicitly `Some(false)`.
/// 4. No drop in the campaign has progressed (`current_minutes > 0`) or been claimed yet.
pub fn compute_requires_account_link(
    account_link_url: Option<&str>,
    has_game: bool,
    is_account_connected_raw: Option<bool>,
    any_drop_progressed_or_claimed: bool,
) -> bool {
    is_valid_external_account_link_url(account_link_url)
        && has_game
        && is_account_connected_raw == Some(false)
        && !any_drop_progressed_or_claimed
}

fn parse_user_live_candidate(
    resp: &Value,
    excluded: &HashSet<String>,
) -> Option<DropsLiveCandidate> {
    let user = resp.pointer("/data/user").filter(|u| !u.is_null())?;
    let channel_id = str_field(user, "id")?;
    let login = str_field(user, "login")?.to_lowercase();
    if login.is_empty() || excluded.contains(&login) {
        return None;
    }
    let display_name = str_field(user, "displayName").unwrap_or_else(|| login.clone());
    let stream = user.get("stream").filter(|s| !s.is_null())?;
    let stream_type = str_field(stream, "type").unwrap_or_default();
    if !stream_type.is_empty() && !stream_type.eq_ignore_ascii_case("live") {
        return None;
    }
    let broadcast_id = str_field(stream, "id")?;
    let title = str_field(stream, "title");
    let viewer_count = stream
        .get("viewersCount")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let game_id = stream
        .pointer("/game/id")
        .and_then(Value::as_str)
        .map(String::from)
        .filter(|s| !s.is_empty() && s != "0");
    let game_name = stream
        .pointer("/game/displayName")
        .and_then(Value::as_str)
        .map(String::from)
        .filter(|s| !s.is_empty());
    let has_drops_tag = stream
        .get("freeformTags")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter().any(|t| {
                t.get("name")
                    .and_then(Value::as_str)
                    .map(|n| n.to_lowercase().contains("drop"))
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false);

    Some(DropsLiveCandidate {
        channel_id,
        login,
        display_name,
        broadcast_id,
        game_id,
        game_name,
        title,
        viewer_count,
        has_drops_tag,
    })
}

fn parse_directory_drops_candidates(
    data: &Value,
    excluded: &HashSet<String>,
    tag_filtered: bool,
) -> Vec<DropsLiveCandidate> {
    let edges = data
        .pointer("/data/game/streams/edges")
        .or_else(|| data.pointer("/data/streams/edges"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for edge in edges {
        let Some(node) = edge.get("node").filter(|n| !n.is_null()) else {
            continue;
        };
        let Some(broadcast_id) = str_field(node, "id") else {
            continue;
        };
        let Some(broadcaster) = node.get("broadcaster").filter(|b| !b.is_null()) else {
            continue;
        };
        let Some(channel_id) = str_field(broadcaster, "id") else {
            continue;
        };
        let Some(login) = str_field(broadcaster, "login").map(|s| s.to_lowercase()) else {
            continue;
        };
        if login.is_empty() || excluded.contains(&login) || !seen.insert(channel_id.clone()) {
            continue;
        }
        let display_name = str_field(broadcaster, "displayName").unwrap_or_else(|| login.clone());
        let title = str_field(node, "title");
        let viewer_count = node
            .get("viewersCount")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let game_id = node
            .pointer("/game/id")
            .and_then(Value::as_str)
            .map(String::from)
            .filter(|s| !s.is_empty() && s != "0");
        let game_name = node
            .pointer("/game/displayName")
            .and_then(Value::as_str)
            .map(String::from)
            .filter(|s| !s.is_empty());
        let freeform_drops = node
            .get("freeformTags")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter().any(|t| {
                    t.get("name")
                        .and_then(Value::as_str)
                        .map(|n| n.to_lowercase().contains("drop"))
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false);

        out.push(DropsLiveCandidate {
            channel_id,
            login,
            display_name,
            broadcast_id,
            game_id,
            game_name,
            title,
            viewer_count,
            has_drops_tag: tag_filtered || freeform_drops,
        });
    }
    out
}

#[derive(Debug, Default)]
struct DropParseStats {
    raw_total: usize,
    status_breakdown: String,
}

/// Parses the public, unauthenticated Twitch Drops catalog JSON (`data[].rewards[]`) into
/// standard `ActiveDropCampaign` and `DropProgressItem` lists.
///
/// Validates snapshot freshness (`lastUpdatedAt`), excludes non-`ACTIVE` or expired (`endAt <= now`)
/// campaigns, injects `game.boxArtURL` from each parent group, and leaves `self` unset so real
/// Twitch `Inventory` account-link & progress data always take precedence during merge.
pub fn parse_public_drops_catalog(
    payload: &Value,
    now: DateTime<Utc>,
) -> AppResult<(Vec<ActiveDropCampaign>, Vec<DropProgressItem>)> {
    let groups = payload
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            AppError::Twitch("Public Drops catalog returned invalid payload (missing data array)".to_string())
        })?;

    if let Some(last_updated_raw) = payload.get("lastUpdatedAt").and_then(Value::as_str) {
        let last_updated = parse_rfc3339_opt(Some(last_updated_raw)).ok_or_else(|| {
            AppError::Twitch("Public Drops catalog returned invalid lastUpdatedAt timestamp".to_string())
        })?;
        let refresh_secs = payload
            .get("refreshIntervalSeconds")
            .and_then(Value::as_i64)
            .unwrap_or(60)
            .max(60);
        let max_age_secs = (refresh_secs * 10).max(1800);
        if last_updated > now + chrono::Duration::minutes(5)
            || now - last_updated > chrono::Duration::seconds(max_age_secs)
        {
            return Err(AppError::Twitch(format!(
                "Public Drops catalog snapshot is stale (lastUpdatedAt={last_updated_raw})"
            )));
        }
    }

    let mut active_raw_campaigns: Vec<Value> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();

    for group in groups {
        let Some(group_obj) = group.as_object() else {
            continue;
        };
        let group_box_art = group_obj
            .get("gameBoxArtURL")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let group_game_id = group_obj
            .get("gameId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "0");
        let group_game_name = group_obj
            .get("gameDisplayName")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let Some(rewards) = group_obj.get("rewards").and_then(Value::as_array) else {
            continue;
        };

        for reward in rewards {
            let Some(mut obj) = reward.as_object().cloned() else {
                continue;
            };
            let Some(cid) = obj
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
            else {
                continue;
            };
            if !seen_ids.insert(cid) {
                continue;
            }
            let status = obj
                .get("status")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if !status.eq_ignore_ascii_case("ACTIVE") {
                continue;
            }
            if let Some(end_at) = parse_rfc3339_opt(obj.get("endAt").and_then(Value::as_str)) {
                if end_at <= now {
                    continue;
                }
            }
            if let Some(start_at) = parse_rfc3339_opt(obj.get("startAt").and_then(Value::as_str)) {
                if start_at > now + chrono::Duration::minutes(5) {
                    continue;
                }
            }

            // Ensure `game` carries `boxArtURL` (and id/displayName) from the parent group
            let mut game_obj = obj
                .get("game")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if let Some(art) = group_box_art {
                let has_art = game_obj
                    .get("boxArtURL")
                    .and_then(Value::as_str)
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);
                if !has_art {
                    game_obj.insert("boxArtURL".to_string(), Value::String(art.to_string()));
                }
            }
            if let Some(gid) = group_game_id {
                if !game_obj.contains_key("id") {
                    game_obj.insert("id".to_string(), Value::String(gid.to_string()));
                }
            }
            if let Some(gname) = group_game_name {
                if !game_obj.contains_key("displayName") {
                    game_obj.insert("displayName".to_string(), Value::String(gname.to_string()));
                }
            }
            if !game_obj.is_empty() {
                obj.insert("game".to_string(), Value::Object(game_obj));
            }

            // Public catalog cannot know per-user account connection status; omit `self` so
            // real Twitch Inventory values win during merge without false unlinked warnings.
            obj.remove("self");

            active_raw_campaigns.push(Value::Object(obj));
        }
    }

    let wrapped = Value::Array(active_raw_campaigns);
    parse_drop_campaigns(&wrapped, None, true, "PublicDropsCatalog")
}

fn parse_drop_campaigns(
    campaigns_val: &Value,
    extra_channel_id: Option<&str>,
    active_only: bool,
    op_name: &str,
) -> AppResult<(Vec<ActiveDropCampaign>, Vec<DropProgressItem>)> {
    let (camps, items, _) =
        parse_drop_campaigns_with_stats(campaigns_val, extra_channel_id, active_only, op_name)?;
    Ok((camps, items))
}

/// Detects whether campaign text (name, description, event drop names) indicates a paid
/// Twitch subscription / gift-sub / "Support a Streamer" campaign, and optionally extracts
/// a positive subscription count when present (e.g. "gift 2 subscriptions" -> `Some(2)`).
fn detect_sub_gift_from_text(texts: &[&str]) -> (bool, Option<u32>) {
    let mut combined = String::new();
    for t in texts {
        if !t.trim().is_empty() {
            if !combined.is_empty() {
                combined.push(' ');
            }
            combined.push_str(&t.to_lowercase());
        }
    }
    if combined.is_empty() {
        return (false, None);
    }

    let markers = [
        "support a streamer",
        "gift a sub",
        "gift sub",
        "gifted sub",
        "gift 1 sub",
        "gift 2 sub",
        "gift 3 sub",
        "gift 4 sub",
        "gift 5 sub",
        "paid sub",
        "purchase a sub",
        "purchase or gift",
        "subscribe or gift",
        "subscribing or gifting",
        "new subscription",
        "recurring subscription",
        "gift subscription",
        "subscriptions to",
        "offrir un abonnement",
        "offrir des abonnements",
        "abonnement offert",
        "s'abonner ou offrir",
        "sub offert",
    ];
    let is_sub = markers.iter().any(|m| combined.contains(m));
    if !is_sub {
        return (false, None);
    }

    // Extract an explicit numeric sub count if mentioned immediately before "sub"/"abonnement"
    // or after "gift"/"purchase"/"offrir" (e.g. "2 new or gifted subscriptions", "gift 2 subs").
    let tokens: Vec<&str> = combined
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    let mut extracted: Option<u32> = None;
    for (idx, tok) in tokens.iter().enumerate() {
        if let Ok(n) = tok.parse::<u32>() {
            if (1..=50).contains(&n) {
                let next_window = &tokens[idx + 1..(idx + 5).min(tokens.len())];
                let mentions_sub = next_window.iter().any(|w| {
                    *w == "sub"
                        || *w == "subs"
                        || w.starts_with("subscription")
                        || w.starts_with("abonnement")
                });
                if mentions_sub {
                    extracted = Some(n);
                    break;
                }
            }
        }
    }
    (true, extracted)
}

/// Classifies a Twitch Drop / Reward campaign into `(campaign_type, is_farmable, required_subs)`:
/// - `Watch` (`is_farmable = true`): ONLY when at least one valid watch-time tier exists
///   (`requiredMinutesWatched > 0 && requiredSubs == 0`), or when a summary query did not yet
///   fetch `timeBasedDrops` and shows no sub-gift / event-only indicators.
/// - `SubGift` (`is_farmable = false`): when `requiredSubs > 0`, `__typename == "RewardCampaign"`,
///   or campaign/event text indicates Support a Streamer / gift subs (with zero valid watch tiers).
/// - `Other` (`is_farmable = false`): when there are zero valid watch-time tiers (e.g., 0 minutes,
///   `eventBasedDrops` only, or external/special condition).
fn classify_drop_campaign(
    typename: Option<&str>,
    name: &str,
    description: Option<&str>,
    campaign_required_subs: Option<u32>,
    has_time_based_field: bool,
    raw_time_drops: &[GqlTimeBasedDrop],
    raw_event_drops: &[GqlEventBasedDrop],
) -> (DropCampaignType, bool, Option<u32>) {
    let is_reward_typename = typename
        .map(str::trim)
        .is_some_and(|t| t.eq_ignore_ascii_case("RewardCampaign"));

    let has_valid_watch_tier = raw_time_drops.iter().any(|d| {
        d.required_minutes_watched.unwrap_or(0) > 0 && d.required_subs.unwrap_or(0) == 0
    });

    // Collect explicit positive requiredSubs across campaign, time-based drops, and event-based drops
    let mut explicit_subs: Option<u32> = campaign_required_subs.filter(|&n| n > 0);
    for d in raw_time_drops {
        if let Some(n) = d.required_subs.filter(|&n| n > 0) {
            explicit_subs = Some(explicit_subs.map_or(n, |cur| cur.min(n)));
        }
    }
    for d in raw_event_drops {
        if let Some(n) = d.required_subs.filter(|&n| n > 0) {
            explicit_subs = Some(explicit_subs.map_or(n, |cur| cur.min(n)));
        }
    }

    if has_valid_watch_tier {
        return (DropCampaignType::Watch, true, None);
    }

    let mut text_refs: Vec<&str> = Vec::with_capacity(2 + raw_event_drops.len());
    text_refs.push(name);
    if let Some(desc) = description {
        text_refs.push(desc);
    }
    for e in raw_event_drops {
        if let Some(ref en) = e.name {
            text_refs.push(en.as_str());
        }
    }
    let (text_is_sub, text_sub_count) = detect_sub_gift_from_text(&text_refs);

    if explicit_subs.is_some() || is_reward_typename || text_is_sub {
        return (
            DropCampaignType::SubGift,
            false,
            explicit_subs.or(text_sub_count),
        );
    }

    if !raw_event_drops.is_empty() || has_time_based_field {
        // Explicit empty `timeBasedDrops`, 0-minute drops, or event-only drops -> non-farmable `Other`
        return (DropCampaignType::Other, false, None);
    }

    // Summary response without `timeBasedDrops` field yet -> tentatively watchable until details load
    (DropCampaignType::Watch, true, None)
}

fn parse_drop_campaigns_with_stats(
    campaigns_val: &Value,
    extra_channel_id: Option<&str>,
    active_only: bool,
    op_name: &str,
) -> AppResult<(Vec<ActiveDropCampaign>, Vec<DropProgressItem>, DropParseStats)> {
    let arr = campaigns_val.as_array().ok_or_else(|| {
        AppError::Twitch(format!(
            "{op_name} JSON deserialization error: expected array of campaigns"
        ))
    })?;

    let mut raw_campaigns: Vec<GqlDropCampaign> = Vec::with_capacity(arr.len());
    let mut skipped_corrupt = 0usize;
    for elem in arr {
        if elem.is_null() {
            continue;
        }
        match serde_json::from_value::<GqlDropCampaign>(elem.clone()) {
            Ok(c) => raw_campaigns.push(c),
            Err(err) => {
                skipped_corrupt += 1;
                tracing::warn!("{op_name}: skipping malformed campaign entry: {err}");
            }
        }
    }

    let raw_total = arr.len();
    let mut status_counts: HashMap<String, usize> = HashMap::new();
    let mut active_campaigns = Vec::new();
    let mut items = Vec::new();

    for camp in raw_campaigns {
        let status_key = camp
            .status
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_uppercase())
            .unwrap_or_else(|| "UNSPECIFIED".to_string());
        *status_counts.entry(status_key).or_insert(0) += 1;

        if active_only {
            let status = camp.status.as_deref().map(str::trim).unwrap_or("");
            if !status.is_empty() && !status.eq_ignore_ascii_case("ACTIVE") {
                continue;
            }
        }

        let campaign_id = non_empty(camp.id).unwrap_or_default();
        let campaign_name = non_empty(camp.name).unwrap_or_default();
        let game_id = camp
            .game
            .as_ref()
            .and_then(|g| non_empty(g.id.clone()))
            .filter(|id| id != "0");
        let game_name = camp.game.as_ref().and_then(|g| {
            non_empty(g.display_name.clone()).or_else(|| non_empty(g.name.clone()))
        });
        let game_box_art_url = camp
            .game
            .as_ref()
            .and_then(|g| non_empty(g.box_art_url.clone()));
        let has_game = camp.game.is_some() && (game_id.is_some() || game_name.is_some());
        let camp_image_url = non_empty(camp.image_url).or(game_box_art_url);
        let camp_description = non_empty(camp.description);
        let account_link_url = non_empty(camp.account_link_url);
        let details_url = non_empty(camp.details_url);
        let is_account_connected_raw = camp
            .self_edge
            .as_ref()
            .and_then(|s| s.is_account_connected);
        let is_account_connected = is_account_connected_raw.unwrap_or(false);
        let start_at = parse_rfc3339_opt(camp.start_at.as_deref());
        let end_at = parse_rfc3339_opt(camp.end_at.as_deref());

        let allow_is_enabled = camp
            .allow
            .as_ref()
            .and_then(|a| a.is_enabled)
            .unwrap_or(true);
        let mut allowed_channel_ids: Vec<String> = camp
            .allow
            .as_ref()
            .and_then(|a| a.channels.as_ref())
            .map(|channels| {
                channels
                    .iter()
                    .flatten()
                    .filter_map(|c| non_empty(c.id.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let allowed_channel_logins: Vec<String> = camp
            .allow
            .as_ref()
            .and_then(|a| a.channels.as_ref())
            .map(|channels| {
                let mut out = Vec::new();
                for c in channels.iter().flatten() {
                    if let Some(name) = non_empty(c.name.clone()) {
                        let lower = name.to_lowercase();
                        if !out.contains(&lower) {
                            out.push(lower);
                        }
                    }
                }
                out
            })
            .unwrap_or_default();

        if let Some(extra_id) = extra_channel_id.filter(|s| !s.is_empty()) {
            if !allowed_channel_ids.iter().any(|id| id == extra_id) {
                allowed_channel_ids.push(extra_id.to_string());
            }
        }

        let has_time_based_field = camp.time_based_drops.is_some();
        let raw_drops: Vec<GqlTimeBasedDrop> = camp
            .time_based_drops
            .unwrap_or_default()
            .into_iter()
            .flatten()
            .collect();
        let raw_event_drops: Vec<GqlEventBasedDrop> = camp
            .event_based_drops
            .unwrap_or_default()
            .into_iter()
            .flatten()
            .collect();

        let (campaign_type, is_farmable, campaign_required_subs) = classify_drop_campaign(
            camp.typename.as_deref(),
            &campaign_name,
            camp_description.as_deref(),
            camp.required_subs,
            has_time_based_field,
            &raw_drops,
            &raw_event_drops,
        );

        let any_progressed_or_claimed = raw_drops.iter().any(|d| {
            d.self_edge
                .as_ref()
                .map(|s| {
                    s.current_minutes_watched.unwrap_or(0) > 0 || s.is_claimed.unwrap_or(false)
                })
                .unwrap_or(false)
        });
        let requires_account_link = compute_requires_account_link(
            account_link_url.as_deref(),
            has_game,
            is_account_connected_raw,
            any_progressed_or_claimed,
        );

        active_campaigns.push(ActiveDropCampaign {
            id: campaign_id.clone(),
            name: campaign_name.clone(),
            description: camp_description.clone(),
            game_id: game_id.clone(),
            game_name: game_name.clone(),
            image_url: camp_image_url.clone(),
            account_link_url: account_link_url.clone(),
            details_url: details_url.clone(),
            campaign_type,
            is_farmable,
            is_completed: false,
            required_subs: campaign_required_subs,
            start_at,
            end_at,
            allowed_channel_ids: allowed_channel_ids.clone(),
            allowed_channel_logins: allowed_channel_logins.clone(),
            allow_is_enabled,
            is_account_connected,
            requires_account_link,
        });

        for drop in raw_drops {
            let drop_id = non_empty(drop.id).unwrap_or_default();
            let required_minutes = drop.required_minutes_watched.unwrap_or(0);
            let drop_required_subs = drop.required_subs.filter(|&n| n > 0);
            let drop_is_farmable = required_minutes > 0 && drop_required_subs.is_none();
            let drop_campaign_type = if drop_required_subs.is_some() {
                DropCampaignType::SubGift
            } else if drop_is_farmable {
                DropCampaignType::Watch
            } else {
                campaign_type
            };
            let self_edge = drop.self_edge.unwrap_or_default();
            let is_claimed = self_edge.is_claimed.unwrap_or(false);
            let raw_current_minutes = self_edge.current_minutes_watched.unwrap_or(0);
            let current_minutes = if is_claimed {
                raw_current_minutes.max(required_minutes)
            } else {
                raw_current_minutes
            };
            let drop_instance_id = non_empty(self_edge.drop_instance_id);

            let mut benefit_ids: Vec<String> = Vec::new();
            if let Some(edges) = drop.benefit_edges.as_ref() {
                for edge in edges.iter().flatten() {
                    if let Some(bid) = edge
                        .benefit
                        .as_ref()
                        .and_then(|b| non_empty(b.id.clone()))
                    {
                        if !benefit_ids.contains(&bid) {
                            benefit_ids.push(bid);
                        }
                    }
                }
            }

            let first_benefit = drop
                .benefit_edges
                .as_ref()
                .and_then(|edges| {
                    edges
                        .iter()
                        .flatten()
                        .find_map(|edge| edge.benefit.as_ref())
                });

            let benefit_name = first_benefit
                .and_then(|b| non_empty(b.name.clone()))
                .or_else(|| non_empty(drop.name))
                .or_else(|| {
                    if !campaign_name.is_empty() {
                        Some(campaign_name.clone())
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| "Twitch Drop".to_string());

            let image_url = first_benefit
                .and_then(|b| non_empty(b.image_asset_url.clone()))
                .or_else(|| camp_image_url.clone());

            let drop_start = parse_rfc3339_opt(drop.start_at.as_deref()).or(start_at);
            let drop_end = parse_rfc3339_opt(drop.end_at.as_deref()).or(end_at);

            items.push(DropProgressItem {
                drop_id,
                drop_instance_id,
                benefit_ids,
                campaign_id: campaign_id.clone(),
                campaign_name: campaign_name.clone(),
                game_id: game_id.clone(),
                game_name: game_name.clone(),
                benefit_name,
                image_url,
                campaign_image_url: camp_image_url.clone(),
                campaign_description: camp_description.clone(),
                account_link_url: account_link_url.clone(),
                details_url: details_url.clone(),
                current_minutes,
                required_minutes,
                required_subs: drop_required_subs.or(if drop_is_farmable {
                    None
                } else {
                    campaign_required_subs
                }),
                campaign_type: drop_campaign_type,
                is_farmable: drop_is_farmable,
                is_claimed,
                start_at: drop_start,
                end_at: drop_end,
                allowed_channel_ids: allowed_channel_ids.clone(),
                allowed_channel_logins: allowed_channel_logins.clone(),
                allow_is_enabled,
                is_account_connected,
                requires_account_link,
            });
        }

        // Also expose non-farmable event-based reward items (e.g. Support a Streamer / gift subs)
        // so expanded campaign cards show the actual rewards and their unlock condition.
        for ev_drop in raw_event_drops {
            let drop_id = non_empty(ev_drop.id).unwrap_or_default();
            let mut benefit_ids: Vec<String> = Vec::new();
            if let Some(edges) = ev_drop.benefit_edges.as_ref() {
                for edge in edges.iter().flatten() {
                    if let Some(bid) = edge
                        .benefit
                        .as_ref()
                        .and_then(|b| non_empty(b.id.clone()))
                    {
                        if !benefit_ids.contains(&bid) {
                            benefit_ids.push(bid);
                        }
                    }
                }
            }
            let first_benefit = ev_drop.benefit_edges.as_ref().and_then(|edges| {
                edges
                    .iter()
                    .flatten()
                    .find_map(|edge| edge.benefit.as_ref())
            });
            let benefit_name = first_benefit
                .and_then(|b| non_empty(b.name.clone()))
                .or_else(|| non_empty(ev_drop.name))
                .or_else(|| {
                    if !campaign_name.is_empty() {
                        Some(campaign_name.clone())
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| "Twitch Reward".to_string());
            let image_url = first_benefit
                .and_then(|b| non_empty(b.image_asset_url.clone()))
                .or_else(|| camp_image_url.clone());
            let ev_subs = ev_drop
                .required_subs
                .filter(|&n| n > 0)
                .or(campaign_required_subs);
            let ev_type = if ev_subs.is_some() || campaign_type == DropCampaignType::SubGift {
                DropCampaignType::SubGift
            } else {
                DropCampaignType::Other
            };
            let drop_start = parse_rfc3339_opt(ev_drop.start_at.as_deref()).or(start_at);
            let drop_end = parse_rfc3339_opt(ev_drop.end_at.as_deref()).or(end_at);

            items.push(DropProgressItem {
                drop_id,
                drop_instance_id: None,
                benefit_ids,
                campaign_id: campaign_id.clone(),
                campaign_name: campaign_name.clone(),
                game_id: game_id.clone(),
                game_name: game_name.clone(),
                benefit_name,
                image_url,
                campaign_image_url: camp_image_url.clone(),
                campaign_description: camp_description.clone(),
                account_link_url: account_link_url.clone(),
                details_url: details_url.clone(),
                current_minutes: 0,
                required_minutes: 0,
                required_subs: ev_subs,
                campaign_type: ev_type,
                is_farmable: false,
                is_claimed: false,
                start_at: drop_start,
                end_at: drop_end,
                allowed_channel_ids: allowed_channel_ids.clone(),
                allowed_channel_logins: allowed_channel_logins.clone(),
                allow_is_enabled,
                is_account_connected,
                requires_account_link,
            });
        }
    }

    let mut status_pairs: Vec<(String, usize)> = status_counts.into_iter().collect();
    status_pairs.sort_by(|a, b| a.0.cmp(&b.0));
    let mut parts: Vec<String> = status_pairs
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    if skipped_corrupt > 0 {
        parts.push(format!("corrupt={skipped_corrupt}"));
    }

    Ok((
        active_campaigns,
        items,
        DropParseStats {
            raw_total,
            status_breakdown: parts.join(","),
        },
    ))
}

/// Parses `currentUser.inventory.gameEventDrops` into a `benefit_id -> ClaimedBenefitRecord` map.
pub fn parse_game_event_drops(val: &Value) -> HashMap<String, ClaimedBenefitRecord> {
    let mut out: HashMap<String, ClaimedBenefitRecord> = HashMap::new();
    let Some(arr) = val.as_array() else {
        return out;
    };
    for elem in arr {
        let Some(obj) = elem.as_object() else {
            continue;
        };
        let Some(benefit_id) = obj
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
        else {
            continue;
        };
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let total_count = obj
            .get("totalCount")
            .and_then(Value::as_u64)
            .map(|v| v.min(u32::MAX as u64) as u32)
            .unwrap_or(0);
        let last_awarded_at =
            parse_rfc3339_opt(obj.get("lastAwardedAt").and_then(Value::as_str));

        out.entry(benefit_id.clone())
            .and_modify(|existing| {
                existing.total_count = existing.total_count.max(total_count);
                if let Some(ts) = last_awarded_at {
                    if existing.last_awarded_at.map_or(true, |cur| ts > cur) {
                        existing.last_awarded_at = Some(ts);
                    }
                }
                if existing.name.is_none() {
                    existing.name = name.clone();
                }
            })
            .or_insert(ClaimedBenefitRecord {
                benefit_id,
                name,
                total_count,
                last_awarded_at,
            });
    }
    out
}

/// Cross-matches merged `DropProgressItem`s and `ActiveDropCampaign`s against Twitch's global
/// `currentUser.inventory.gameEventDrops` history so rewards already claimed outside the app
/// (browser/mobile) are accurately marked `is_claimed = true`, clamped to `current_minutes = required_minutes`,
/// and completed campaigns are flagged `is_completed = true`.
pub fn apply_claimed_benefits_to_drops(
    drops: &mut [DropProgressItem],
    campaigns: &mut [ActiveDropCampaign],
    claimed_benefits: &HashMap<String, ClaimedBenefitRecord>,
) {
    let tolerance = chrono::Duration::hours(24);
    let camp_dates: HashMap<String, (Option<DateTime<Utc>>, Option<DateTime<Utc>>)> = campaigns
        .iter()
        .filter(|c| !c.id.is_empty())
        .map(|c| (c.id.clone(), (c.start_at, c.end_at)))
        .collect();

    for d in drops.iter_mut() {
        if !d.is_claimed && !claimed_benefits.is_empty() && !d.benefit_ids.is_empty() {
            let (camp_start, camp_end) = camp_dates
                .get(&d.campaign_id)
                .copied()
                .unwrap_or((None, None));
            let effective_start = d.start_at.or(camp_start);
            let effective_end = d.end_at.or(camp_end);

            let matched = d.benefit_ids.iter().any(|bid| {
                let Some(rec) = claimed_benefits.get(bid) else {
                    return false;
                };
                match (rec.last_awarded_at, effective_start) {
                    (Some(awarded_at), Some(start_at)) => {
                        let after_start = awarded_at >= start_at - tolerance;
                        let before_end = effective_end
                            .map(|end_at| awarded_at <= end_at + tolerance)
                            .unwrap_or(true);
                        after_start && before_end
                    }
                    // When dates are absent/unambiguous, trust positive totalCount or presence in gameEventDrops
                    _ => rec.total_count > 0 || rec.last_awarded_at.is_some(),
                }
            });

            if matched {
                d.is_claimed = true;
            }
        }

        if d.is_claimed {
            d.current_minutes = d.current_minutes.max(d.required_minutes);
            d.requires_account_link = false;
        }
    }

    // Recompute campaign-level completion & account-link status from all merged drops
    let mut totals_by_campaign: HashMap<&str, (usize, usize, bool)> = HashMap::new();
    for d in drops.iter() {
        if d.campaign_id.is_empty() {
            continue;
        }
        let entry = totals_by_campaign
            .entry(d.campaign_id.as_str())
            .or_insert((0, 0, false));
        entry.0 += 1;
        if d.is_claimed {
            entry.1 += 1;
            entry.2 = true;
        } else if d.current_minutes > 0 || d.is_account_connected {
            entry.2 = true;
        }
    }

    for camp in campaigns.iter_mut() {
        if let Some(&(total, claimed, any_progressed_or_claimed)) =
            totals_by_campaign.get(camp.id.as_str())
        {
            camp.is_completed = total > 0 && claimed == total;
            if any_progressed_or_claimed {
                camp.requires_account_link = false;
                if claimed > 0 {
                    camp.is_account_connected = true;
                }
            }
        }
    }

    // Also clear `requires_account_link` on every drop of a campaign with any claimed drop
    let claimed_campaigns: HashSet<String> = totals_by_campaign
        .iter()
        .filter(|(_, &(_, claimed, _))| claimed > 0)
        .map(|(cid, _)| (*cid).to_string())
        .collect();
    for d in drops.iter_mut() {
        if claimed_campaigns.contains(&d.campaign_id) {
            d.requires_account_link = false;
            d.is_account_connected = true;
        }
    }
}

/// Merges and deduplicates active Twitch Drop items across:
/// 1. `inventory` (`currentUser.inventory.dropCampaignsInProgress` — always shown),
/// 2. `channel_drops` (`channel.viewerDropCampaigns` on live watched/monitored channels — always shown),
/// 3. `dashboard_drops` (`ViewerDropsDashboard` active campaigns — included when already in progress,
///    matching a monitored channel/game, or representing a global `game: null` Twitch badge campaign).
pub fn merge_drop_progress_items(
    inventory: Vec<DropProgressItem>,
    channel_drops: Vec<DropProgressItem>,
    dashboard_drops: Vec<DropProgressItem>,
    monitored_channel_ids: &HashSet<String>,
    monitored_game_ids: &HashSet<String>,
) -> Vec<DropProgressItem> {
    let mut merged: HashMap<String, DropProgressItem> = HashMap::new();

    let mut upsert = |item: DropProgressItem| {
        let key = if !item.drop_id.is_empty() {
            format!("{}::{}", item.campaign_id, item.drop_id)
        } else {
            format!("{}::{}", item.campaign_id, item.benefit_name)
        };
        if let Some(existing) = merged.get_mut(&key) {
            existing.current_minutes = existing.current_minutes.max(item.current_minutes);
            existing.required_minutes = existing.required_minutes.max(item.required_minutes);
            existing.is_claimed = existing.is_claimed || item.is_claimed;
            if existing.drop_instance_id.is_none() {
                existing.drop_instance_id = item.drop_instance_id;
            }
            for bid in item.benefit_ids {
                if !existing.benefit_ids.contains(&bid) {
                    existing.benefit_ids.push(bid);
                }
            }
            if existing.is_claimed {
                existing.current_minutes = existing.current_minutes.max(existing.required_minutes);
            }
            if existing.image_url.is_none() {
                existing.image_url = item.image_url;
            }
            if existing.campaign_image_url.is_none() {
                existing.campaign_image_url = item.campaign_image_url;
            }
            if existing.campaign_description.is_none() {
                existing.campaign_description = item.campaign_description;
            }
            if existing.account_link_url.is_none() {
                existing.account_link_url = item.account_link_url;
            }
            if existing.details_url.is_none() {
                existing.details_url = item.details_url;
            }
            if existing.required_subs.is_none() {
                existing.required_subs = item.required_subs;
            }
            if existing.required_minutes > 0 && existing.required_subs.unwrap_or(0) == 0 {
                existing.is_farmable = true;
                existing.campaign_type = DropCampaignType::Watch;
            } else if existing.required_subs.unwrap_or(0) > 0
                || item.campaign_type == DropCampaignType::SubGift
            {
                existing.is_farmable = false;
                existing.campaign_type = DropCampaignType::SubGift;
            } else if !item.is_farmable && existing.required_minutes == 0 {
                existing.is_farmable = false;
                existing.campaign_type = item.campaign_type;
            }
            if existing.game_id.is_none() {
                existing.game_id = item.game_id;
            }
            if existing.game_name.is_none() {
                existing.game_name = item.game_name;
            }
            if existing.campaign_name.is_empty() && !item.campaign_name.is_empty() {
                existing.campaign_name = item.campaign_name;
            }
            if existing.end_at.is_none() {
                existing.end_at = item.end_at;
            }
            if existing.start_at.is_none() {
                existing.start_at = item.start_at;
            }
            existing.allow_is_enabled = existing.allow_is_enabled || item.allow_is_enabled;
            existing.is_account_connected =
                existing.is_account_connected || item.is_account_connected;
            existing.requires_account_link = (existing.requires_account_link
                || item.requires_account_link)
                && !existing.is_account_connected;
            for ch_id in item.allowed_channel_ids {
                if !existing.allowed_channel_ids.iter().any(|c| c == &ch_id) {
                    existing.allowed_channel_ids.push(ch_id);
                }
            }
            for ch_login in item.allowed_channel_logins {
                if !existing
                    .allowed_channel_logins
                    .iter()
                    .any(|c| c.eq_ignore_ascii_case(&ch_login))
                {
                    existing.allowed_channel_logins.push(ch_login);
                }
            }
        } else {
            merged.insert(key, item);
        }
    };

    for item in inventory {
        upsert(item);
    }
    for item in channel_drops {
        upsert(item);
    }
    // Include ALL active Twitch Drop campaigns from ViewerDropsDashboard (not only monitored games)
    let _ = (monitored_channel_ids, monitored_game_ids);
    for item in dashboard_drops {
        upsert(item);
    }

    let mut list: Vec<DropProgressItem> = merged.into_values().collect();

    // Cross-drop campaign check: if ANY drop in a campaign has progressed, been claimed,
    // or is connected, NO drop in that campaign requires account linking.
    let mut progressed_or_linked_campaigns: HashSet<String> = HashSet::new();
    for d in &list {
        if !d.campaign_id.is_empty()
            && (d.current_minutes > 0 || d.is_claimed || d.is_account_connected)
        {
            progressed_or_linked_campaigns.insert(d.campaign_id.clone());
        }
    }
    for d in &mut list {
        let has_game = d.game_id.is_some() || d.game_name.is_some();
        let camp_progressed = !d.campaign_id.is_empty()
            && progressed_or_linked_campaigns.contains(&d.campaign_id);
        if !is_valid_external_account_link_url(d.account_link_url.as_deref())
            || !has_game
            || d.is_account_connected
            || d.current_minutes > 0
            || d.is_claimed
            || camp_progressed
        {
            d.requires_account_link = false;
        }
    }

    list.sort_by(|a, b| {
        let rank = |d: &DropProgressItem| -> u8 {
            if !d.is_claimed && d.required_minutes > 0 && d.current_minutes >= d.required_minutes {
                0 // Ready to claim first
            } else if !d.is_claimed && d.current_minutes > 0 {
                1 // Active in-progress
            } else if !d.is_claimed {
                2 // Available / watching
            } else {
                3 // Already claimed
            }
        };
        rank(a)
            .cmp(&rank(b))
            .then_with(|| b.current_minutes.cmp(&a.current_minutes))
            .then_with(|| a.campaign_name.cmp(&b.campaign_name))
            .then_with(|| a.required_minutes.cmp(&b.required_minutes))
            .then_with(|| a.drop_id.cmp(&b.drop_id))
    });
    list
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

    #[test]
    fn parses_badge_campaign_with_null_game_and_optional_fields() {
        let raw = json!([
            {
                "id": "camp-badge-1",
                "name": "Twitch Global Badge Event",
                "status": "ACTIVE",
                "startAt": null,
                "endAt": "2026-12-31T23:59:59Z",
                "accountLinkURL": null,
                "imageURL": "https://static-cdn.jtvnw.net/badge-campaign.png",
                "game": null,
                "allow": {
                    "isEnabled": false,
                    "channels": null
                },
                "timeBasedDrops": [
                    {
                        "id": "drop-badge-t1",
                        "name": "Tier 1 Badge",
                        "requiredMinutesWatched": 15,
                        "benefitEdges": [
                            {
                                "benefit": {
                                    "id": "ben-1",
                                    "name": "Exclusive Event Badge",
                                    "imageAssetURL": null
                                }
                            }
                        ],
                        "self": {
                            "currentMinutesWatched": 3,
                            "dropInstanceID": null,
                            "isClaimed": false
                        }
                    }
                ]
            }
        ]);

        let (camps, items) = parse_drop_campaigns(&raw, Some("ch-42"), true, "Test").unwrap();
        assert_eq!(camps.len(), 1);
        assert_eq!(camps[0].game_id, None);
        assert_eq!(camps[0].game_name, None);
        assert_eq!(camps[0].allowed_channel_ids, vec!["ch-42".to_string()]);

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].drop_id, "drop-badge-t1");
        assert_eq!(items[0].game_id, None);
        assert_eq!(items[0].game_name, None);
        assert_eq!(items[0].benefit_name, "Exclusive Event Badge");
        assert_eq!(
            items[0].image_url.as_deref(),
            Some("https://static-cdn.jtvnw.net/badge-campaign.png")
        );
        assert_eq!(items[0].current_minutes, 3);
        assert_eq!(items[0].required_minutes, 15);
    }

    #[test]
    fn tolerant_campaign_parser_survives_malformed_entries_and_null_nested_items() {
        let raw = json!([
            {
                "id": "camp-ok-1",
                "name": "Rust Twitch Drops",
                "status": "ACTIVE",
                "game": { "id": "263490", "displayName": "Rust" },
                "allow": { "isEnabled": true, "channels": [null, { "id": "99", "name": "streamer1" }] },
                "timeBasedDrops": [
                    null,
                    {
                        "id": "d-1",
                        "name": "Rust Skin",
                        "requiredMinutesWatched": 60,
                        "benefitEdges": [null, { "benefit": { "id": "b-1", "name": "Door Skin" } }]
                    }
                ]
            },
            {
                "id": 12345,
                "name": ["corrupt-type-should-not-abort-array"]
            },
            {
                "id": "camp-upcoming",
                "name": "Future Campaign",
                "status": "UPCOMING",
                "game": { "id": "1", "displayName": "Upcoming Game" }
            },
            {
                "id": "camp-ok-2",
                "name": "Valorant Drops",
                "status": "ACTIVE",
                "game": { "id": "516575", "displayName": "VALORANT" }
            }
        ]);

        let (camps, items, stats) =
            parse_drop_campaigns_with_stats(&raw, None, true, "ViewerDropsDashboard").unwrap();
        assert_eq!(stats.raw_total, 4);
        assert_eq!(camps.len(), 2);
        assert_eq!(items.len(), 1);
        assert_eq!(camps[0].allowed_channel_ids, vec!["99".to_string()]);
        assert_eq!(camps[0].allowed_channel_logins, vec!["streamer1".to_string()]);
        assert!(stats.status_breakdown.contains("ACTIVE=2"));
        assert!(stats.status_breakdown.contains("UPCOMING=1"));
        assert!(stats.status_breakdown.contains("corrupt=1"));
    }

    #[test]
    fn detects_empty_data_glitch_payloads() {
        assert!(is_empty_data_glitch(&json!({ "data": {} })));
        assert!(is_empty_data_glitch(&json!([{ "data": {} }])));
        assert!(!is_empty_data_glitch(&json!({ "data": { "currentUser": null } })));
        assert!(!is_empty_data_glitch(&json!({
            "data": {},
            "errors": [{ "message": "PersistedQueryNotFound" }]
        })));
    }

    #[test]
    fn parses_public_drops_catalog_payload_and_filters_expired_and_upcoming() {
        let now = DateTime::parse_from_rfc3339("2026-12-07T23:20:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let payload = json!({
            "lastUpdatedAt": "2026-12-07T23:18:00Z",
            "refreshIntervalSeconds": 60,
            "data": [
                {
                    "gameId": "263490",
                    "gameDisplayName": "Rust",
                    "gameBoxArtURL": "https://static-cdn.jtvnw.net/ttv-boxart/263490-120x160.jpg",
                    "rewards": [
                        {
                            "id": "camp-active-1",
                            "name": "Rust Drops Round 54",
                            "status": "ACTIVE",
                            "startAt": "2026-12-01T00:00:00Z",
                            "endAt": "2026-12-10T23:59:59Z",
                            "accountLinkURL": "https://twitch.facepunch.com/",
                            "game": { "id": "263490", "displayName": "Rust" },
                            "allow": {
                                "isEnabled": true,
                                "channels": [{ "id": "101", "name": "ruststreamer", "displayName": "RustStreamer" }]
                            },
                            "timeBasedDrops": [
                                {
                                    "id": "drop-1",
                                    "name": "Door Skin",
                                    "requiredMinutesWatched": 120,
                                    "benefitEdges": [{ "benefit": { "id": "b1", "name": "AK Skin", "imageAssetURL": "https://img/ak.png" } }]
                                }
                            ]
                        },
                        {
                            "id": "camp-expired",
                            "name": "Old Campaign",
                            "status": "ACTIVE",
                            "startAt": "2026-11-01T00:00:00Z",
                            "endAt": "2026-12-07T20:00:00Z",
                            "game": { "id": "263490", "displayName": "Rust" }
                        },
                        {
                            "id": "camp-upcoming",
                            "name": "Future Campaign",
                            "status": "UPCOMING",
                            "startAt": "2026-12-20T00:00:00Z",
                            "endAt": "2026-12-25T00:00:00Z",
                            "game": { "id": "263490", "displayName": "Rust" }
                        }
                    ]
                }
            ]
        });

        let (camps, drops) = parse_public_drops_catalog(&payload, now).unwrap();
        assert_eq!(camps.len(), 1);
        assert_eq!(camps[0].id, "camp-active-1");
        assert_eq!(
            camps[0].image_url.as_deref(),
            Some("https://static-cdn.jtvnw.net/ttv-boxart/263490-120x160.jpg")
        );
        assert!(!camps[0].requires_account_link);
        assert_eq!(camps[0].allowed_channel_logins, vec!["ruststreamer".to_string()]);
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].benefit_name, "AK Skin");
        assert_eq!(drops[0].required_minutes, 120);

        // Stale snapshot (> 30 min old) must be rejected
        let stale = json!({
            "lastUpdatedAt": "2026-12-07T20:00:00Z",
            "refreshIntervalSeconds": 60,
            "data": []
        });
        assert!(parse_public_drops_catalog(&stale, now).is_err());
    }

    #[test]
    fn classifies_watch_sub_gift_and_other_drop_campaigns_accurately() {
        let raw = json!([
            {
                "__typename": "DropCampaign",
                "id": "camp-watch",
                "name": "Valorant Watch Drops",
                "status": "ACTIVE",
                "detailsURL": "https://www.twitch.tv/drops/campaigns",
                "game": { "id": "516575", "displayName": "VALORANT" },
                "timeBasedDrops": [
                    {
                        "id": "d-watch-1",
                        "name": "30 min Spray",
                        "requiredMinutesWatched": 30,
                        "requiredSubs": 0,
                        "benefitEdges": [{ "benefit": { "id": "b1", "name": "Spray" } }]
                    }
                ]
            },
            {
                "__typename": "DropCampaign",
                "id": "camp-sub-explicit",
                "name": "Support a Streamer",
                "description": "Gift 2 subscriptions to unlock the exclusive mount.",
                "status": "ACTIVE",
                "detailsURL": "https://blog.twitch.tv/support-a-streamer",
                "game": { "id": "263490", "displayName": "Rust" },
                "timeBasedDrops": [
                    {
                        "id": "d-sub-1",
                        "name": "Mount Reward",
                        "requiredMinutesWatched": 0,
                        "requiredSubs": 2,
                        "benefitEdges": [{ "benefit": { "id": "b2", "name": "Exclusive Mount" } }]
                    }
                ]
            },
            {
                "__typename": "RewardCampaign",
                "id": "camp-reward-typename",
                "name": "Support a Streamer — Exclusive Badge",
                "description": "Purchase or gift 3 new subscriptions on any participating channel.",
                "status": "ACTIVE",
                "detailsURL": "https://www.twitch.tv/drops/campaigns",
                "game": { "id": "33214", "displayName": "Fortnite" },
                "timeBasedDrops": [],
                "eventBasedDrops": [
                    {
                        "id": "ev-1",
                        "name": "Sub Gift Skin",
                        "benefitEdges": [{ "benefit": { "id": "b3", "name": "Glider Skin" } }]
                    }
                ]
            },
            {
                "__typename": "DropCampaign",
                "id": "camp-other-event",
                "name": "Special Partner Quest",
                "description": "Complete the in-game event challenge.",
                "status": "ACTIVE",
                "game": { "id": "123", "displayName": "Indie Quest" },
                "timeBasedDrops": [],
                "eventBasedDrops": [
                    {
                        "id": "ev-2",
                        "name": "Quest Trophy",
                        "benefitEdges": [{ "benefit": { "id": "b4", "name": "Golden Trophy" } }]
                    }
                ]
            }
        ]);

        let (camps, items) = parse_drop_campaigns(&raw, None, true, "Test").unwrap();
        assert_eq!(camps.len(), 4);

        let watch = camps.iter().find(|c| c.id == "camp-watch").unwrap();
        assert_eq!(watch.campaign_type, DropCampaignType::Watch);
        assert!(watch.is_farmable);
        assert_eq!(watch.required_subs, None);

        let sub_exp = camps.iter().find(|c| c.id == "camp-sub-explicit").unwrap();
        assert_eq!(sub_exp.campaign_type, DropCampaignType::SubGift);
        assert!(!sub_exp.is_farmable);
        assert_eq!(sub_exp.required_subs, Some(2));
        assert_eq!(
            sub_exp.details_url.as_deref(),
            Some("https://blog.twitch.tv/support-a-streamer")
        );

        let sub_rew = camps.iter().find(|c| c.id == "camp-reward-typename").unwrap();
        assert_eq!(sub_rew.campaign_type, DropCampaignType::SubGift);
        assert!(!sub_rew.is_farmable);
        assert_eq!(sub_rew.required_subs, Some(3));

        let other = camps.iter().find(|c| c.id == "camp-other-event").unwrap();
        assert_eq!(other.campaign_type, DropCampaignType::Other);
        assert!(!other.is_farmable);
        assert_eq!(other.required_subs, None);

        // Event-based drops should still surface as non-farmable reward items for the expanded UI
        let ev_item = items.iter().find(|i| i.drop_id == "ev-1").unwrap();
        assert!(!ev_item.is_farmable);
        assert_eq!(ev_item.campaign_type, DropCampaignType::SubGift);
        assert_eq!(ev_item.required_subs, Some(3));
        assert_eq!(ev_item.benefit_name, "Glider Skin");
    }

    #[test]
    fn detects_externally_claimed_campaigns_from_game_event_drops() {
        let raw_dashboard = json!([
            {
                "id": "camp-done-outside",
                "name": "Rust Round 54",
                "status": "ACTIVE",
                "startAt": "2026-12-01T00:00:00Z",
                "endAt": "2026-12-10T23:59:59Z",
                "accountLinkURL": "https://twitch.facepunch.com/",
                "game": { "id": "263490", "displayName": "Rust" },
                "self": { "isAccountConnected": false },
                "timeBasedDrops": [
                    {
                        "id": "drop-1",
                        "name": "Door Skin",
                        "requiredMinutesWatched": 60,
                        "benefitEdges": [{ "benefit": { "id": "ben-door-1", "name": "Rust Door" } }]
                    },
                    {
                        "id": "drop-2",
                        "name": "AK Skin",
                        "requiredMinutesWatched": 120,
                        "benefitEdges": [{ "benefit": { "id": "ben-ak-2", "name": "Rust AK" } }]
                    }
                ]
            },
            {
                "id": "camp-old-award-ignored",
                "name": "Recurring Crate",
                "status": "ACTIVE",
                "startAt": "2026-12-05T00:00:00Z",
                "endAt": "2026-12-15T23:59:59Z",
                "game": { "id": "123", "displayName": "Some Game" },
                "timeBasedDrops": [
                    {
                        "id": "drop-rec-1",
                        "name": "Loot Box",
                        "requiredMinutesWatched": 60,
                        "benefitEdges": [{ "benefit": { "id": "ben-old-crate", "name": "Loot Box" } }]
                    }
                ]
            }
        ]);

        let (mut campaigns, mut drops) =
            parse_drop_campaigns(&raw_dashboard, None, true, "Test").unwrap();

        let game_event_drops = json!([
            {
                "id": "ben-door-1",
                "name": "Rust Door",
                "totalCount": 1,
                "lastAwardedAt": "2026-12-02T14:30:00Z"
            },
            {
                "id": "ben-ak-2",
                "name": "Rust AK",
                "totalCount": 1,
                "lastAwardedAt": "2026-12-02T16:30:00Z"
            },
            {
                "id": "ben-old-crate",
                "name": "Loot Box",
                "totalCount": 2,
                "lastAwardedAt": "2026-10-01T12:00:00Z"
            }
        ]);

        let claimed_map = parse_game_event_drops(&game_event_drops);
        apply_claimed_benefits_to_drops(&mut drops, &mut campaigns, &claimed_map);

        let done_camp = campaigns
            .iter()
            .find(|c| c.id == "camp-done-outside")
            .unwrap();
        assert!(done_camp.is_completed);
        assert!(!done_camp.requires_account_link);

        let d1 = drops.iter().find(|d| d.drop_id == "drop-1").unwrap();
        assert!(d1.is_claimed);
        assert_eq!(d1.current_minutes, 60);
        let d2 = drops.iter().find(|d| d.drop_id == "drop-2").unwrap();
        assert!(d2.is_claimed);
        assert_eq!(d2.current_minutes, 120);

        // Old award from October must NOT mark a December campaign as claimed
        let rec_camp = campaigns
            .iter()
            .find(|c| c.id == "camp-old-award-ignored")
            .unwrap();
        assert!(!rec_camp.is_completed);
        let d_rec = drops.iter().find(|d| d.drop_id == "drop-rec-1").unwrap();
        assert!(!d_rec.is_claimed);
        assert_eq!(d_rec.current_minutes, 0);
    }

    #[test]
    fn merges_and_deduplicates_inventory_channel_and_dashboard_drops() {
        let base_inv = DropProgressItem {
            drop_id: "d1".into(),
            drop_instance_id: None,
            benefit_ids: vec!["ben-1".into()],
            campaign_id: "c1".into(),
            campaign_name: "Badge Campaign".into(),
            game_id: None,
            game_name: None,
            benefit_name: "Cool Badge".into(),
            image_url: None,
            campaign_image_url: None,
            campaign_description: None,
            account_link_url: None,
            details_url: None,
            current_minutes: 5,
            required_minutes: 15,
            required_subs: None,
            campaign_type: DropCampaignType::Watch,
            is_farmable: true,
            is_claimed: false,
            start_at: None,
            end_at: None,
            allowed_channel_ids: vec![],
            allowed_channel_logins: vec![],
            allow_is_enabled: false,
            is_account_connected: true,
            requires_account_link: false,
        };
        let from_chan = DropProgressItem {
            drop_id: "d1".into(),
            drop_instance_id: Some("inst-1".into()),
            benefit_ids: vec![],
            campaign_id: "c1".into(),
            campaign_name: "Badge Campaign".into(),
            game_id: None,
            game_name: None,
            benefit_name: "Cool Badge".into(),
            image_url: Some("https://img/badge.png".into()),
            campaign_image_url: None,
            campaign_description: None,
            account_link_url: None,
            details_url: None,
            current_minutes: 15,
            required_minutes: 15,
            required_subs: None,
            campaign_type: DropCampaignType::Watch,
            is_farmable: true,
            is_claimed: false,
            start_at: None,
            end_at: None,
            allowed_channel_ids: vec!["ch-1".into()],
            allowed_channel_logins: vec!["streamer1".into()],
            allow_is_enabled: false,
            is_account_connected: true,
            requires_account_link: false,
        };
        let unrelated_game = DropProgressItem {
            drop_id: "d-other".into(),
            drop_instance_id: None,
            benefit_ids: vec![],
            campaign_id: "c-other".into(),
            campaign_name: "Unrelated Game".into(),
            game_id: Some("99999".into()),
            game_name: Some("Other Game".into()),
            benefit_name: "Skin".into(),
            image_url: None,
            campaign_image_url: None,
            campaign_description: None,
            account_link_url: None,
            details_url: None,
            current_minutes: 0,
            required_minutes: 60,
            required_subs: None,
            campaign_type: DropCampaignType::Watch,
            is_farmable: true,
            is_claimed: false,
            start_at: None,
            end_at: None,
            allowed_channel_ids: vec![],
            allowed_channel_logins: vec![],
            allow_is_enabled: false,
            is_account_connected: false,
            requires_account_link: false,
        };

        let monitored_channels: HashSet<String> = ["ch-1".to_string()].into_iter().collect();
        let monitored_games: HashSet<String> = ["490377".to_string()].into_iter().collect();

        let merged = merge_drop_progress_items(
            vec![base_inv],
            vec![from_chan],
            vec![unrelated_game],
            &monitored_channels,
            &monitored_games,
        );

        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].drop_id, "d1");
        assert_eq!(merged[0].current_minutes, 15);
        assert_eq!(merged[0].drop_instance_id.as_deref(), Some("inst-1"));
        assert_eq!(merged[0].image_url.as_deref(), Some("https://img/badge.png"));
        assert_eq!(merged[0].allowed_channel_ids, vec!["ch-1".to_string()]);
        assert_eq!(merged[1].drop_id, "d-other");
    }

    #[test]
    fn extracts_graphql_errors_from_http_200_single_and_batch_responses() {
        let req_single = json!({ "operationName": "Inventory" });
        let resp_single = json!({
            "errors": [
                {
                    "message": "PersistedQueryNotFound",
                    "extensions": { "code": "PERSISTED_QUERY_NOT_FOUND" }
                }
            ]
        });
        let errs = extract_http200_gql_errors(&req_single, &resp_single);
        assert_eq!(errs.len(), 1);
        assert_eq!(errs[0].0, "Inventory");
        assert!(errs[0].1.contains("PersistedQueryNotFound"));

        let req_batch = json!([
            { "operationName": "ChannelPointsContext" },
            { "operationName": "ChannelDropCampaigns" }
        ]);
        let resp_batch = json!([
            { "data": { "user": { "id": "1" } } },
            { "errors": [{ "message": "service error" }] }
        ]);
        let batch_errs = extract_http200_gql_errors(&req_batch, &resp_batch);
        assert_eq!(batch_errs.len(), 1);
        assert_eq!(batch_errs[0].0, "ChannelDropCampaigns");
        assert_eq!(batch_errs[0].1, "service error");
    }

    #[test]
    fn requires_account_link_is_false_for_badges_twitch_urls_null_self_and_progressed_campaigns() {
        // 1. Native Twitch badge (game = None) even if self.isAccountConnected == Some(false) -> FALSE
        assert!(!compute_requires_account_link(
            Some("https://example.com/link"),
            false,
            Some(false),
            false
        ));
        // 2. Empty or twitch.tv/drops URL -> FALSE
        assert!(!compute_requires_account_link(None, true, Some(false), false));
        assert!(!compute_requires_account_link(Some("   "), true, Some(false), false));
        assert!(!compute_requires_account_link(
            Some("https://www.twitch.tv/drops/campaigns"),
            true,
            Some(false),
            false
        ));
        // 3. self.isAccountConnected == None or Some(true) -> FALSE
        assert!(!compute_requires_account_link(
            Some("https://www.seaofthieves.com/twitch-drops"),
            true,
            None,
            false
        ));
        assert!(!compute_requires_account_link(
            Some("https://www.seaofthieves.com/twitch-drops"),
            true,
            Some(true),
            false
        ));
        // 4. Already progressed or claimed -> FALSE
        assert!(!compute_requires_account_link(
            Some("https://www.seaofthieves.com/twitch-drops"),
            true,
            Some(false),
            true
        ));
        // 5. All 4 conditions met -> TRUE!
        assert!(compute_requires_account_link(
            Some("https://www.seaofthieves.com/twitch-drops"),
            true,
            Some(false),
            false
        ));
    }

    #[test]
    fn detects_integrity_check_failed_and_builds_playback_variables_with_platform() {
        let err_single = json!({
            "errors": [
                {
                    "message": "failed integrity check",
                    "extensions": { "code": "IntegrityCheckFailed" }
                }
            ]
        });
        assert!(has_integrity_check_failed(&err_single));

        let err_batch = json!([
            { "data": { "ok": true } },
            { "errors": [{ "message": "failed integrity check" }] }
        ]);
        assert!(has_integrity_check_failed(&err_batch));
        assert!(!has_integrity_check_failed(&json!({ "data": { "ok": true } })));

        let vars = build_playback_access_token_variables("MyStreamer");
        assert_eq!(vars["isLive"], true);
        assert_eq!(vars["login"], "mystreamer");
        assert_eq!(vars["isVod"], false);
        assert_eq!(vars["vodID"], "");
        assert_eq!(vars["playerType"], "site");
        assert_eq!(vars["platform"], "web");

        let valid_tok = json!({
            "data": {
                "streamPlaybackAccessToken": {
                    "value": "{\"channel\":\"mystreamer\"}",
                    "signature": "abcdef123456"
                }
            }
        });
        assert!(has_valid_playback_token(&valid_tok));
        assert!(!has_valid_playback_token(&json!({ "data": { "streamPlaybackAccessToken": { "value": "x", "signature": "" } } })));
    }

    #[test]
    fn parses_playback_token_metadata_user_id_and_forbidden_flag() {
        let anon_raw = r#"{"channel":"eslcs","platform":"web","player_type":"site","user_id":null,"authorization":{"forbidden":false,"reason":""}}"#;
        let anon = parse_playback_token_metadata(anon_raw);
        assert_eq!(anon.user_id, None);
        assert!(!anon.forbidden);
        assert_eq!(anon.channel.as_deref(), Some("eslcs"));

        let auth_raw = r#"{"channel":"eslcs","platform":"web","player_type":"site","user_id":12345678,"authorization":{"forbidden":false,"reason":""}}"#;
        let auth = parse_playback_token_metadata(auth_raw);
        assert_eq!(auth.user_id.as_deref(), Some("12345678"));
        assert!(!auth.forbidden);

        let forb_raw = r#"{"channel":"subonly","user_id":"999","authorization":{"forbidden":true,"reason":"SUBSCRIBER_ONLY"}}"#;
        let forb = parse_playback_token_metadata(forb_raw);
        assert_eq!(forb.user_id.as_deref(), Some("999"));
        assert!(forb.forbidden);
        assert_eq!(forb.forbidden_reason.as_deref(), Some("SUBSCRIBER_ONLY"));
    }

    #[test]
    fn parses_drop_current_session_context_response() {
        let resp = json!({
            "data": {
                "currentUser": {
                    "id": "123",
                    "dropCurrentSession": {
                        "dropID": "drop-abc-1",
                        "currentMinutesWatched": 14,
                        "requiredMinutesWatched": 60,
                        "channel": { "id": "98765", "displayName": "Streamer" },
                        "game": { "id": "490377", "displayName": "Sea of Thieves" }
                    }
                }
            }
        });
        let sess = parse_drop_current_session(&resp).unwrap();
        assert_eq!(sess.drop_id, "drop-abc-1");
        assert_eq!(sess.current_minutes_watched, 14);
        assert_eq!(sess.required_minutes_watched, 60);
        assert_eq!(sess.channel_id.as_deref(), Some("98765"));
        assert_eq!(sess.game_name.as_deref(), Some("Sea of Thieves"));

        let null_resp = json!({
            "data": { "currentUser": { "id": "123", "dropCurrentSession": null } }
        });
        assert_eq!(parse_drop_current_session(&null_resp), None);
    }

    #[test]
    fn parses_channel_chatters_presence_complete_and_partial_samples() {
        let complete_present = json!({
            "data": {
                "user": {
                    "channel": {
                        "chatters": {
                            "count": 3,
                            "broadcasters": [{ "login": "streamer" }],
                            "moderators": [{ "login": "wizebot" }],
                            "vips": [],
                            "viewers": [{ "login": "nkmsonny" }]
                        }
                    }
                }
            }
        });
        let res = parse_channel_chatters_presence(&complete_present, "NkmSonny").unwrap();
        assert_eq!(res.total_count, 3);
        assert_eq!(res.sampled_count, 3);
        assert!(res.user_present);
        assert!(res.is_complete_list);

        let complete_missing = json!({
            "data": {
                "user": {
                    "channel": {
                        "chatters": {
                            "count": 2,
                            "broadcasters": [{ "login": "streamer" }],
                            "moderators": [{ "login": "streamelements" }],
                            "vips": [],
                            "viewers": []
                        }
                    }
                }
            }
        });
        let res_miss = parse_channel_chatters_presence(&complete_missing, "nkmsonny").unwrap();
        assert!(!res_miss.user_present);
        assert!(res_miss.is_complete_list);

        let partial_large = json!({
            "data": {
                "user": {
                    "channel": {
                        "chatters": {
                            "count": 7600,
                            "broadcasters": [],
                            "moderators": [{ "login": "wizebot" }],
                            "vips": [],
                            "viewers": [{ "login": "alice" }, { "login": "bob" }]
                        }
                    }
                }
            }
        });
        let res_partial = parse_channel_chatters_presence(&partial_large, "nkmsonny").unwrap();
        assert!(!res_partial.user_present);
        assert!(!res_partial.is_complete_list);
    }
}
