use crate::pty::PtyManager;
use axum::{extract::Path, response::Json};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

static SERVER_PORT: OnceLock<u16> = OnceLock::new();
static HANDOFF_STORE: LazyLock<Mutex<HashMap<String, HandoffRecord>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn set_server_port(port: u16) {
    let _ = SERVER_PORT.set(port);
}

pub fn mcp_url() -> String {
    let port = SERVER_PORT.get().copied().unwrap_or(1422);
    format!("http://127.0.0.1:{port}/mcp")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HandoffRecord {
    pub data_id: String,
    pub from_agent: String,
    pub to_agent: String,
    pub cwd: String,
    pub context: String,
    pub created_at_ms: u128,
}

fn handoffs_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)?;
    Some(home.join(".nio").join("niodb").join("handoffs"))
}

fn is_valid_data_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn generate_data_id() -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let seq = (ms % 100_000) as u64;
    format!("hd_{ms}_{seq:05}")
}

pub fn save_handoff(
    data_id: Option<String>,
    from_agent: String,
    to_agent: String,
    cwd: String,
    context: String,
) -> HandoffRecord {
    let id = data_id
        .map(|s| s.trim().to_string())
        .filter(|s| is_valid_data_id(s))
        .unwrap_or_else(generate_data_id);
    let created_at_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let record = HandoffRecord {
        data_id: id.clone(),
        from_agent,
        to_agent,
        cwd,
        context,
        created_at_ms,
    };

    if let Ok(mut map) = HANDOFF_STORE.lock() {
        map.insert(id.clone(), record.clone());
    }
    let json_bytes = serde_json::to_vec_pretty(&record).ok();
    if let Some(dir) = handoffs_dir() {
        let _ = fs::create_dir_all(&dir);
        if let Some(ref bytes) = json_bytes {
            let _ = fs::write(dir.join(format!("{id}.json")), bytes);
        }
    }
    // Mirror inside the active workspace so agents with strict workspace sandboxes (e.g. OpenCode/Kilo)
    // can read .nio/handoffs/<data_id>.json without external_directory permission errors.
    let expanded_cwd = if record.cwd.starts_with('~') {
        std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .map(|h| record.cwd.replacen('~', &h, 1))
            .unwrap_or_else(|_| record.cwd.clone())
    } else {
        record.cwd.clone()
    };
    let cwd_path = std::path::Path::new(&expanded_cwd);
    if cwd_path.is_dir() {
        let local_dir = cwd_path.join(".nio").join("handoffs");
        let _ = fs::create_dir_all(&local_dir);
        if let Some(ref bytes) = json_bytes {
            let _ = fs::write(local_dir.join(format!("{id}.json")), bytes);
        }
    }
    record
}

pub fn get_handoff(data_id: &str) -> Option<HandoffRecord> {
    if !is_valid_data_id(data_id) {
        return None;
    }
    if let Ok(map) = HANDOFF_STORE.lock() {
        if let Some(rec) = map.get(data_id) {
            return Some(rec.clone());
        }
    }
    if let Some(dir) = handoffs_dir() {
        let path = dir.join(format!("{data_id}.json"));
        if let Ok(bytes) = fs::read(path) {
            if let Ok(rec) = serde_json::from_slice::<HandoffRecord>(&bytes) {
                if let Ok(mut map) = HANDOFF_STORE.lock() {
                    map.insert(data_id.to_string(), rec.clone());
                }
                return Some(rec);
            }
        }
    }
    None
}

pub fn list_handoffs(limit: usize) -> Vec<HandoffRecord> {
    let mut records: Vec<HandoffRecord> = HANDOFF_STORE
        .lock()
        .map(|m| m.values().cloned().collect())
        .unwrap_or_default();
    if let Some(dir) = handoffs_dir() {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("json") {
                    if let Ok(bytes) = fs::read(&path) {
                        if let Ok(rec) = serde_json::from_slice::<HandoffRecord>(&bytes) {
                            if !records.iter().any(|r| r.data_id == rec.data_id) {
                                records.push(rec);
                            }
                        }
                    }
                }
            }
        }
    }
    records.sort_by_key(|a| std::cmp::Reverse(a.created_at_ms));
    records.truncate(limit);
    records
}

pub async fn get_handoff_http(Path(data_id): Path<String>) -> Json<Value> {
    match get_handoff(&data_id) {
        Some(rec) => Json(json!({ "ok": true, "handoff": rec })),
        None => Json(json!({ "ok": false, "error": format!("handoff '{data_id}' not found") })),
    }
}

fn mcp_text_ok(id: Value, value: &impl Serialize) -> Json<Value> {
    Json(json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "content": [{
                "type": "text",
                "text": serde_json::to_string_pretty(value).unwrap_or_default()
            }]
        }
    }))
}

fn mcp_err(id: Value, code: i32, message: impl Into<String>) -> Json<Value> {
    Json(json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message.into() }
    }))
}

pub async fn mcp_handler(
    pty_manager: Arc<tokio::sync::Mutex<PtyManager>>,
    Json(req): Json<Value>,
) -> Json<Value> {
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");

    match method {
        "initialize" => Json(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2025-03-26",
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "niocm-niodb", "version": env!("CARGO_PKG_VERSION") }
            }
        })),
        "tools/list" => {
            let mut tools_val = json!([
                {
                    "name": "get_handoff",
                    "description": "Fetch full NioDB agent handoff context by data_id.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "data_id": { "type": "string", "description": "Handoff data_id (e.g. hd_...)" }
                        },
                        "required": ["data_id"]
                    }
                },
                {
                    "name": "save_handoff",
                    "description": "Save structured handoff context to NioDB and get a data_id.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "data_id": { "type": "string" },
                            "from_agent": { "type": "string" },
                            "to_agent": { "type": "string" },
                            "cwd": { "type": "string" },
                            "context": { "type": "string" }
                        },
                        "required": ["from_agent", "to_agent", "context"]
                    }
                },
                {
                    "name": "list_handoffs",
                    "description": "List recent NioDB handoff data_ids.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "limit": { "type": "integer" }
                        }
                    }
                },
                {
                    "name": "desk_info",
                    "description": "Return this NioCM desk's identity, OS, arch, hostname, port, and capabilities.",
                    "inputSchema": { "type": "object", "properties": {} }
                },
                {
                    "name": "pane_list",
                    "description": "List active terminal and AI agent PTY panes running on this desk.",
                    "inputSchema": { "type": "object", "properties": {} }
                },
                {
                    "name": "pane_spawn",
                    "description": "Spawn a new PTY pane on this desk (shell or AI agent CLI) and optionally run an initial command.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "session_id": { "type": "string" },
                            "shell": { "type": "string" },
                            "args": { "type": "array", "items": { "type": "string" } },
                            "cwd": { "type": "string" },
                            "command": { "type": "string" },
                            "cols": { "type": "integer" },
                            "rows": { "type": "integer" }
                        }
                    }
                },
                {
                    "name": "pane_send",
                    "description": "Send input text or a command to an existing PTY pane by session_id.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "session_id": { "type": "string" },
                            "data": { "type": "string" },
                            "submit": { "type": "boolean" }
                        },
                        "required": ["session_id", "data"]
                    }
                },
                {
                    "name": "pane_read",
                    "description": "Read recent output lines from an existing PTY pane by session_id.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "session_id": { "type": "string" },
                            "lines": { "type": "integer" }
                        },
                        "required": ["session_id"]
                    }
                },
                {
                    "name": "memory_save",
                    "description": "Save a structured Desk Memory record to NioDB (respects opt-in sync setting unless force=true).",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "desk_id": { "type": "string" },
                            "desk_name": { "type": "string" },
                            "repo": { "type": "string" },
                            "cwd": { "type": "string" },
                            "summary": { "type": "string" },
                            "decisions": { "type": "array", "items": { "type": "string" } },
                            "commands": { "type": "array", "items": { "type": "string" } },
                            "tags": { "type": "array", "items": { "type": "string" } },
                            "force": { "type": "boolean" }
                        },
                        "required": ["summary"]
                    }
                },
                {
                    "name": "memory_recall",
                    "description": "Query shared NioDB Desk Memories across Desks using natural-language recall (Dolphin + NioDB).",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "query": { "type": "string" },
                            "desk_id": { "type": "string" },
                            "limit": { "type": "integer" }
                        },
                        "required": ["query"]
                    }
                },
                {
                    "name": "desk_transfer",
                    "description": "Write or copy a file artifact onto this Desk's workspace or ~/.nio/uploads directory.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "filename": { "type": "string" },
                            "cwd": { "type": "string" },
                            "content": { "type": "string" },
                            "source_path": { "type": "string" }
                        },
                        "required": ["filename"]
                    }
                },
                {
                    "name": "storage_list",
                    "description": "List files and folders on the configured Shared Desk Storage Hub (or local Desk storage).",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "path": { "type": "string" },
                            "hub_url": { "type": "string" },
                            "hub_token": { "type": "string" }
                        }
                    }
                },
                {
                    "name": "storage_put",
                    "description": "Upload a local file (or text content) to the Shared Desk Storage Hub.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "remote_path": { "type": "string" },
                            "source_path": { "type": "string" },
                            "content": { "type": "string" },
                            "hub_url": { "type": "string" },
                            "hub_token": { "type": "string" }
                        },
                        "required": ["remote_path"]
                    }
                },
                {
                    "name": "storage_get",
                    "description": "Download a file from the Shared Desk Storage Hub into a local path.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "remote_path": { "type": "string" },
                            "dest_path": { "type": "string" },
                            "hub_url": { "type": "string" },
                            "hub_token": { "type": "string" }
                        },
                        "required": ["remote_path", "dest_path"]
                    }
                }
            ]);
            if let Some(arr) = tools_val.as_array_mut() {
                arr.extend(crate::toolpacks::mcp_tool_definitions(None));
            }
            Json(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tools_val }
            }))
        }
        "tools/call" => {
            let params = &req["params"];
            let tool_name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = &params["arguments"];
            match tool_name {
                "get_handoff" => {
                    let data_id = args.get("data_id").and_then(Value::as_str).unwrap_or("");
                    match get_handoff(data_id) {
                        Some(rec) => mcp_text_ok(id, &rec),
                        None => mcp_err(id, -32004, format!("Handoff '{data_id}' not found")),
                    }
                }
                "save_handoff" => {
                    let rec = save_handoff(
                        args.get("data_id")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        args.get("from_agent")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown")
                            .to_string(),
                        args.get("to_agent")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown")
                            .to_string(),
                        args.get("cwd")
                            .and_then(Value::as_str)
                            .unwrap_or("~")
                            .to_string(),
                        args.get("context")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    );
                    mcp_text_ok(id, &rec)
                }
                "list_handoffs" => {
                    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(10) as usize;
                    let list = list_handoffs(limit.min(50));
                    mcp_text_ok(id, &list)
                }
                "desk_info" => {
                    let info = crate::desk::desk_info_json(crate::desk::server_port());
                    mcp_text_ok(id, &info)
                }
                "pane_list" => {
                    let mgr = pty_manager.lock().await;
                    let sessions = mgr.list_sessions();
                    mcp_text_ok(id, &sessions)
                }
                "pane_spawn" => {
                    let ms = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_millis())
                        .unwrap_or(0);
                    let session_id = args
                        .get("session_id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("mcp-{ms}"));
                    let shell = args
                        .get("shell")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let spawn_args = args.get("args").and_then(Value::as_array).map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect::<Vec<_>>()
                    });
                    let cwd = args.get("cwd").and_then(Value::as_str).map(str::to_string);
                    let cols = args.get("cols").and_then(Value::as_u64).unwrap_or(120) as u32;
                    let rows = args.get("rows").and_then(Value::as_u64).unwrap_or(36) as u32;
                    let command = args
                        .get("command")
                        .and_then(Value::as_str)
                        .map(str::to_string);

                    let mut mgr = pty_manager.lock().await;
                    match mgr.spawn(session_id.clone(), shell, spawn_args, cwd, cols, rows) {
                        Ok(session) => {
                            if let Some(cmd) = command.filter(|c| !c.is_empty()) {
                                let payload = if cmd.ends_with('\r') || cmd.ends_with('\n') {
                                    cmd
                                } else {
                                    format!("{cmd}\r")
                                };
                                let _ = mgr.write(&session_id, &payload);
                            }
                            mcp_text_ok(id, &session)
                        }
                        Err(e) => mcp_err(id, -32000, e),
                    }
                }
                "pane_send" => {
                    let session_id = args.get("session_id").and_then(Value::as_str).unwrap_or("");
                    let data = args.get("data").and_then(Value::as_str).unwrap_or("");
                    let submit = args.get("submit").and_then(Value::as_bool).unwrap_or(false);
                    let payload = if submit && !data.ends_with('\r') && !data.ends_with('\n') {
                        format!("{data}\r")
                    } else {
                        data.to_string()
                    };

                    let mut mgr = pty_manager.lock().await;
                    match mgr.write(session_id, &payload) {
                        Ok(()) => mcp_text_ok(id, &json!({ "ok": true, "session_id": session_id })),
                        Err(e) => mcp_err(id, -32004, e),
                    }
                }
                "pane_read" => {
                    let session_id = args.get("session_id").and_then(Value::as_str).unwrap_or("");
                    let lines = args
                        .get("lines")
                        .and_then(Value::as_u64)
                        .unwrap_or(80)
                        .min(400) as usize;

                    let mgr = pty_manager.lock().await;
                    match mgr.read_tail(session_id, lines) {
                        Ok(output) => mcp_text_ok(
                            id,
                            &json!({ "session_id": session_id, "lines": lines, "output": output }),
                        ),
                        Err(e) => mcp_err(id, -32004, e),
                    }
                }
                "memory_save" => {
                    let to_vec = |key: &str| -> Vec<String> {
                        args.get(key)
                            .and_then(Value::as_array)
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(Value::as_str)
                                    .map(str::to_string)
                                    .collect()
                            })
                            .unwrap_or_default()
                    };
                    let input = crate::memory::SaveMemoryInput {
                        memory_id: args
                            .get("memory_id")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        desk_id: args
                            .get("desk_id")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        desk_name: args
                            .get("desk_name")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        repo: args.get("repo").and_then(Value::as_str).map(str::to_string),
                        cwd: args.get("cwd").and_then(Value::as_str).map(str::to_string),
                        summary: args
                            .get("summary")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        decisions: to_vec("decisions"),
                        commands: to_vec("commands"),
                        tags: to_vec("tags"),
                        force: args.get("force").and_then(Value::as_bool).unwrap_or(false),
                    };
                    match crate::memory::save_memory(input) {
                        Ok(rec) => mcp_text_ok(id, &rec),
                        Err(e) => mcp_err(id, -32000, e),
                    }
                }
                "memory_recall" => {
                    let query = args.get("query").and_then(Value::as_str).unwrap_or("");
                    let desk_id = args.get("desk_id").and_then(Value::as_str);
                    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(8) as usize;
                    let res = crate::memory::recall_memories(query, desk_id, limit).await;
                    mcp_text_ok(id, &res)
                }
                "desk_transfer" => {
                    let filename = args
                        .get("filename")
                        .and_then(Value::as_str)
                        .unwrap_or("artifact.txt");
                    let cwd = args.get("cwd").and_then(Value::as_str);
                    let bytes_res =
                        if let Some(src) = args.get("source_path").and_then(Value::as_str) {
                            fs::read(src).map_err(|e| format!("Failed to read source_path: {e}"))
                        } else {
                            Ok(args
                                .get("content")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .as_bytes()
                                .to_vec())
                        };
                    match bytes_res
                        .and_then(|bytes| crate::files::save_uploaded_bytes(filename, cwd, &bytes))
                    {
                        Ok((dest, name, size)) => mcp_text_ok(
                            id,
                            &json!({ "ok": true, "name": name, "path": dest.to_string_lossy(), "size": size }),
                        ),
                        Err(e) => mcp_err(id, -32000, e),
                    }
                }
                "storage_list" => {
                    let rel = args.get("path").and_then(Value::as_str).unwrap_or("");
                    let hub = crate::storage::get_hub_ref();
                    let hub_url = args
                        .get("hub_url")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .or_else(|| hub.as_ref().map(|h| h.hub_url.clone()))
                        .unwrap_or_default();
                    let hub_token = args
                        .get("hub_token")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .or_else(|| hub.and_then(|h| h.hub_token));

                    if hub_url.trim().is_empty() {
                        match crate::storage::list_dir_entries(rel) {
                            Ok(entries) => mcp_text_ok(
                                id,
                                &json!({ "ok": true, "path": rel, "entries": entries }),
                            ),
                            Err(e) => mcp_err(id, -32000, e),
                        }
                    } else {
                        let base = hub_url.trim_end_matches('/');
                        let url = format!("{base}/api/storage/list?path={rel}");
                        let curl_bin = if cfg!(windows) { "curl.exe" } else { "curl" };
                        let mut cmd = tokio::process::Command::new(curl_bin);
                        cmd.arg("-fsSL");
                        if let Some(tok) = hub_token.filter(|t| !t.is_empty()) {
                            cmd.arg("-H").arg(format!("Authorization: Bearer {tok}"));
                        }
                        cmd.arg(&url);
                        match cmd.output().await {
                            Ok(out) if out.status.success() => {
                                let txt = String::from_utf8_lossy(&out.stdout);
                                match serde_json::from_str::<Value>(&txt) {
                                    Ok(v) => mcp_text_ok(id, &v),
                                    Err(_) => mcp_text_ok(id, &json!({ "raw": txt.trim() })),
                                }
                            }
                            Ok(out) => mcp_err(
                                id,
                                -32000,
                                String::from_utf8_lossy(&out.stderr).trim().to_string(),
                            ),
                            Err(e) => mcp_err(id, -32000, format!("curl error: {e}")),
                        }
                    }
                }
                "storage_put" => {
                    let remote_path = args
                        .get("remote_path")
                        .and_then(Value::as_str)
                        .unwrap_or("artifact.bin");
                    let source_path = args.get("source_path").and_then(Value::as_str);
                    let content = args.get("content").and_then(Value::as_str);
                    let hub = crate::storage::get_hub_ref();
                    let hub_url = args
                        .get("hub_url")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .or_else(|| hub.as_ref().map(|h| h.hub_url.clone()))
                        .unwrap_or_default();
                    let hub_token = args
                        .get("hub_token")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .or_else(|| hub.and_then(|h| h.hub_token));

                    if hub_url.trim().is_empty() {
                        let cfg = crate::storage::get_config();
                        if !cfg.enabled {
                            return mcp_err(id, -32000, "Shared Desk Storage is disabled on this Desk and no hub_url is configured.");
                        }
                        let root = PathBuf::from(&cfg.root_dir);
                        match crate::storage::resolve_sandboxed(&root, remote_path).and_then(
                            |dest| {
                                if let Some(parent) = dest.parent() {
                                    let _ = fs::create_dir_all(parent);
                                }
                                if let Some(src) = source_path {
                                    fs::copy(src, &dest)
                                        .map(|sz| (dest, sz as usize))
                                        .map_err(|e| format!("Copy error: {e}"))
                                } else {
                                    let bytes = content.unwrap_or("").as_bytes();
                                    fs::write(&dest, bytes)
                                        .map(|_| (dest, bytes.len()))
                                        .map_err(|e| format!("Write error: {e}"))
                                }
                            },
                        ) {
                            Ok((dest, size)) => mcp_text_ok(
                                id,
                                &json!({ "ok": true, "path": remote_path, "full_path": dest.to_string_lossy(), "size": size }),
                            ),
                            Err(e) => mcp_err(id, -32000, e),
                        }
                    } else {
                        let base = hub_url.trim_end_matches('/');
                        let url = format!("{base}/api/storage/upload?path={remote_path}");
                        let curl_bin = if cfg!(windows) { "curl.exe" } else { "curl" };
                        let mut cmd = tokio::process::Command::new(curl_bin);
                        cmd.arg("-fsSL").arg("-X").arg("POST");
                        if let Some(tok) = hub_token.filter(|t| !t.is_empty()) {
                            cmd.arg("-H").arg(format!("Authorization: Bearer {tok}"));
                        }
                        if let Some(src) = source_path {
                            cmd.arg("--data-binary").arg(format!("@{src}"));
                        } else {
                            cmd.arg("--data-binary").arg(content.unwrap_or(""));
                        }
                        cmd.arg(&url);
                        match cmd.output().await {
                            Ok(out) if out.status.success() => {
                                let txt = String::from_utf8_lossy(&out.stdout);
                                match serde_json::from_str::<Value>(&txt) {
                                    Ok(v) => mcp_text_ok(id, &v),
                                    Err(_) => {
                                        mcp_text_ok(id, &json!({ "ok": true, "raw": txt.trim() }))
                                    }
                                }
                            }
                            Ok(out) => mcp_err(
                                id,
                                -32000,
                                String::from_utf8_lossy(&out.stderr).trim().to_string(),
                            ),
                            Err(e) => mcp_err(id, -32000, format!("curl error: {e}")),
                        }
                    }
                }
                "storage_get" => {
                    let remote_path = args
                        .get("remote_path")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let dest_path = args.get("dest_path").and_then(Value::as_str).unwrap_or("");
                    let hub = crate::storage::get_hub_ref();
                    let hub_url = args
                        .get("hub_url")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .or_else(|| hub.as_ref().map(|h| h.hub_url.clone()))
                        .unwrap_or_default();
                    let hub_token = args
                        .get("hub_token")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .or_else(|| hub.and_then(|h| h.hub_token));

                    if hub_url.trim().is_empty() {
                        let cfg = crate::storage::get_config();
                        if !cfg.enabled {
                            return mcp_err(id, -32000, "Shared Desk Storage is disabled on this Desk and no hub_url is configured.");
                        }
                        let root = PathBuf::from(&cfg.root_dir);
                        match crate::storage::resolve_sandboxed(&root, remote_path).and_then(
                            |src| {
                                if let Some(parent) = PathBuf::from(dest_path).parent() {
                                    let _ = fs::create_dir_all(parent);
                                }
                                fs::copy(&src, dest_path).map_err(|e| format!("Copy error: {e}"))
                            },
                        ) {
                            Ok(size) => mcp_text_ok(
                                id,
                                &json!({ "ok": true, "remote_path": remote_path, "dest_path": dest_path, "size": size }),
                            ),
                            Err(e) => mcp_err(id, -32000, e),
                        }
                    } else {
                        let base = hub_url.trim_end_matches('/');
                        let url = format!("{base}/api/storage/download?path={remote_path}");
                        let curl_bin = if cfg!(windows) { "curl.exe" } else { "curl" };
                        let mut cmd = tokio::process::Command::new(curl_bin);
                        cmd.arg("-fsSL");
                        if let Some(tok) = hub_token.filter(|t| !t.is_empty()) {
                            cmd.arg("-H").arg(format!("Authorization: Bearer {tok}"));
                        }
                        cmd.arg("-o").arg(dest_path).arg(&url);
                        match cmd.output().await {
                            Ok(out) if out.status.success() => mcp_text_ok(
                                id,
                                &json!({ "ok": true, "remote_path": remote_path, "dest_path": dest_path }),
                            ),
                            Ok(out) => mcp_err(
                                id,
                                -32000,
                                String::from_utf8_lossy(&out.stderr).trim().to_string(),
                            ),
                            Err(e) => mcp_err(id, -32000, format!("curl error: {e}")),
                        }
                    }
                }
                _ => {
                    let cwd_opt = args.get("cwd").and_then(Value::as_str);
                    let extra_args = args.get("args").and_then(Value::as_str);
                    let custom = crate::toolpacks::load_tools(cwd_opt)
                        .into_iter()
                        .find(|t| t.expose_mcp && t.name == tool_name);
                    if let Some(tool) = custom {
                        match crate::toolpacks::execute_tool_command(&tool, extra_args, cwd_opt)
                            .await
                        {
                            Ok(val) => mcp_text_ok(id, &val),
                            Err(e) => mcp_err(id, -32000, e),
                        }
                    } else {
                        mcp_err(id, -32601, format!("Unknown MCP tool '{tool_name}'"))
                    }
                }
            }
        }
        _ => mcp_err(id, -32601, format!("Unsupported MCP method '{method}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generate_data_id_has_expected_prefix() {
        let id = generate_data_id();
        assert!(id.starts_with("hd_"));
    }

    #[test]
    fn save_and_get_handoff_mirrors_to_workspace() {
        let unique = format!("hd_test_{}", std::process::id());
        let temp_ws =
            std::env::temp_dir().join(format!("niocm_handoff_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_ws);

        let rec = save_handoff(
            Some(unique.clone()),
            "nio".to_string(),
            "claude".to_string(),
            temp_ws.to_string_lossy().to_string(),
            "handoff test context".to_string(),
        );
        assert_eq!(rec.data_id, unique);

        let fetched = get_handoff(&unique).expect("handoff should be retrievable");
        assert_eq!(fetched.from_agent, "nio");
        assert_eq!(fetched.to_agent, "claude");
        assert_eq!(fetched.context, "handoff test context");

        let mirror_file = temp_ws
            .join(".nio")
            .join("handoffs")
            .join(format!("{unique}.json"));
        assert!(mirror_file.is_file(), "expected workspace mirror file");

        // Cleanup test artifacts
        let _ = fs::remove_dir_all(&temp_ws);
        if let Some(dir) = handoffs_dir() {
            let _ = fs::remove_file(dir.join(format!("{unique}.json")));
        }
        if let Ok(mut map) = HANDOFF_STORE.lock() {
            map.remove(&unique);
        }
    }

    #[test]
    fn mcp_helpers_format_jsonrpc_envelopes() {
        let ok = mcp_text_ok(json!(1), &json!({ "ok": true }));
        assert_eq!(ok.0["jsonrpc"], "2.0");
        assert_eq!(ok.0["id"], 1);
        assert!(ok.0["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("\"ok\": true"));

        let err = mcp_err(json!(2), -32601, "missing");
        assert_eq!(err.0["jsonrpc"], "2.0");
        assert_eq!(err.0["id"], 2);
        assert_eq!(err.0["error"]["code"], -32601);
        assert_eq!(err.0["error"]["message"], "missing");
    }

    #[test]
    fn get_handoff_rejects_traversal_data_id() {
        assert!(get_handoff("").is_none());
        assert!(get_handoff("../secret").is_none());
        assert!(get_handoff("foo/bar").is_none());
        assert!(get_handoff("foo\\bar").is_none());
    }

    #[test]
    fn list_handoffs_returns_saved_record() {
        let unique = format!("hd_list_{}", std::process::id());
        let _ = save_handoff(
            Some(unique.clone()),
            "nio".to_string(),
            "codex".to_string(),
            "/tmp".to_string(),
            "list test context".to_string(),
        );
        let items = list_handoffs(50);
        assert!(items.iter().any(|r| r.data_id == unique));

        if let Some(dir) = handoffs_dir() {
            let _ = fs::remove_file(dir.join(format!("{unique}.json")));
        }
        if let Ok(mut map) = HANDOFF_STORE.lock() {
            map.remove(&unique);
        }
    }
}
