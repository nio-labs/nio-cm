use crate::{desk, vault};
use axum::{
    extract::Query,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::process::Command;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolPackEntry {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub command: String,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default = "default_category")]
    pub category: String,
    #[serde(default = "default_true")]
    pub expose_mcp: bool,
    #[serde(default = "default_true")]
    pub expose_palette: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ToolPackFile {
    #[serde(default)]
    pub tools: Vec<ToolPackEntry>,
}

#[derive(Debug, Deserialize)]
pub struct ToolPackQuery {
    pub token: Option<String>,
    pub cwd: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SaveToolPackRequest {
    pub cwd: Option<String>,
    pub tool: ToolPackEntry,
}

fn default_true() -> bool {
    true
}

fn default_category() -> String {
    "Tool Pack".to_string()
}

pub fn is_valid_tool_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn global_tools_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)?;
    Some(home.join(".nio").join("niodb").join("tools.json"))
}

fn workspace_tools_path(cwd: Option<&str>) -> Option<PathBuf> {
    let raw = cwd?.trim();
    if raw.is_empty() || raw == "~" {
        return None;
    }
    let dir = Path::new(raw);
    if dir.is_dir() {
        Some(dir.join(".niocm").join("tools.json"))
    } else {
        None
    }
}

fn read_tools_file(path: &Path) -> Vec<ToolPackEntry> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<ToolPackFile>(&raw)
        .map(|f| f.tools)
        .unwrap_or_default()
}

pub fn load_tools(cwd: Option<&str>) -> Vec<ToolPackEntry> {
    let mut merged: HashMap<String, ToolPackEntry> = HashMap::new();
    if let Some(global_path) = global_tools_path() {
        for tool in read_tools_file(&global_path) {
            if is_valid_tool_name(&tool.name) && !tool.command.trim().is_empty() {
                merged.insert(tool.name.clone(), tool);
            }
        }
    }
    if let Some(ws_path) = workspace_tools_path(cwd) {
        for tool in read_tools_file(&ws_path) {
            if is_valid_tool_name(&tool.name) && !tool.command.trim().is_empty() {
                merged.insert(tool.name.clone(), tool);
            }
        }
    }
    let mut list: Vec<ToolPackEntry> = merged.into_values().collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

pub fn save_tool(
    cwd: Option<&str>,
    mut entry: ToolPackEntry,
) -> Result<(PathBuf, ToolPackEntry), String> {
    entry.name = entry.name.trim().to_string();
    entry.command = entry.command.trim().to_string();
    if !is_valid_tool_name(&entry.name) {
        return Err("Tool name must be 1-64 chars of [A-Za-z0-9_-]".to_string());
    }
    if entry.command.is_empty() {
        return Err("Tool command cannot be empty".to_string());
    }

    let target = workspace_tools_path(cwd)
        .or_else(global_tools_path)
        .ok_or_else(|| "Could not determine tools.json target path".to_string())?;
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed to create dir: {e}"))?;
    }

    let mut existing = read_tools_file(&target);
    if let Some(pos) = existing.iter().position(|t| t.name == entry.name) {
        existing[pos] = entry.clone();
    } else {
        existing.push(entry.clone());
    }
    let bytes = serde_json::to_vec_pretty(&ToolPackFile { tools: existing })
        .map_err(|e| format!("Failed to serialize tools.json: {e}"))?;
    fs::write(&target, bytes).map_err(|e| format!("Failed to write tools.json: {e}"))?;
    Ok((target, entry))
}

pub fn mcp_tool_definitions(cwd: Option<&str>) -> Vec<Value> {
    load_tools(cwd)
        .into_iter()
        .filter(|t| t.expose_mcp)
        .map(|t| {
            let desc = if t.description.trim().is_empty() {
                format!("Workspace tool pack command: {}", t.command)
            } else {
                t.description
            };
            json!({
                "name": t.name,
                "description": desc,
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "args": { "type": "string", "description": "Optional arguments appended to the command" },
                        "cwd": { "type": "string", "description": "Optional working directory override" }
                    }
                }
            })
        })
        .collect()
}

pub async fn execute_tool_command(
    tool: &ToolPackEntry,
    extra_args: Option<&str>,
    cwd_override: Option<&str>,
) -> Result<Value, String> {
    let full_cmd = match extra_args.map(str::trim).filter(|s| !s.is_empty()) {
        Some(a) => format!("{} {a}", tool.command),
        None => tool.command.clone(),
    };
    let effective_cwd = cwd_override
        .or(tool.cwd.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "~");

    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd.exe");
        c.args(["/C", &full_cmd]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", &full_cmd]);
        c
    };
    if let Some(dir) = effective_cwd {
        if Path::new(dir).is_dir() {
            cmd.current_dir(dir);
        }
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let out = tokio::time::timeout(Duration::from_secs(60), cmd.output())
        .await
        .map_err(|_| format!("Tool '{}' timed out after 60s", tool.name))?
        .map_err(|e| format!("Failed to spawn tool '{}': {e}", tool.name))?;

    let stdout = vault::mask_secrets(String::from_utf8_lossy(&out.stdout).trim());
    let stderr = vault::mask_secrets(String::from_utf8_lossy(&out.stderr).trim());
    Ok(json!({
        "ok": out.status.success(),
        "tool": tool.name,
        "exit_code": out.status.code().unwrap_or(-1),
        "stdout": stdout,
        "stderr": stderr,
    }))
}

pub async fn list_toolpacks_handler(
    headers: HeaderMap,
    Query(query): Query<ToolPackQuery>,
) -> Response {
    if !desk::is_authorized(
        &headers,
        Some(&desk::TokenQuery {
            token: query.token.clone(),
        }),
    ) {
        return desk::unauthorized_response();
    }
    let tools = load_tools(query.cwd.as_deref());
    let source = workspace_tools_path(query.cwd.as_deref())
        .or_else(global_tools_path)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    Json(json!({ "ok": true, "tools": tools, "source": source })).into_response()
}

pub async fn save_toolpack_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<SaveToolPackRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    match save_tool(req.cwd.as_deref(), req.tool) {
        Ok((path, tool)) => Json(json!({
            "ok": true,
            "path": path.to_string_lossy().to_string(),
            "tool": tool
        }))
        .into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_tool_names() {
        assert!(is_valid_tool_name("run_tests"));
        assert!(is_valid_tool_name("lint-web"));
        assert!(!is_valid_tool_name(""));
        assert!(!is_valid_tool_name("bad/name"));
        assert!(!is_valid_tool_name("bad name"));
    }

    #[test]
    fn saves_and_loads_workspace_tools() {
        let temp_ws =
            std::env::temp_dir().join(format!("niocm_toolpack_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_ws);
        let ws_str = temp_ws.to_string_lossy().to_string();

        let (path, saved) = save_tool(
            Some(&ws_str),
            ToolPackEntry {
                name: "hello_tool".to_string(),
                description: "Print hello".to_string(),
                command: "echo hello_pack".to_string(),
                cwd: None,
                category: "Tool Pack".to_string(),
                expose_mcp: true,
                expose_palette: true,
            },
        )
        .expect("should save toolpack");

        assert!(path.ends_with(".niocm/tools.json") || path.ends_with(".niocm\\tools.json"));
        assert_eq!(saved.name, "hello_tool");

        let loaded = load_tools(Some(&ws_str));
        assert!(loaded.iter().any(|t| t.name == "hello_tool"));

        let defs = mcp_tool_definitions(Some(&ws_str));
        assert!(defs.iter().any(|d| d["name"] == "hello_tool"));

        let _ = fs::remove_dir_all(&temp_ws);
    }

    #[tokio::test]
    async fn executes_tool_command_and_captures_stdout() {
        let entry = ToolPackEntry {
            name: "echo_test".to_string(),
            description: String::new(),
            command: "echo pack_ok".to_string(),
            cwd: None,
            category: "Tool Pack".to_string(),
            expose_mcp: true,
            expose_palette: true,
        };
        let res = execute_tool_command(&entry, None, None)
            .await
            .expect("should execute");
        assert_eq!(res["ok"], true);
        assert_eq!(res["stdout"], "pack_ok");
    }
}
