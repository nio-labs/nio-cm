use axum::{extract::Path, response::Json};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::{LazyLock, Mutex, OnceLock},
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
        .filter(|s| !s.trim().is_empty())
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
    records.sort_by(|a, b| b.created_at_ms.cmp(&a.created_at_ms));
    records.truncate(limit);
    records
}

pub async fn get_handoff_http(Path(data_id): Path<String>) -> Json<Value> {
    match get_handoff(&data_id) {
        Some(rec) => Json(json!({ "ok": true, "handoff": rec })),
        None => Json(json!({ "ok": false, "error": format!("handoff '{data_id}' not found") })),
    }
}

pub async fn mcp_handler(Json(req): Json<Value>) -> Json<Value> {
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
        "tools/list" => Json(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": [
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
                    }
                ]
            }
        })),
        "tools/call" => {
            let params = &req["params"];
            let tool_name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = &params["arguments"];
            match tool_name {
                "get_handoff" => {
                    let data_id = args.get("data_id").and_then(Value::as_str).unwrap_or("");
                    match get_handoff(data_id) {
                        Some(rec) => Json(json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "content": [{
                                    "type": "text",
                                    "text": serde_json::to_string_pretty(&rec).unwrap_or_default()
                                }]
                            }
                        })),
                        None => Json(json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": { "code": -32004, "message": format!("Handoff '{data_id}' not found") }
                        })),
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
                    Json(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{
                                "type": "text",
                                "text": serde_json::to_string_pretty(&rec).unwrap_or_default()
                            }]
                        }
                    }))
                }
                "list_handoffs" => {
                    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(10) as usize;
                    let list = list_handoffs(limit.min(50));
                    Json(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{
                                "type": "text",
                                "text": serde_json::to_string_pretty(&list).unwrap_or_default()
                            }]
                        }
                    }))
                }
                _ => Json(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32601, "message": format!("Unknown MCP tool '{tool_name}'") }
                })),
            }
        }
        _ => Json(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Unsupported MCP method '{method}'") }
        })),
    }
}
