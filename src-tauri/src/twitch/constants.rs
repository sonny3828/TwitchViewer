pub const GQL_URL: &str = "https://gql.twitch.tv/gql";
pub const OAUTH_DEVICE_URL: &str = "https://id.twitch.tv/oauth2/device";
pub const OAUTH_TOKEN_URL: &str = "https://id.twitch.tv/oauth2/token";
pub const OAUTH_VALIDATE_URL: &str = "https://id.twitch.tv/oauth2/validate";
pub const HERMES_WS_URL: &str = "wss://hermes.twitch.tv/v1";
pub const IRC_WS_URL: &str = "wss://irc-ws.chat.twitch.tv:443";
pub const SPADE_FALLBACK_URL: &str = "https://spade.twitch.tv/track";

/// Public, cookie-less, token-free Twitch Drops metadata catalog fallback used ONLY when
/// Twitch's `ViewerDropsDashboard` is restricted on the active OAuth Client-ID (e.g. Smart TV
/// Device Code Flow returning `dropCampaigns: null` / `IntegrityCheckFailed`).
/// Authentication, Inventory progress, watch heartbeats, and Drop claims always stay 100% direct to Twitch.
pub const PUBLIC_DROPS_CATALOG_URL: &str = "https://twitch-drops-api.sunkwi.com/v2/drops";

/// Official Twitch Android/TV first-party Client-ID supporting OAuth Device Code Flow
/// (`https://id.twitch.tv/oauth2/device` -> `twitch.tv/activate`), GQL ChannelPoints/Drops,
/// Spade, Hermes, and IRC.
pub const CLIENT_ID_DEVICE_TV: &str = "ue6666qo983tsx6so1t0vnawi233wa";

/// Official Twitch Web first-party Client-ID (used for browser `auth-token` cookies on
/// GQL, Spade, Hermes, and IRC).
pub const CLIENT_ID_WEB: &str = "kimne78kx3ncx6brgo4mv6wki5h1ko";

/// Official Twitch Android mobile app first-party Client-ID (used by TwitchDropsMiner for
/// Drops GraphQL operations to avoid Web Kasada `IntegrityCheckFailed` rejections).
pub const CLIENT_ID_ANDROID: &str = "kd1unb4b3q4t58fwlpcbzcbnm76a8fp";

/// Consistent Android Twitch mobile User-Agent paired with `CLIENT_ID_ANDROID`.
pub const ANDROID_USER_AGENT: &str = "Dalvik/2.1.0 (Linux; U; Android 16; SM-S911B Build/TP1A.220624.014) tv.twitch.android.app/31.8.0/3108006";

/// Requested scopes when using a custom third-party Client-ID with Device Code Flow.
pub const DEVICE_FLOW_SCOPES_WITH_CHAT: &str = "user:read:email chat:read chat:edit";

/// Default scopes for Twitch first-party TV Device Code Flow (empty = full TV app scope
/// covering GQL Channel Points, Drops, Hermes, and IRC).
pub const DEVICE_FLOW_SCOPES_FIRST_PARTY: &str = "";

pub const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Maximum operations sent in a single batched GraphQL POST (Twitch hard limit is 35).
pub const GQL_MAX_BATCH_SIZE: usize = 25;

/// Persisted query SHA-256 hashes used by Twitch first-party GQL mutations/queries
/// (inline GraphQL fallbacks are used automatically whenever Twitch rotates a hash).
pub const HASH_CLAIM_COMMUNITY_POINTS: &str =
    "46aaeebe02c99afdf4fc97c7c0cba964124bf6b0af229395f1f6d1feed05b3d0";
pub const HASH_CLAIM_DROP_REWARDS: &str =
    "a455deea71bdc9015b78eb49f4acfbce8baa7ccbedd28e549bb025bd0f751930";
pub const HASH_JOIN_RAID: &str =
    "c6a332a86d1087fbbb1a8623aa01bd1313d2386e7c63be60fdb2d1901f01a4ae";
pub const HASH_CLAIM_MOMENT: &str =
    "e2d67415aead910f7f9ceb45a77b750a1e1d9622c936d832328a0689e054db62";
pub const HASH_PLAYBACK_ACCESS_TOKEN: &str =
    "ed230aa1e33e07eebb8928504583da78a5173989fadfb1ac94be06a04f3cdbe9";
pub const HASH_DROPS_INVENTORY: &str =
    "8337eb8541b314040b0edde0c09c5c7a2783ba1960aa9edfbf3bac16d0fec404";
pub const HASH_DROPS_DASHBOARD: &str =
    "c16bb890cc8ce7647a96ee69cd313d423a378a3dedadf630a1017cde18975feb";
pub const HASH_DROPS_CAMPAIGN_DETAILS: &str =
    "039277bf98f3130929262cc7c6efd9c141ca3749cb6dca442fc8ead9a53f77c1";
pub const HASH_DROPS_AVAILABLE: &str =
    "782dad0f032942260171d2d80a654f88bdd0c5a9dddc392e9bc92218a0f42d20";
pub const HASH_DROP_CURRENT_SESSION: &str =
    "4d06b702d25d652afb9ef835d2a550031f1cf762b193523a92166f40ea3d142b";
