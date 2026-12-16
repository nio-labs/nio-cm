use crate::{desk, memory};
use axum::{
    extract::{Path, Query},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::{LazyLock, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snippet {
    pub id: String,
    pub trigger: String,
    pub title: String,
    pub kind: String, // "prompt" | "shell"
    pub content: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct SaveSnippetRequest {
    pub id: Option<String>,
    pub trigger: String,
    pub title: String,
    pub kind: Option<String>,
    pub content: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct ContextReadQuery {
    pub token: Option<String>,
    pub cwd: String,
}

#[derive(Debug, Deserialize)]
pub struct ContextGenerateRequest {
    pub cwd: String,
    #[serde(default = "default_true")]
    pub include_memories: bool,
    #[serde(default)]
    pub write: bool,
    #[serde(default)]
    pub write_claude_md: bool,
    pub extra_notes: Option<String>,
}

fn default_true() -> bool {
    true
}

static SNIPPETS_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn snippets_path() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".nio")
        .join("niodb")
        .join("snippets.json")
}

fn default_snippets() -> Vec<Snippet> {
    vec![
        Snippet {
            id: "snip_review".to_string(),
            trigger: "/review".to_string(),
            title: "Review Uncommitted Changes".to_string(),
            kind: "prompt".to_string(),
            content: "Review the current git diff for bugs, edge cases, and missing tests. Propose concise fixes.".to_string(),
            tags: vec!["review".to_string(), "git".to_string()],
        },
        Snippet {
            id: "snip_fix_tests".to_string(),
            trigger: "/fix-tests".to_string(),
            title: "Run & Fix Failing Tests".to_string(),
            kind: "prompt".to_string(),
            content: "Run the project test suite, diagnose any failures, and fix them cleanly without weakening assertions.".to_string(),
            tags: vec!["test".to_string()],
        },
        Snippet {
            id: "snip_git_sync".to_string(),
            trigger: "/sync".to_string(),
            title: "Pull Latest & Check Status".to_string(),
            kind: "shell".to_string(),
            content: "git status -s && git pull --rebase".to_string(),
            tags: vec!["git".to_string()],
        },
    ]
}

pub fn load_snippets() -> Vec<Snippet> {
    let _g = SNIPPETS_LOCK.lock().ok();
    let path = snippets_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return default_snippets();
    };
    serde_json::from_str::<Vec<Snippet>>(&raw).unwrap_or_else(|_| default_snippets())
}

fn save_snippets(list: &[Snippet]) {
    let _g = SNIPPETS_LOCK.lock().ok();
    let path = snippets_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(list) {
        let _ = fs::write(path, bytes);
    }
}

pub fn build_agents_markdown(
    cwd: &std::path::Path,
    include_memories: bool,
    extra_notes: Option<&str>,
) -> String {
    let repo_name = cwd
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("workspace");

    let mut stack = Vec::new();
    if cwd.join("Cargo.toml").is_file() || cwd.join("server/Cargo.toml").is_file() {
        stack.push("Rust (`Cargo.toml`)");
    }
    if cwd.join("package.json").is_file() || cwd.join("web/package.json").is_file() {
        stack.push("Node.js / TypeScript (`package.json`)");
    }
    if cwd.join("pyproject.toml").is_file() || cwd.join("requirements.txt").is_file() {
        stack.push("Python");
    }
    if cwd.join("go.mod").is_file() {
        stack.push("Go (`go.mod`)");
    }
    if cwd.join("src-tauri/Cargo.toml").is_file() {
        stack.push("Tauri v2 Desktop");
    }

    let mut top_dirs = Vec::new();
    if let Ok(rd) = fs::read_dir(cwd) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "node_modules" || name == "target" {
                continue;
            }
            if entry.path().is_dir() {
                top_dirs.push(name);
            }
        }
    }
    top_dirs.sort();

    let git_log = Command::new("git")
        .args(["log", "-n", "6", "--oneline"])
        .current_dir(cwd)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();

    let mut md = String::new();
    md.push_str(&format!("# AGENTS.md — {repo_name}\n\n"));
    md.push_str("Shared project context synced by NioCM for all AI coding agents (`NioAI`, `AGY`, `Claude`, `Codex`, `OpenCode`, `Kilo`).\n\n");

    if !stack.is_empty() {
        md.push_str("## Tech Stack\n");
        for s in &stack {
            md.push_str(&format!("- {s}\n"));
        }
        md.push('\n');
    }

    if !top_dirs.is_empty() {
        md.push_str("## Top-Level Directories\n");
        for d in top_dirs.iter().take(16) {
            md.push_str(&format!("- `{d}/`\n"));
        }
        md.push('\n');
    }

    if !git_log.is_empty() {
        md.push_str("## Recent Commits\n```text\n");
        md.push_str(&git_log);
        md.push_str("\n```\n\n");
    }

    if include_memories {
        let memories = memory::list_memories(Some(repo_name), None, 5);
        if !memories.is_empty() {
            md.push_str("## Recent Shared Desk Memories (NioDB)\n");
            for m in memories {
                md.push_str(&format!("- **[{}]** {}\n", m.desk_name, m.summary));
            }
            md.push('\n');
        }
    }

    if let Some(notes) = extra_notes.map(str::trim).filter(|s| !s.is_empty()) {
        md.push_str("## Team & Agent Conventions\n");
        md.push_str(notes);
        md.push('\n');
    }

    md
}

pub async fn list_snippets_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    Json(json!({ "ok": true, "snippets": load_snippets() })).into_response()
}

pub async fn save_snippet_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<SaveSnippetRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    if req.title.trim().is_empty() || req.content.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Title and content are required" })),
        )
            .into_response();
    }
    let trigger = {
        let t = req.trigger.trim();
        if t.is_empty() {
            format!("/{}", req.title.trim().to_lowercase().replace(' ', "-"))
        } else if t.starts_with('/') {
            t.to_string()
        } else {
            format!("/{t}")
        }
    };
    let id = req
        .id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("snip_{}", now_ms()));
    let item = Snippet {
        id: id.clone(),
        trigger,
        title: req.title.trim().to_string(),
        kind: req
            .kind
            .filter(|k| k == "shell" || k == "prompt")
            .unwrap_or_else(|| "prompt".to_string()),
        content: req.content.trim().to_string(),
        tags: req.tags,
    };

    let mut list = load_snippets();
    if let Some(pos) = list.iter().position(|s| s.id == id) {
        list[pos] = item.clone();
    } else {
        list.push(item.clone());
    }
    save_snippets(&list);
    Json(json!({ "ok": true, "snippet": item })).into_response()
}

pub async fn delete_snippet_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Path(id): Path<String>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let mut list = load_snippets();
    let before = list.len();
    list.retain(|s| s.id != id);
    save_snippets(&list);
    Json(json!({ "ok": list.len() < before, "id": id })).into_response()
}

pub async fn read_context_handler(
    headers: HeaderMap,
    Query(query): Query<ContextReadQuery>,
) -> Response {
    let token_q = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&token_q)) {
        return desk::unauthorized_response();
    }
    let cwd = PathBuf::from(query.cwd.trim());
    let agents_path = cwd.join("AGENTS.md");
    let content = fs::read_to_string(&agents_path).ok();
    Json(json!({
        "ok": true,
        "exists": content.is_some(),
        "path": agents_path.to_string_lossy(),
        "content": content.unwrap_or_default(),
    }))
    .into_response()
}

pub async fn generate_context_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<ContextGenerateRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let cwd = desk::expand_tilde_path(&req.cwd);
    if !cwd.is_dir() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Target cwd directory does not exist" })),
        )
            .into_response();
    }

    let markdown = build_agents_markdown(&cwd, req.include_memories, req.extra_notes.as_deref());
    let agents_path = cwd.join("AGENTS.md");
    let mut claude_written = None;

    if req.write {
        if let Err(e) = fs::write(&agents_path, &markdown) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": format!("Failed to write AGENTS.md: {e}") })),
            )
                .into_response();
        }
        if req.write_claude_md {
            let claude_path = cwd.join("CLAUDE.md");
            let _ = fs::write(&claude_path, &markdown);
            claude_written = Some(claude_path.to_string_lossy().to_string());
        }
    }

    Json(json!({
        "ok": true,
        "markdown": markdown,
        "path": agents_path.to_string_lossy(),
        "claude_path": claude_written,
        "written": req.write,
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_agents_markdown_detects_current_repo() {
        let cwd = std::env::current_dir().unwrap();
        let md = build_agents_markdown(&cwd, false, Some("Always run tests."));
        assert!(md.contains("# AGENTS.md"));
        assert!(md.contains("Always run tests."));
    }

    #[test]
    fn default_snippets_include_review_trigger() {
        let list = default_snippets();
        assert!(list.iter().any(|s| s.trigger == "/review"));
    }
}
