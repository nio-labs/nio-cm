use crate::{desk, vault};
use axum::{
    extract::Query,
    http::HeaderMap,
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    sync::{LazyLock, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    pub command: String,
    pub cwd: String,
    pub desk_id: String,
    pub desk_name: String,
    pub status: String,
    pub timestamp_ms: u128,
}

#[derive(Debug, Deserialize)]
pub struct RecordHistoryRequest {
    pub command: String,
    pub cwd: Option<String>,
    pub desk_id: Option<String>,
    pub desk_name: Option<String>,
    pub status: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct HistoryQuery {
    pub token: Option<String>,
    pub q: Option<String>,
    pub desk_id: Option<String>,
    pub limit: Option<usize>,
}

static HISTORY_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn history_path() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".nio")
        .join("niodb")
        .join("command_history.json")
}

pub fn load_history() -> Vec<HistoryEntry> {
    let _g = HISTORY_LOCK.lock().ok();
    let Ok(raw) = fs::read_to_string(history_path()) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<HistoryEntry>>(&raw).unwrap_or_default()
}

fn save_history(items: &[HistoryEntry]) {
    let _g = HISTORY_LOCK.lock().ok();
    let path = history_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(items) {
        let _ = fs::write(path, bytes);
    }
}

pub fn record_entry(req: RecordHistoryRequest) -> Option<HistoryEntry> {
    let cmd = vault::mask_secrets(req.command.trim());
    if cmd.is_empty() {
        return None;
    }
    let now = now_ms();
    let entry = HistoryEntry {
        id: format!("hist_{now}"),
        command: cmd,
        cwd: req.cwd.unwrap_or_else(|| "~".to_string()),
        desk_id: req.desk_id.unwrap_or_else(|| "local".to_string()),
        desk_name: req.desk_name.unwrap_or_else(|| "Local".to_string()),
        status: req.status.unwrap_or_else(|| "run".to_string()),
        timestamp_ms: now,
    };

    let mut list = load_history();
    // Deduplicate identical consecutive command on same desk
    if let Some(first) = list.first() {
        if first.command == entry.command && first.desk_id == entry.desk_id {
            return Some(first.clone());
        }
    }
    list.insert(0, entry.clone());
    if list.len() > 500 {
        list.truncate(500);
    }
    save_history(&list);
    Some(entry)
}

pub async fn list_history_handler(
    headers: HeaderMap,
    Query(query): Query<HistoryQuery>,
) -> Response {
    let token_q = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&token_q)) {
        return desk::unauthorized_response();
    }
    let q = query.q.as_deref().unwrap_or("").trim().to_lowercase();
    let desk_filter = query
        .desk_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let limit = query.limit.unwrap_or(60).clamp(1, 300);

    let items: Vec<HistoryEntry> = load_history()
        .into_iter()
        .filter(|h| {
            desk_filter
                .map(|d| h.desk_id == d || h.desk_name.eq_ignore_ascii_case(d))
                .unwrap_or(true)
        })
        .filter(|h| {
            q.is_empty()
                || h.command.to_lowercase().contains(&q)
                || h.cwd.to_lowercase().contains(&q)
                || h.desk_name.to_lowercase().contains(&q)
        })
        .take(limit)
        .collect();

    Json(json!({ "ok": true, "history": items })).into_response()
}

pub async fn record_history_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<RecordHistoryRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let entry = record_entry(req);
    Json(json!({ "ok": true, "entry": entry })).into_response()
}

pub async fn clear_history_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    save_history(&[]);
    Json(json!({ "ok": true })).into_response()
}
