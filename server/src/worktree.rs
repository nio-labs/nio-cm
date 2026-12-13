use crate::desk;
use axum::{
    extract::Query,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{path::PathBuf, process::Command};

#[derive(Clone, Debug, Serialize)]
pub struct WorktreeInfo {
    pub path: String,
    pub head: String,
    pub branch: String,
}

#[derive(Debug, Deserialize)]
pub struct WorktreeListQuery {
    pub token: Option<String>,
    pub cwd: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateWorktreeRequest {
    pub cwd: String,
    pub branch: String,
    pub dir_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RemoveWorktreeQuery {
    pub token: Option<String>,
    pub cwd: String,
    pub path: String,
}

pub fn parse_worktree_porcelain(raw: &str) -> Vec<WorktreeInfo> {
    let mut items = Vec::new();
    let mut cur_path = String::new();
    let mut cur_head = String::new();
    let mut cur_branch = String::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !cur_path.is_empty() {
                items.push(WorktreeInfo {
                    path: std::mem::take(&mut cur_path),
                    head: std::mem::take(&mut cur_head),
                    branch: std::mem::take(&mut cur_branch),
                });
            }
            continue;
        }
        if let Some(p) = trimmed.strip_prefix("worktree ") {
            cur_path = p.to_string();
        } else if let Some(h) = trimmed.strip_prefix("HEAD ") {
            cur_head = h.chars().take(8).collect();
        } else if let Some(b) = trimmed.strip_prefix("branch ") {
            cur_branch = b.strip_prefix("refs/heads/").unwrap_or(b).to_string();
        } else if trimmed == "detached" {
            cur_branch = "(detached)".to_string();
        }
    }
    if !cur_path.is_empty() {
        items.push(WorktreeInfo {
            path: cur_path,
            head: cur_head,
            branch: cur_branch,
        });
    }
    items
}

pub async fn list_worktrees_handler(
    headers: HeaderMap,
    Query(query): Query<WorktreeListQuery>,
) -> Response {
    let token_q = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&token_q)) {
        return desk::unauthorized_response();
    }
    let out = Command::new("git")
        .args(["worktree", "list", "--porcelain"])
        .current_dir(query.cwd.trim())
        .output();
    match out {
        Ok(res) if res.status.success() => {
            let txt = String::from_utf8_lossy(&res.stdout);
            Json(json!({ "ok": true, "worktrees": parse_worktree_porcelain(&txt) })).into_response()
        }
        Ok(res) => Json(json!({
            "ok": false,
            "error": String::from_utf8_lossy(&res.stderr).trim().to_string(),
        }))
        .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("git error: {e}") })),
        )
            .into_response(),
    }
}

pub async fn create_worktree_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<CreateWorktreeRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let cwd = PathBuf::from(req.cwd.trim());
    let branch = req.branch.trim();
    if !cwd.is_dir() || branch.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Valid cwd and branch are required" })),
        )
            .into_response();
    }
    let safe_dir = req
        .dir_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            let base = cwd.file_name().and_then(|s| s.to_str()).unwrap_or("repo");
            format!("{base}-wt-{}", branch.replace(['/', '\\', ' '], "-"))
        });
    let target_dir = cwd.parent().unwrap_or(&cwd).join(&safe_dir);

    let out = Command::new("git")
        .args([
            "worktree",
            "add",
            "-b",
            branch,
            target_dir.to_string_lossy().as_ref(),
        ])
        .current_dir(&cwd)
        .output();

    match out {
        Ok(res) if res.status.success() => Json(json!({
            "ok": true,
            "branch": branch,
            "path": target_dir.to_string_lossy(),
        }))
        .into_response(),
        Ok(res) => Json(json!({
            "ok": false,
            "error": String::from_utf8_lossy(&res.stderr).trim().to_string(),
        }))
        .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("git error: {e}") })),
        )
            .into_response(),
    }
}

pub async fn remove_worktree_handler(
    headers: HeaderMap,
    Query(query): Query<RemoveWorktreeQuery>,
) -> Response {
    let token_q = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&token_q)) {
        return desk::unauthorized_response();
    }
    let out = Command::new("git")
        .args(["worktree", "remove", "--force", query.path.trim()])
        .current_dir(query.cwd.trim())
        .output();
    match out {
        Ok(res) if res.status.success() => Json(json!({ "ok": true })).into_response(),
        Ok(res) => Json(json!({
            "ok": false,
            "error": String::from_utf8_lossy(&res.stderr).trim().to_string(),
        }))
        .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("git error: {e}") })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_worktree_porcelain_reads_entries() {
        let sample = "worktree /repo\nHEAD abcdef123456\nbranch refs/heads/main\n\nworktree /repo-wt\nHEAD 9876543210\nbranch refs/heads/feat/test\n";
        let list = parse_worktree_porcelain(sample);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].branch, "main");
        assert_eq!(list[1].branch, "feat/test");
    }
}
