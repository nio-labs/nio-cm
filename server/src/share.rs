use crate::desk;
use axum::{
    extract::{Path, Query},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShareGrant {
    pub share_id: String,
    pub token: String,
    pub session_id: String,
    pub title: String,
    pub read_only: bool,
    pub created_at_ms: u128,
    pub expires_at_ms: u128,
}

#[derive(Clone, Debug)]
pub struct ShareScope {
    pub session_id: String,
    pub read_only: bool,
}

#[derive(Debug, Deserialize)]
pub struct CreateShareRequest {
    pub session_id: String,
    pub title: Option<String>,
    #[serde(default = "default_true")]
    pub read_only: bool,
    pub ttl_minutes: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct ShareListQuery {
    pub token: Option<String>,
    pub session_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ShareTokenQuery {
    pub st: Option<String>,
    pub token: Option<String>,
}

fn default_true() -> bool {
    true
}

static SHARE_STORE: LazyLock<Mutex<HashMap<String, ShareGrant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn prune_expired(map: &mut HashMap<String, ShareGrant>, now: u128) {
    map.retain(|_, g| g.expires_at_ms == 0 || g.expires_at_ms > now);
}

pub fn create_share(req: CreateShareRequest) -> ShareGrant {
    let now = now_ms();
    let seq = (now % 100_000) as u64;
    let share_id = format!("shr_{now}_{seq:05}");
    let token = format!("shr_tok_{}", desk::random_hex_16());
    let ttl_mins = req.ttl_minutes.unwrap_or(60).clamp(1, 1440);
    let expires_at_ms = now + (ttl_mins as u128) * 60_000;

    let grant = ShareGrant {
        share_id: share_id.clone(),
        token,
        session_id: req.session_id,
        title: req
            .title
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Shared Pane".to_string()),
        read_only: req.read_only,
        created_at_ms: now,
        expires_at_ms,
    };

    if let Ok(mut map) = SHARE_STORE.lock() {
        prune_expired(&mut map, now);
        map.insert(share_id, grant.clone());
    }
    grant
}

pub fn list_shares(session_id: Option<&str>) -> Vec<ShareGrant> {
    let now = now_ms();
    let Ok(mut map) = SHARE_STORE.lock() else {
        return Vec::new();
    };
    prune_expired(&mut map, now);
    let mut items: Vec<ShareGrant> = map
        .values()
        .filter(|g| session_id.map(|sid| g.session_id == sid).unwrap_or(true))
        .cloned()
        .collect();
    items.sort_by_key(|g| std::cmp::Reverse(g.created_at_ms));
    items
}

pub fn revoke_share(share_id: &str) -> bool {
    let Ok(mut map) = SHARE_STORE.lock() else {
        return false;
    };
    map.remove(share_id).is_some()
}

pub fn validate_share_token(token: Option<&str>) -> Option<ShareScope> {
    let tok = token?.trim();
    if tok.is_empty() {
        return None;
    }
    let now = now_ms();
    let mut map = SHARE_STORE.lock().ok()?;
    prune_expired(&mut map, now);
    map.values().find(|g| g.token == tok).map(|g| ShareScope {
        session_id: g.session_id.clone(),
        read_only: g.read_only,
    })
}

pub fn lookup_share_by_token(token: &str) -> Option<ShareGrant> {
    let now = now_ms();
    let mut map = SHARE_STORE.lock().ok()?;
    prune_expired(&mut map, now);
    map.values().find(|g| g.token == token.trim()).cloned()
}

pub async fn list_shares_handler(
    headers: HeaderMap,
    Query(query): Query<ShareListQuery>,
) -> Response {
    let token_query = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&token_query)) {
        return desk::unauthorized_response();
    }
    Json(json!({
        "ok": true,
        "shares": list_shares(query.session_id.as_deref()),
    }))
    .into_response()
}

pub async fn create_share_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<CreateShareRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    if req.session_id.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "session_id is required" })),
        )
            .into_response();
    }
    let grant = create_share(req);
    Json(json!({ "ok": true, "share": grant })).into_response()
}

pub async fn revoke_share_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Path(share_id): Path<String>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let revoked = revoke_share(&share_id);
    Json(json!({ "ok": revoked, "share_id": share_id })).into_response()
}

pub async fn share_info_handler(Query(query): Query<ShareTokenQuery>) -> Response {
    let tok = query.st.as_deref().or(query.token.as_deref()).unwrap_or("");
    match lookup_share_by_token(tok) {
        Some(grant) => Json(json!({
            "ok": true,
            "share_id": grant.share_id,
            "session_id": grant.session_id,
            "title": grant.title,
            "read_only": grant.read_only,
            "expires_at_ms": grant.expires_at_ms,
        }))
        .into_response(),
        None => (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "Share link expired or invalid" })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_validate_and_revoke_share() {
        let grant = create_share(CreateShareRequest {
            session_id: "sess-test-1".into(),
            title: Some("Pair Debug".into()),
            read_only: true,
            ttl_minutes: Some(15),
        });
        let scope = validate_share_token(Some(&grant.token)).expect("valid scope");
        assert_eq!(scope.session_id, "sess-test-1");
        assert!(scope.read_only);
        assert!(revoke_share(&grant.share_id));
        assert!(validate_share_token(Some(&grant.token)).is_none());
    }

    #[test]
    fn share_tokens_are_unique_and_high_entropy() {
        let g1 = create_share(CreateShareRequest {
            session_id: "sess-a".into(),
            title: None,
            read_only: true,
            ttl_minutes: Some(5),
        });
        let g2 = create_share(CreateShareRequest {
            session_id: "sess-b".into(),
            title: None,
            read_only: true,
            ttl_minutes: Some(5),
        });
        assert!(g1.token.starts_with("shr_tok_"));
        assert_eq!(g1.token.len(), "shr_tok_".len() + 32);
        assert_ne!(g1.token, g2.token);
        let _ = revoke_share(&g1.share_id);
        let _ = revoke_share(&g2.share_id);
    }
}
