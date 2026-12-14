use crate::{desk, vault};
use axum::{
    extract::Query,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::VecDeque,
    sync::{LazyLock, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_CLIPBOARD_ITEMS: usize = 25;
const MAX_CONTENT_CHARS: usize = 32_000;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClipboardItem {
    pub id: String,
    pub content: String,
    pub source_desk: String,
    pub masked: bool,
    pub created_at_ms: u128,
}

#[derive(Debug, Deserialize)]
pub struct PushClipboardRequest {
    pub content: String,
    pub source_desk: Option<String>,
    #[serde(default = "default_true")]
    pub mask_secrets: bool,
}

fn default_true() -> bool {
    true
}

static CLIPBOARD_RING: LazyLock<Mutex<VecDeque<ClipboardItem>>> =
    LazyLock::new(|| Mutex::new(VecDeque::with_capacity(MAX_CLIPBOARD_ITEMS)));

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

pub fn push_item(
    content: &str,
    source_desk: Option<&str>,
    mask_secrets: bool,
) -> Result<ClipboardItem, String> {
    let trimmed = content.trim_end_matches('\0');
    if trimmed.trim().is_empty() {
        return Err("Clipboard content cannot be empty".to_string());
    }

    let bounded: String = trimmed.chars().take(MAX_CONTENT_CHARS).collect();
    let final_content = if mask_secrets {
        vault::mask_secrets(&bounded)
    } else {
        bounded
    };
    let was_masked = mask_secrets && final_content != trimmed;
    let now = now_ms();
    let item = ClipboardItem {
        id: format!(
            "cb_{now}_{}",
            desk::random_hex_16().get(..6).unwrap_or("000000")
        ),
        content: final_content,
        source_desk: source_desk
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(desk::local_hostname),
        masked: was_masked,
        created_at_ms: now,
    };

    if let Ok(mut ring) = CLIPBOARD_RING.lock() {
        ring.push_front(item.clone());
        while ring.len() > MAX_CLIPBOARD_ITEMS {
            ring.pop_back();
        }
    }
    Ok(item)
}

pub fn list_items() -> Vec<ClipboardItem> {
    CLIPBOARD_RING
        .lock()
        .map(|r| r.iter().cloned().collect())
        .unwrap_or_default()
}

pub fn clear_items() {
    if let Ok(mut ring) = CLIPBOARD_RING.lock() {
        ring.clear();
    }
}

pub async fn list_clipboard_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    Json(json!({ "ok": true, "items": list_items() })).into_response()
}

pub async fn push_clipboard_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<PushClipboardRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    match push_item(&req.content, req.source_desk.as_deref(), req.mask_secrets) {
        Ok(item) => Json(json!({ "ok": true, "item": item })).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

pub async fn clear_clipboard_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    clear_items();
    Json(json!({ "ok": true })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_list_and_mask_clipboard_items() {
        clear_items();
        let item = push_item(
            "API_KEY=sk-1234567890abcdef1234567890abcdef",
            Some("desk-a"),
            true,
        )
        .expect("should push item");
        assert_eq!(item.source_desk, "desk-a");
        assert!(!item.content.contains("sk-1234567890abcdef1234567890abcdef"));

        let items = list_items();
        assert!(!items.is_empty());
        assert_eq!(items[0].id, item.id);

        clear_items();
        assert!(list_items().is_empty());
    }
}
