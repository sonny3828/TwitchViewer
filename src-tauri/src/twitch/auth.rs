use chrono::{Duration, Utc};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{AppError, AppResult};
use crate::models::state::AuthSummary;
use crate::storage::secrets::{self, StoredSession};
use crate::twitch::constants::{
    CLIENT_ID_DEVICE_TV, CLIENT_ID_WEB, DEVICE_FLOW_SCOPES_FIRST_PARTY,
    DEVICE_FLOW_SCOPES_WITH_CHAT, GQL_URL, OAUTH_DEVICE_URL, OAUTH_TOKEN_URL, OAUTH_VALIDATE_URL,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceCodeStart {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
    pub client_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum DevicePollResult {
    Pending,
    SlowDown,
    Expired,
    Denied,
    Authorized { summary: AuthSummary },
}

#[derive(Debug, Deserialize)]
struct DeviceCodeResponse {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: u64,
}

#[derive(Debug, Deserialize)]
struct TokenSuccessResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: Option<i64>,
    #[serde(default)]
    scope: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct TokenErrorResponse {
    message: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ValidateResponse {
    pub client_id: String,
    pub login: String,
    pub user_id: String,
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
    pub expires_in: Option<i64>,
}

/// Starts Twitch OAuth Device Code Flow (`POST https://id.twitch.tv/oauth2/device`,
/// `application/x-www-form-urlencoded`).
///
/// - When `custom_client_id` is `None`/empty: uses Twitch's official TV first-party Client-ID
///   (`ue6666qo983tsx6so1t0vnawi233wa`) with default first-party scopes (`scopes=`) so the
///   resulting token has full GQL (Channel Points, Drops), Spade, Hermes, and IRC capabilities.
/// - When `custom_client_id` is provided: requests `chat:read chat:edit` scopes (with empty
///   fallback if rejected by Twitch).
pub async fn start_device_code_flow(
    http: &Client,
    custom_client_id: Option<&str>,
) -> AppResult<DeviceCodeStart> {
    let trimmed_custom = custom_client_id.map(str::trim).filter(|s| !s.is_empty());
    let (client_id, is_custom) = match trimmed_custom {
        Some(id) => (id, true),
        None => (CLIENT_ID_DEVICE_TV, false),
    };

    let primary_scopes = if is_custom {
        DEVICE_FLOW_SCOPES_WITH_CHAT
    } else {
        DEVICE_FLOW_SCOPES_FIRST_PARTY
    };

    let first = http
        .post(OAUTH_DEVICE_URL)
        .form(&[("client_id", client_id), ("scopes", primary_scopes)])
        .send()
        .await?;

    let resp = if first.status().is_success() || !is_custom {
        first
    } else {
        tracing::warn!(
            "Custom Device flow with chat scopes returned {}, retrying with empty scopes",
            first.status()
        );
        http.post(OAUTH_DEVICE_URL)
            .form(&[
                ("client_id", client_id),
                ("scopes", DEVICE_FLOW_SCOPES_FIRST_PARTY),
            ])
            .send()
            .await?
    };

    if !resp.status().is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(AppError::Auth(format!(
            "Impossible de démarrer le Device Code Flow Twitch (Client-ID: {client_id}) : {body}"
        )));
    }

    let parsed: DeviceCodeResponse = resp.json().await?;
    Ok(DeviceCodeStart {
        device_code: parsed.device_code,
        user_code: parsed.user_code,
        verification_uri: parsed.verification_uri,
        expires_in: parsed.expires_in,
        interval: parsed.interval.max(3),
        client_id: client_id.to_string(),
    })
}

/// Polls `POST https://id.twitch.tv/oauth2/token` (`application/x-www-form-urlencoded`)
/// with `grant_type=urn:ietf:params:oauth:grant-type:device_code`.
pub async fn poll_device_code_once(
    http: &Client,
    device_code: &str,
    client_id: &str,
) -> AppResult<DevicePollResult> {
    let resp = http
        .post(OAUTH_TOKEN_URL)
        .form(&[
            ("client_id", client_id),
            ("device_code", device_code),
            (
                "grant_type",
                "urn:ietf:params:oauth:grant-type:device_code",
            ),
        ])
        .send()
        .await?;

    if resp.status().is_success() {
        let token_data: TokenSuccessResponse = resp.json().await?;
        let validated = match validate_token(http, &token_data.access_token).await {
            Ok(v) => v,
            Err(_) => {
                validate_via_gql_current_user(http, &token_data.access_token, client_id).await?
            }
        };

        let scopes = validated
            .scopes
            .clone()
            .unwrap_or(token_data.scope.clone());
        let expires_in = validated.expires_in.or(token_data.expires_in);
        let expires_at = expires_in.map(|secs| Utc::now() + Duration::seconds(secs));

        let session = StoredSession {
            access_token: token_data.access_token,
            refresh_token: token_data.refresh_token,
            client_id: if validated.client_id.is_empty() {
                client_id.to_string()
            } else {
                validated.client_id.clone()
            },
            user_id: validated.user_id.clone(),
            login: validated.login.clone(),
            scopes,
            expires_at,
            source: "device_code".to_string(),
        };
        secrets::save_session(&session)?;

        return Ok(DevicePollResult::Authorized {
            summary: summary_from_session(&session, false),
        });
    }

    let err_body: TokenErrorResponse = resp.json().await.unwrap_or(TokenErrorResponse {
        message: None,
        error: None,
    });
    let msg = err_body
        .message
        .or(err_body.error)
        .unwrap_or_default()
        .to_lowercase();

    if msg.contains("authorization_pending") {
        Ok(DevicePollResult::Pending)
    } else if msg.contains("slow_down") {
        Ok(DevicePollResult::SlowDown)
    } else if msg.contains("expired") || msg.contains("invalid device code") {
        Ok(DevicePollResult::Expired)
    } else if msg.contains("denied") {
        Ok(DevicePollResult::Denied)
    } else {
        Err(AppError::Auth(format!(
            "Réponse inattendue lors de l'activation OAuth : {msg}"
        )))
    }
}

pub async fn validate_token(http: &Client, access_token: &str) -> AppResult<ValidateResponse> {
    let clean = strip_oauth_prefix(access_token);
    let resp = http
        .get(OAUTH_VALIDATE_URL)
        .header("Authorization", format!("OAuth {clean}"))
        .send()
        .await?;

    if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(AppError::Auth("Token OAuth invalide ou expiré.".to_string()));
    }
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(AppError::Auth(format!(
            "Échec validation OAuth ({status}) : {body}"
        )));
    }

    Ok(resp.json::<ValidateResponse>().await?)
}

/// Validates a token or browser `auth-token` cookie directly against Twitch GQL `currentUser`.
/// Guarantees that browser `auth-token` cookies work reliably with `CLIENT_ID_WEB`
/// (`kimne78kx3ncx6brgo4mv6wki5h1ko`) even if `/oauth2/validate` rejects web cookie sessions.
pub async fn validate_via_gql_current_user(
    http: &Client,
    access_token: &str,
    client_id: &str,
) -> AppResult<ValidateResponse> {
    let clean = strip_oauth_prefix(access_token);
    let payload = json!({
        "query": "query { currentUser { id login displayName } }"
    });

    let resp = http
        .post(GQL_URL)
        .header("Client-Id", client_id)
        .header("Authorization", format!("OAuth {clean}"))
        .json(&payload)
        .send()
        .await?;

    if !resp.status().is_success() {
        return Err(AppError::Auth(format!(
            "Validation GQL refusée (HTTP {}). Vérifie ton cookie auth-token.",
            resp.status()
        )));
    }

    let body: Value = resp.json().await?;
    let user = body
        .pointer("/data/currentUser")
        .filter(|u| !u.is_null())
        .ok_or_else(|| {
            AppError::Auth(
                "Token ou cookie auth-token invalide ou expiré (utilisateur non reconnu par Twitch)."
                    .to_string(),
            )
        })?;

    let user_id = user
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::Auth("Impossible de lire l'ID utilisateur Twitch.".to_string()))?;
    let login = user
        .get("login")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::Auth("Impossible de lire le pseudo Twitch.".to_string()))?;

    Ok(ValidateResponse {
        client_id: client_id.to_string(),
        login: login.to_string(),
        user_id: user_id.to_string(),
        scopes: None,
        expires_in: None,
    })
}

/// Imports either a standard OAuth token or a browser `auth-token` cookie from `twitch.tv`
/// (with or without `oauth:` prefix).
///
/// Validation strategy:
/// 1. Try `/oauth2/validate`. If valid and issued for Web (`kimne78kx...`) or with empty scopes,
///    preserve/associate `CLIENT_ID_WEB` so GQL, Spade, Hermes, and IRC all work seamlessly.
/// 2. If `/oauth2/validate` fails, fall back directly to Twitch GQL `currentUser` using
///    `CLIENT_ID_WEB` (`kimne78kx3ncx6brgo4mv6wki5h1ko`).
pub async fn import_manual_token(
    http: &Client,
    raw_token: &str,
) -> AppResult<(StoredSession, AuthSummary)> {
    let clean = strip_oauth_prefix(raw_token);
    if clean.len() < 10 {
        return Err(AppError::Auth(
            "Le token ou cookie auth-token fourni semble trop court ou vide.".to_string(),
        ));
    }

    let (validated, source) = match validate_token(http, clean).await {
        Ok(mut v) => {
            // If it's a Twitch Web cookie token, ensure CLIENT_ID_WEB is associated.
            let is_web = v.client_id == CLIENT_ID_WEB || v.client_id.is_empty();
            if is_web {
                v.client_id = CLIENT_ID_WEB.to_string();
                (v, "web_auth_token".to_string())
            } else {
                (v, "manual_token".to_string())
            }
        }
        Err(_) => {
            let v = validate_via_gql_current_user(http, clean, CLIENT_ID_WEB).await?;
            (v, "web_auth_token".to_string())
        }
    };

    let scopes = validated.scopes.unwrap_or_default();
    let expires_at = validated
        .expires_in
        .map(|secs| Utc::now() + Duration::seconds(secs));

    let session = StoredSession {
        access_token: clean.to_string(),
        refresh_token: None,
        client_id: validated.client_id,
        user_id: validated.user_id,
        login: validated.login,
        scopes,
        expires_at,
        source,
    };
    secrets::save_session(&session)?;

    let summary = summary_from_session(&session, false);
    Ok((session, summary))
}

pub async fn refresh_session(
    http: &Client,
    session: &StoredSession,
) -> AppResult<StoredSession> {
    let refresh_token = session.refresh_token.as_deref().ok_or_else(|| {
        AppError::Auth("Aucun refresh_token disponible pour renouveler la session.".to_string())
    })?;

    let resp = http
        .post(OAUTH_TOKEN_URL)
        .form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", session.client_id.as_str()),
        ])
        .send()
        .await?;

    if !resp.status().is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(AppError::Auth(format!(
            "Échec du renouvellement du token OAuth : {body}"
        )));
    }

    let token_data: TokenSuccessResponse = resp.json().await?;
    let validated = match validate_token(http, &token_data.access_token).await {
        Ok(v) => v,
        Err(_) => {
            validate_via_gql_current_user(http, &token_data.access_token, &session.client_id)
                .await?
        }
    };

    let scopes = validated
        .scopes
        .unwrap_or_else(|| session.scopes.clone());
    let expires_at = validated
        .expires_in
        .or(token_data.expires_in)
        .map(|secs| Utc::now() + Duration::seconds(secs));

    let refreshed = StoredSession {
        access_token: token_data.access_token,
        refresh_token: token_data
            .refresh_token
            .or_else(|| session.refresh_token.clone()),
        client_id: validated.client_id,
        user_id: validated.user_id,
        login: validated.login,
        scopes,
        expires_at,
        source: session.source.clone(),
    };
    secrets::save_session(&refreshed)?;
    Ok(refreshed)
}

/// Restores and validates any previously saved session from Windows Credential Manager.
/// Supports both `/oauth2/validate` and GQL `currentUser` fallback for `auth-token` cookies,
/// and automatically refreshes expired Device Code sessions when a `refresh_token` is present.
pub async fn restore_and_validate_session(
    http: &Client,
) -> AppResult<(Option<StoredSession>, AuthSummary)> {
    let Some(mut session) = secrets::load_session()? else {
        return Ok((None, AuthSummary::default()));
    };

    let validation = match validate_token(http, &session.access_token).await {
        Ok(v) => Ok(v),
        Err(_) => {
            let cid = if session.client_id.is_empty() {
                CLIENT_ID_WEB
            } else {
                session.client_id.as_str()
            };
            validate_via_gql_current_user(http, &session.access_token, cid).await
        }
    };

    match validation {
        Ok(validated) => {
            if !validated.client_id.is_empty() {
                session.client_id = validated.client_id;
            }
            session.user_id = validated.user_id;
            session.login = validated.login;
            if let Some(scopes) = validated.scopes {
                session.scopes = scopes;
            }
            if let Some(secs) = validated.expires_in {
                session.expires_at = Some(Utc::now() + Duration::seconds(secs));
            }
            let _ = secrets::save_session(&session);
            let summary = summary_from_session(&session, false);
            Ok((Some(session), summary))
        }
        Err(_) => {
            if session.refresh_token.is_some() {
                if let Ok(refreshed) = refresh_session(http, &session).await {
                    let summary = summary_from_session(&refreshed, false);
                    return Ok((Some(refreshed), summary));
                }
            }
            let expired_summary = summary_from_session(&session, true);
            Ok((None, expired_summary))
        }
    }
}

pub fn summary_from_session(session: &StoredSession, token_expired: bool) -> AuthSummary {
    let has_chat_read = session
        .scopes
        .iter()
        .any(|s| s == "chat:read" || s == "chat_login");
    let has_chat_edit = session
        .scopes
        .iter()
        .any(|s| s == "chat:edit" || s == "chat_login");

    // First-party Twitch clients (TV Device Flow & Web auth-token cookie) carry full
    // implicit IRC chat:read/chat:edit permissions even when /oauth2/validate returns
    // an empty/null scopes list.
    let implicit_first_party = session.scopes.is_empty()
        && (session.client_id == CLIENT_ID_DEVICE_TV || session.client_id == CLIENT_ID_WEB);

    AuthSummary {
        authenticated: !token_expired,
        login: Some(session.login.clone()),
        user_id: Some(session.user_id.clone()),
        has_chat_read: has_chat_read || implicit_first_party,
        has_chat_edit: has_chat_edit || implicit_first_party,
        token_expired,
        expires_at: session.expires_at,
    }
}

pub fn strip_oauth_prefix(raw: &str) -> &str {
    let trimmed = raw
        .trim()
        .trim_matches('"')
        .trim_matches('\'')
        .trim();
    trimmed
        .strip_prefix("oauth:")
        .or_else(|| trimmed.strip_prefix("OAuth "))
        .or_else(|| trimmed.strip_prefix("Bearer "))
        .unwrap_or(trimmed)
        .trim()
}

#[cfg(test)]
mod tests {
    use super::strip_oauth_prefix;

    #[test]
    fn strips_common_token_prefixes_and_quotes() {
        assert_eq!(strip_oauth_prefix("oauth:abc123"), "abc123");
        assert_eq!(strip_oauth_prefix("  OAuth xyz789  "), "xyz789");
        assert_eq!(strip_oauth_prefix("Bearer tok"), "tok");
        assert_eq!(strip_oauth_prefix(" \"plain_tok\" "), "plain_tok");
    }
}
