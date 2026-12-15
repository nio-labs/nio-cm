use crate::{desk, worktree};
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
pub struct CheckpointRecord {
    pub id: String,
    pub cwd: String,
    pub label: String,
    pub ref_name: String,
    pub commit: String,
    pub head: String,
    pub created_at_ms: u128,
}

#[derive(Debug, Deserialize)]
pub struct ListCheckpointsQuery {
    pub token: Option<String>,
    #[serde(default)]
    pub cwd: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateCheckpointRequest {
    pub cwd: String,
    #[serde(default)]
    pub label: String,
}

#[derive(Debug, Deserialize)]
pub struct RestoreCheckpointRequest {
    #[serde(default)]
    pub cwd: String,
}

static CHECKPOINT_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn checkpoints_path() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".nio")
        .join("niodb")
        .join("checkpoints.json")
}

pub fn load_checkpoints() -> Vec<CheckpointRecord> {
    let _g = CHECKPOINT_LOCK.lock().ok();
    let Ok(raw) = fs::read_to_string(checkpoints_path()) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<CheckpointRecord>>(&raw).unwrap_or_default()
}

fn save_checkpoints(items: &[CheckpointRecord]) {
    let _g = CHECKPOINT_LOCK.lock().ok();
    let path = checkpoints_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(items) {
        let _ = fs::write(path, bytes);
    }
}

pub fn create_checkpoint_sync(raw_cwd: &str, raw_label: &str) -> Result<CheckpointRecord, String> {
    let cwd = worktree::expand_cwd_path(raw_cwd);
    if !cwd.is_dir() {
        return Err("Target cwd directory does not exist".to_string());
    }
    let cwd_str = cwd.to_string_lossy().to_string();

    let head_out = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&cwd)
        .output()
        .map_err(|e| format!("git rev-parse error: {e}"))?;
    if !head_out.status.success() {
        return Err(String::from_utf8_lossy(&head_out.stderr).trim().to_string());
    }
    let head = String::from_utf8_lossy(&head_out.stdout).trim().to_string();

    let now = now_ms();
    let id = format!("cp_{now}");
    let label = if raw_label.trim().is_empty() {
        format!("Checkpoint {now}")
    } else {
        raw_label.trim().to_string()
    };

    // Snapshot tracked + untracked files using a temporary GIT_INDEX_FILE so the real index is untouched.
    let tmp_index = std::env::temp_dir().join(format!("niocm_idx_{id}_{}", std::process::id()));
    let git_dir_out = Command::new("git")
        .args(["rev-parse", "--git-path", "index"])
        .current_dir(&cwd)
        .output();
    if let Ok(out) = git_dir_out {
        if out.status.success() {
            let idx_rel = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let idx_path = if PathBuf::from(&idx_rel).is_absolute() {
                PathBuf::from(&idx_rel)
            } else {
                cwd.join(&idx_rel)
            };
            if idx_path.is_file() {
                let _ = fs::copy(&idx_path, &tmp_index);
            }
        }
    }

    let add_out = Command::new("git")
        .args(["add", "-A"])
        .env("GIT_INDEX_FILE", &tmp_index)
        .current_dir(&cwd)
        .output()
        .map_err(|e| {
            let _ = fs::remove_file(&tmp_index);
            format!("git add error: {e}")
        })?;
    if !add_out.status.success() {
        let _ = fs::remove_file(&tmp_index);
        return Err(String::from_utf8_lossy(&add_out.stderr).trim().to_string());
    }

    let tree_out = Command::new("git")
        .args(["write-tree"])
        .env("GIT_INDEX_FILE", &tmp_index)
        .current_dir(&cwd)
        .output()
        .map_err(|e| {
            let _ = fs::remove_file(&tmp_index);
            format!("git write-tree error: {e}")
        })?;
    let _ = fs::remove_file(&tmp_index);
    if !tree_out.status.success() {
        return Err(String::from_utf8_lossy(&tree_out.stderr).trim().to_string());
    }
    let tree = String::from_utf8_lossy(&tree_out.stdout).trim().to_string();

    let commit_out = Command::new("git")
        .args(["commit-tree", &tree, "-p", &head, "-m", &label])
        .current_dir(&cwd)
        .output()
        .map_err(|e| format!("git commit-tree error: {e}"))?;
    if !commit_out.status.success() {
        return Err(String::from_utf8_lossy(&commit_out.stderr)
            .trim()
            .to_string());
    }
    let commit = String::from_utf8_lossy(&commit_out.stdout)
        .trim()
        .to_string();

    let ref_name = format!("refs/niocm/checkpoints/{id}");
    let ref_out = Command::new("git")
        .args(["update-ref", &ref_name, &commit])
        .current_dir(&cwd)
        .output()
        .map_err(|e| format!("git update-ref error: {e}"))?;
    if !ref_out.status.success() {
        return Err(String::from_utf8_lossy(&ref_out.stderr).trim().to_string());
    }

    let rec = CheckpointRecord {
        id,
        cwd: cwd_str,
        label,
        ref_name,
        commit,
        head,
        created_at_ms: now,
    };
    let mut all = load_checkpoints();
    all.insert(0, rec.clone());
    all.truncate(50);
    save_checkpoints(&all);
    Ok(rec)
}

pub fn restore_checkpoint_sync(
    id: &str,
    override_cwd: Option<&str>,
) -> Result<CheckpointRecord, String> {
    let all = load_checkpoints();
    let Some(rec) = all.into_iter().find(|c| c.id == id) else {
        return Err("Checkpoint not found".to_string());
    };
    let target_cwd = override_cwd
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(worktree::expand_cwd_path)
        .unwrap_or_else(|| PathBuf::from(&rec.cwd));
    if !target_cwd.is_dir() {
        return Err("Checkpoint directory does not exist".to_string());
    }

    // Reset working tree to the exact snapshot tree (without moving HEAD), then clean extra untracked files.
    let read_out = Command::new("git")
        .args(["read-tree", "--reset", "-u", &rec.commit])
        .current_dir(&target_cwd)
        .output()
        .map_err(|e| format!("git read-tree error: {e}"))?;
    if !read_out.status.success() {
        return Err(String::from_utf8_lossy(&read_out.stderr).trim().to_string());
    }
    let clean_out = Command::new("git")
        .args(["clean", "-fd"])
        .current_dir(&target_cwd)
        .output()
        .map_err(|e| format!("git clean error: {e}"))?;
    if !clean_out.status.success() {
        return Err(String::from_utf8_lossy(&clean_out.stderr)
            .trim()
            .to_string());
    }
    // Restore index to HEAD so `git status` shows working tree changes cleanly rather than staged snapshot diffs.
    let _ = Command::new("git")
        .args(["reset", "HEAD"])
        .current_dir(&target_cwd)
        .output();

    Ok(rec)
}

pub fn delete_checkpoint_sync(id: &str) -> Result<(), String> {
    let mut all = load_checkpoints();
    let Some(pos) = all.iter().position(|c| c.id == id) else {
        return Err("Checkpoint not found".to_string());
    };
    let rec = all.remove(pos);
    let cwd = PathBuf::from(&rec.cwd);
    if cwd.is_dir() {
        let _ = Command::new("git")
            .args(["update-ref", "-d", &rec.ref_name])
            .current_dir(&cwd)
            .output();
    }
    save_checkpoints(&all);
    Ok(())
}

pub async fn list_checkpoints_handler(
    headers: HeaderMap,
    Query(query): Query<ListCheckpointsQuery>,
) -> Response {
    let token_q = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&token_q)) {
        return desk::unauthorized_response();
    }
    let filter_cwd = query.cwd.trim().to_string();
    let expanded = if filter_cwd.is_empty() {
        String::new()
    } else {
        worktree::expand_cwd_path(&filter_cwd)
            .to_string_lossy()
            .to_string()
    };
    let items: Vec<CheckpointRecord> = load_checkpoints()
        .into_iter()
        .filter(|c| expanded.is_empty() || c.cwd == expanded)
        .collect();
    Json(json!({ "ok": true, "checkpoints": items })).into_response()
}

pub async fn create_checkpoint_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<CreateCheckpointRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    match tokio::task::spawn_blocking(move || create_checkpoint_sync(&req.cwd, &req.label)).await {
        Ok(Ok(cp)) => Json(json!({ "ok": true, "checkpoint": cp })).into_response(),
        Ok(Err(err)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("task error: {e}") })),
        )
            .into_response(),
    }
}

pub async fn restore_checkpoint_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Path(id): Path<String>,
    body: Option<Json<RestoreCheckpointRequest>>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let override_cwd = body.map(|b| b.0.cwd).unwrap_or_default();
    match tokio::task::spawn_blocking(move || {
        restore_checkpoint_sync(&id, Some(override_cwd.as_str()))
    })
    .await
    {
        Ok(Ok(cp)) => Json(json!({ "ok": true, "checkpoint": cp })).into_response(),
        Ok(Err(err)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("task error: {e}") })),
        )
            .into_response(),
    }
}

pub async fn delete_checkpoint_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Path(id): Path<String>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    match tokio::task::spawn_blocking(move || delete_checkpoint_sync(&id)).await {
        Ok(Ok(())) => Json(json!({ "ok": true })).into_response(),
        Ok(Err(err)) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": err })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("task error: {e}") })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_and_restore_checkpoint_roundtrip() {
        let base = std::env::temp_dir().join(format!("niocm_cp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        assert!(Command::new("git")
            .args(["init"])
            .current_dir(&base)
            .status()
            .unwrap()
            .success());
        assert!(Command::new("git")
            .args(["config", "user.email", "test@example.com"])
            .current_dir(&base)
            .status()
            .unwrap()
            .success());
        assert!(Command::new("git")
            .args(["config", "user.name", "Test"])
            .current_dir(&base)
            .status()
            .unwrap()
            .success());
        std::fs::write(base.join("main.txt"), "v1\n").unwrap();
        assert!(Command::new("git")
            .args(["add", "."])
            .current_dir(&base)
            .status()
            .unwrap()
            .success());
        assert!(Command::new("git")
            .args(["commit", "-m", "init"])
            .current_dir(&base)
            .status()
            .unwrap()
            .success());

        // Make tracked edit + untracked file, then snapshot
        std::fs::write(base.join("main.txt"), "v2-good\n").unwrap();
        std::fs::write(base.join("extra.txt"), "keep-me\n").unwrap();
        let cp = create_checkpoint_sync(base.to_string_lossy().as_ref(), "Before agent").unwrap();
        assert!(cp.ref_name.starts_with("refs/niocm/checkpoints/"));

        // Agent messes up files
        std::fs::write(base.join("main.txt"), "v3-broken\n").unwrap();
        std::fs::write(base.join("junk.txt"), "delete-me\n").unwrap();
        let _ = std::fs::remove_file(base.join("extra.txt"));

        // Restore checkpoint
        restore_checkpoint_sync(&cp.id, None).unwrap();
        assert_eq!(
            std::fs::read_to_string(base.join("main.txt"))
                .unwrap()
                .replace("\r\n", "\n"),
            "v2-good\n"
        );
        assert_eq!(
            std::fs::read_to_string(base.join("extra.txt"))
                .unwrap()
                .replace("\r\n", "\n"),
            "keep-me\n"
        );
        assert!(!base.join("junk.txt").exists());

        delete_checkpoint_sync(&cp.id).unwrap();
        let _ = std::fs::remove_dir_all(&base);
    }
}
