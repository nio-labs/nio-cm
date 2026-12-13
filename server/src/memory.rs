use crate::desk;
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    cmp::Reverse,
    collections::HashMap,
    fs,
    path::PathBuf,
    process::Stdio,
    sync::{LazyLock, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::process::Command;

static MEMORY_STORE: LazyLock<Mutex<HashMap<String, DeskMemoryRecord>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static HYDRATED: LazyLock<Mutex<bool>> = LazyLock::new(|| Mutex::new(false));

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DeskMemoryConfig {
    pub sync_enabled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeskMemoryRecord {
    pub memory_id: String,
    pub desk_id: String,
    pub desk_name: String,
    pub repo: String,
    pub cwd: String,
    pub timestamp_ms: u128,
    pub summary: String,
    #[serde(default)]
    pub decisions: Vec<String>,
    #[serde(default)]
    pub commands: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct SaveMemoryInput {
    pub memory_id: Option<String>,
    pub desk_id: Option<String>,
    pub desk_name: Option<String>,
    pub repo: Option<String>,
    pub cwd: Option<String>,
    pub summary: String,
    #[serde(default)]
    pub decisions: Vec<String>,
    #[serde(default)]
    pub commands: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub force: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct MemoryRecallResult {
    pub query: String,
    pub answer: String,
    pub engine: String,
    pub matches: Vec<DeskMemoryRecord>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct MemoryListQuery {
    pub token: Option<String>,
    pub q: Option<String>,
    pub desk_id: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct RecallRequest {
    pub query: String,
    pub desk_id: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CapturePaneRequest {
    pub session_id: String,
    pub desk_id: Option<String>,
    pub desk_name: Option<String>,
    pub repo: Option<String>,
    pub cwd: Option<String>,
    pub lines: Option<usize>,
    #[serde(default)]
    pub force: bool,
}

fn niodb_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)?;
    Some(home.join(".nio").join("niodb"))
}

fn memories_dir() -> Option<PathBuf> {
    Some(niodb_dir()?.join("memories"))
}

fn config_path() -> Option<PathBuf> {
    Some(niodb_dir()?.join("memory_config.json"))
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn generate_memory_id() -> String {
    let ms = now_ms();
    let seq = (ms % 100_000) as u64;
    format!("mem_{ms}_{seq:05}")
}

fn default_desk_identity() -> (String, String) {
    let info = desk::desk_info_json(desk::server_port());
    let name = info
        .get("hostname")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("local-desk")
        .to_string();
    let id = name.to_lowercase().replace(' ', "-");
    (id, name)
}

fn infer_repo_from_cwd(cwd: &str) -> String {
    let trimmed = cwd.trim().trim_end_matches(['/', '\\']);
    if trimmed.is_empty() || trimmed == "~" {
        return "workspace".to_string();
    }
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("workspace")
        .to_string()
}

pub fn get_config() -> DeskMemoryConfig {
    let Some(path) = config_path() else {
        return DeskMemoryConfig::default();
    };
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<DeskMemoryConfig>(&raw).ok())
        .unwrap_or_default()
}

pub fn set_config(sync_enabled: bool) -> DeskMemoryConfig {
    let cfg = DeskMemoryConfig { sync_enabled };
    if let Some(path) = config_path() {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(&cfg) {
            let _ = fs::write(path, bytes);
        }
    }
    cfg
}

fn hydrate_store() {
    let Ok(mut done) = HYDRATED.lock() else {
        return;
    };
    if *done {
        return;
    }
    if let Some(dir) = memories_dir() {
        if let Ok(entries) = fs::read_dir(dir) {
            if let Ok(mut map) = MEMORY_STORE.lock() {
                for entry in entries.flatten() {
                    if let Ok(raw) = fs::read_to_string(entry.path()) {
                        if let Ok(rec) = serde_json::from_str::<DeskMemoryRecord>(&raw) {
                            map.insert(rec.memory_id.clone(), rec);
                        }
                    }
                }
            }
        }
    }
    *done = true;
}

pub fn save_memory(input: SaveMemoryInput) -> Result<DeskMemoryRecord, String> {
    if !input.force && !get_config().sync_enabled {
        return Err(
            "Shared Desk Memory sync is disabled (opt-in in Settings -> Sync -> Sync Desk Memory to NioDB).".to_string(),
        );
    }
    let summary = input.summary.trim().to_string();
    if summary.is_empty() {
        return Err("Memory summary cannot be empty".to_string());
    }

    hydrate_store();
    let (default_id, default_name) = default_desk_identity();
    let cwd = input
        .cwd
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "~".to_string());
    let repo = input
        .repo
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| infer_repo_from_cwd(&cwd));
    let memory_id = input
        .memory_id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(generate_memory_id);

    let record = DeskMemoryRecord {
        memory_id: memory_id.clone(),
        desk_id: input
            .desk_id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(default_id),
        desk_name: input
            .desk_name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(default_name),
        repo,
        cwd,
        timestamp_ms: now_ms(),
        summary: crate::vault::mask_secrets(&summary),
        decisions: input
            .decisions
            .into_iter()
            .map(|d| crate::vault::mask_secrets(&d))
            .collect(),
        commands: input
            .commands
            .into_iter()
            .map(|c| crate::vault::mask_secrets(&c))
            .collect(),
        tags: input.tags,
    };

    if let Ok(mut map) = MEMORY_STORE.lock() {
        map.insert(memory_id.clone(), record.clone());
    }
    if let Some(dir) = memories_dir() {
        let _ = fs::create_dir_all(&dir);
        if let Ok(bytes) = serde_json::to_vec_pretty(&record) {
            let _ = fs::write(dir.join(format!("{memory_id}.json")), bytes);
        }
    }

    Ok(record)
}

pub fn delete_memory(memory_id: &str) -> bool {
    hydrate_store();
    let mut removed = false;
    if let Ok(mut map) = MEMORY_STORE.lock() {
        removed = map.remove(memory_id).is_some();
    }
    if let Some(dir) = memories_dir() {
        let path = dir.join(format!("{memory_id}.json"));
        if path.exists() && fs::remove_file(path).is_ok() {
            removed = true;
        }
    }
    removed
}

fn score_record(rec: &DeskMemoryRecord, terms: &[String]) -> usize {
    if terms.is_empty() {
        return 1;
    }
    let haystack = format!(
        "{} {} {} {} {} {} {}",
        rec.desk_id,
        rec.desk_name,
        rec.repo,
        rec.cwd,
        rec.summary,
        rec.decisions.join(" "),
        rec.commands.join(" "),
    )
    .to_lowercase();

    terms
        .iter()
        .filter(|term| haystack.contains(term.as_str()))
        .count()
}

pub fn list_memories(
    query: Option<&str>,
    desk_id: Option<&str>,
    limit: usize,
) -> Vec<DeskMemoryRecord> {
    hydrate_store();
    let terms: Vec<String> = query
        .unwrap_or("")
        .split_whitespace()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| s.len() >= 2)
        .collect();
    let desk_filter = desk_id.map(str::trim).filter(|s| !s.is_empty());

    let mut items: Vec<(usize, DeskMemoryRecord)> = MEMORY_STORE
        .lock()
        .map(|map| {
            map.values()
                .filter(|rec| {
                    desk_filter
                        .map(|d| {
                            rec.desk_id.eq_ignore_ascii_case(d)
                                || rec.desk_name.eq_ignore_ascii_case(d)
                        })
                        .unwrap_or(true)
                })
                .filter_map(|rec| {
                    let score = score_record(rec, &terms);
                    if terms.is_empty() || score > 0 {
                        Some((score, rec.clone()))
                    } else {
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    items.sort_by_key(|(score, rec)| (Reverse(*score), Reverse(rec.timestamp_ms)));
    items
        .into_iter()
        .take(limit.clamp(1, 50))
        .map(|(_, r)| r)
        .collect()
}

async fn try_dolphin_prompt(prompt: &str) -> Option<String> {
    let bin = if cfg!(windows) {
        "dolphin.exe"
    } else {
        "dolphin"
    };
    let mut cmd = Command::new(bin);
    cmd.arg("-p")
        .arg(prompt)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    let output = tokio::time::timeout(Duration::from_secs(6), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

pub async fn recall_memories(
    query: &str,
    desk_id: Option<&str>,
    limit: usize,
) -> MemoryRecallResult {
    let matches = list_memories(Some(query), desk_id, limit);
    if matches.is_empty() {
        return MemoryRecallResult {
            query: query.to_string(),
            answer: "No matching Desk memories found in NioDB yet.".to_string(),
            engine: "niodb".to_string(),
            matches,
        };
    }

    let context_block = matches
        .iter()
        .take(6)
        .map(|m| format!("- [{} | {} | {}] {}", m.desk_name, m.repo, m.cwd, m.summary))
        .collect::<Vec<_>>()
        .join("\n");

    let dolphin_prompt = format!(
        "Answer this cross-desk memory recall query concisely using only the NioDB records below.\nQuery: {query}\nRecords:\n{context_block}"
    );

    if let Some(dolphin_answer) = try_dolphin_prompt(&dolphin_prompt).await {
        return MemoryRecallResult {
            query: query.to_string(),
            answer: dolphin_answer,
            engine: "dolphin".to_string(),
            matches,
        };
    }

    let summary_lines = matches
        .iter()
        .take(3)
        .map(|m| format!("• [{} / {}] {}", m.desk_name, m.repo, m.summary))
        .collect::<Vec<_>>()
        .join("\n");

    MemoryRecallResult {
        query: query.to_string(),
        answer: summary_lines,
        engine: "niodb".to_string(),
        matches,
    }
}

pub fn extract_pane_summary(raw: &str) -> (String, Vec<String>) {
    let mut commands = Vec::new();
    let mut meaningful = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(cmd) = trimmed
            .strip_prefix("$ ")
            .or_else(|| trimmed.strip_prefix("> "))
            .or_else(|| trimmed.strip_prefix("PS> "))
        {
            let c = cmd.trim();
            if !c.is_empty() && !commands.contains(&c.to_string()) && commands.len() < 8 {
                commands.push(c.to_string());
            }
        }
        if meaningful.len() < 12 {
            meaningful.push(trimmed.to_string());
        } else {
            meaningful.remove(0);
            meaningful.push(trimmed.to_string());
        }
    }

    let summary = if meaningful.is_empty() {
        "Captured empty pane session.".to_string()
    } else {
        let joined = meaningful.join(" | ");
        if joined.chars().count() > 280 {
            let truncated: String = joined.chars().take(277).collect();
            format!("{truncated}...")
        } else {
            joined
        }
    };

    (summary, commands)
}

pub async fn get_config_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    Json(json!({ "ok": true, "config": get_config() })).into_response()
}

pub async fn set_config_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(body): Json<DeskMemoryConfig>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let cfg = set_config(body.sync_enabled);
    Json(json!({ "ok": true, "config": cfg })).into_response()
}

pub async fn list_memory_handler(
    headers: HeaderMap,
    Query(query): Query<MemoryListQuery>,
) -> Response {
    let token_query = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&token_query)) {
        return desk::unauthorized_response();
    }
    let items = list_memories(
        query.q.as_deref(),
        query.desk_id.as_deref(),
        query.limit.unwrap_or(20),
    );
    Json(json!({
        "ok": true,
        "config": get_config(),
        "memories": items,
    }))
    .into_response()
}

pub async fn save_memory_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(input): Json<SaveMemoryInput>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    match save_memory(input) {
        Ok(record) => Json(json!({ "ok": true, "memory": record })).into_response(),
        Err(error) => Json(json!({ "ok": false, "error": error })).into_response(),
    }
}

pub async fn delete_memory_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Path(memory_id): Path<String>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let deleted = delete_memory(&memory_id);
    Json(json!({ "ok": deleted, "memory_id": memory_id })).into_response()
}

pub async fn recall_memory_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<RecallRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let res = recall_memories(&req.query, req.desk_id.as_deref(), req.limit.unwrap_or(8)).await;
    Json(json!({
        "ok": true,
        "query": res.query,
        "answer": res.answer,
        "engine": res.engine,
        "matches": res.matches,
    }))
    .into_response()
}

pub async fn capture_pane_handler(
    State(state): State<crate::AppState>,
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<CapturePaneRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let lines = req.lines.unwrap_or(80).min(400);
    let tail = {
        let mgr = state.pty_manager.lock().await;
        mgr.read_tail(&req.session_id, lines)
    };

    let raw = match tail {
        Ok(text) => text,
        Err(e) => return Json(json!({ "ok": false, "error": e })).into_response(),
    };

    let (summary, commands) = extract_pane_summary(&raw);
    match save_memory(SaveMemoryInput {
        memory_id: None,
        desk_id: req.desk_id,
        desk_name: req.desk_name,
        repo: req.repo,
        cwd: req.cwd,
        summary,
        decisions: Vec::new(),
        commands,
        tags: vec!["pane-capture".to_string()],
        force: req.force,
    }) {
        Ok(record) => Json(json!({ "ok": true, "memory": record })).into_response(),
        Err(error) => Json(json!({ "ok": false, "error": error })).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_pane_summary_collects_commands_and_tail() {
        let sample = "$ git status\nOn branch main\n$ cargo test\ntest result: ok. 2 passed";
        let (summary, cmds) = extract_pane_summary(sample);
        assert!(summary.contains("cargo test"));
        assert_eq!(cmds, vec!["git status", "cargo test"]);
    }

    #[test]
    fn score_record_matches_case_insensitively() {
        let rec = DeskMemoryRecord {
            memory_id: "mem_1".into(),
            desk_id: "t14".into(),
            desk_name: "ThinkPad T14".into(),
            repo: "nio-cm".into(),
            cwd: "/home/dev/nio-cm".into(),
            timestamp_ms: 1000,
            summary: "Fixed WebGL dispose race condition on TerminalPane".into(),
            decisions: vec!["Guard unmounted hook".into()],
            commands: vec!["pnpm build".into()],
            tags: vec![],
        };
        assert_eq!(score_record(&rec, &["t14".into(), "webgl".into()]), 2);
        assert_eq!(score_record(&rec, &["unrelated".into()]), 0);
    }
}
