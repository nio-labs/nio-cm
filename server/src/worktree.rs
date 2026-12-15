use crate::desk;
use axum::{
    extract::Query,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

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

pub fn create_worktree_sync(raw_cwd: &str, raw_branch: &str) -> Result<String, String> {
    let cwd = PathBuf::from(raw_cwd.trim());
    let branch = raw_branch.trim();
    if !cwd.is_dir() || branch.is_empty() {
        return Err("Valid cwd and branch are required".to_string());
    }
    let base = cwd.file_name().and_then(|s| s.to_str()).unwrap_or("repo");
    let safe_dir = format!("{base}-wt-{}", branch.replace(['/', '\\', ' '], "-"));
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
        .output()
        .map_err(|e| format!("Failed to run git: {e}"))?;
    if out.status.success() {
        Ok(target_dir.to_string_lossy().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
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

pub fn expand_cwd_path(raw: &str) -> PathBuf {
    expand_cwd(raw)
}

pub fn remove_worktree_sync(
    raw_cwd: &str,
    raw_path: &str,
    branch: Option<&str>,
) -> Result<(), String> {
    let cwd = expand_cwd(raw_cwd);
    let out = Command::new("git")
        .args(["worktree", "remove", "--force", raw_path.trim()])
        .current_dir(&cwd)
        .output()
        .map_err(|e| format!("git error: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    if let Some(b) = branch.map(str::trim).filter(|s| !s.is_empty()) {
        let _ = Command::new("git")
            .args(["branch", "-D", b])
            .current_dir(&cwd)
            .output();
    }
    Ok(())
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
    match remove_worktree_sync(&query.cwd, &query.path, None) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(err) => Json(json!({ "ok": false, "error": err })).into_response(),
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct DiffLine {
    pub kind: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct DiffHunk {
    pub header: String,
    pub new_start: usize,
    pub patch: String,
    pub lines: Vec<DiffLine>,
}

#[derive(Clone, Debug, Serialize)]
pub struct DiffFile {
    pub path: String,
    pub status: String,
    pub staged: bool,
    pub additions: usize,
    pub deletions: usize,
    pub hunks: Vec<DiffHunk>,
}

#[derive(Debug, Deserialize)]
pub struct GitStageRequest {
    pub cwd: String,
    pub path: String,
    #[serde(default)]
    pub unstage: bool,
}

#[derive(Debug, Deserialize)]
pub struct GitApplyHunkRequest {
    pub cwd: String,
    pub patch: String,
    pub mode: String, // "stage" | "unstage" | "revert"
}

fn parse_hunk_new_start(header: &str) -> usize {
    // @@ -old,count +new,count @@
    let Some(plus_part) = header.split('+').nth(1) else {
        return 1;
    };
    let num_str = plus_part.split([',', ' ']).next().unwrap_or("1");
    num_str.parse::<usize>().unwrap_or(1).max(1)
}

pub fn parse_unified_diff(raw: &str, staged: bool) -> Vec<DiffFile> {
    let mut files: Vec<DiffFile> = Vec::new();
    let mut cur_file: Option<DiffFile> = None;
    let mut cur_hunk: Option<DiffHunk> = None;
    let mut cur_hunk_raw: Vec<String> = Vec::new();
    let mut old_header = String::new();
    let mut new_header = String::new();

    let flush_hunk = |file: &mut Option<DiffFile>,
                      hunk: &mut Option<DiffHunk>,
                      hunk_raw: &mut Vec<String>,
                      old_h: &str,
                      new_h: &str| {
        if let (Some(f), Some(mut h)) = (file.as_mut(), hunk.take()) {
            let mut patch = String::new();
            patch.push_str(old_h);
            patch.push('\n');
            patch.push_str(new_h);
            patch.push('\n');
            for l in hunk_raw.drain(..) {
                patch.push_str(&l);
                patch.push('\n');
            }
            h.patch = patch;
            f.hunks.push(h);
        } else {
            hunk_raw.clear();
        }
    };

    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            flush_hunk(
                &mut cur_file,
                &mut cur_hunk,
                &mut cur_hunk_raw,
                &old_header,
                &new_header,
            );
            if let Some(f) = cur_file.take() {
                files.push(f);
            }
            let path = rest.split(" b/").nth(1).unwrap_or(rest).trim().to_string();
            old_header = format!("--- a/{path}");
            new_header = format!("+++ b/{path}");
            cur_file = Some(DiffFile {
                path,
                status: "M".to_string(),
                staged,
                additions: 0,
                deletions: 0,
                hunks: Vec::new(),
            });
            continue;
        }
        if line.starts_with("--- ") {
            old_header = line.to_string();
            continue;
        }
        if line.starts_with("+++ ") {
            new_header = line.to_string();
            if let Some(p) = line.strip_prefix("+++ b/") {
                if let Some(f) = cur_file.as_mut() {
                    f.path = p.to_string();
                }
            }
            continue;
        }
        if line.starts_with("new file mode") {
            if let Some(f) = cur_file.as_mut() {
                f.status = "A".to_string();
            }
            continue;
        }
        if line.starts_with("deleted file mode") {
            if let Some(f) = cur_file.as_mut() {
                f.status = "D".to_string();
            }
            continue;
        }
        if line.starts_with("@@ ") {
            flush_hunk(
                &mut cur_file,
                &mut cur_hunk,
                &mut cur_hunk_raw,
                &old_header,
                &new_header,
            );
            cur_hunk_raw.push(line.to_string());
            cur_hunk = Some(DiffHunk {
                header: line.to_string(),
                new_start: parse_hunk_new_start(line),
                patch: String::new(),
                lines: Vec::new(),
            });
            continue;
        }
        if let Some(h) = cur_hunk.as_mut() {
            if line.starts_with('+')
                || line.starts_with('-')
                || line.starts_with(' ')
                || line.starts_with('\\')
            {
                cur_hunk_raw.push(line.to_string());
                if let Some(added) = line.strip_prefix('+') {
                    if let Some(f) = cur_file.as_mut() {
                        f.additions += 1;
                    }
                    h.lines.push(DiffLine {
                        kind: "add".to_string(),
                        text: added.to_string(),
                    });
                } else if let Some(deleted) = line.strip_prefix('-') {
                    if let Some(f) = cur_file.as_mut() {
                        f.deletions += 1;
                    }
                    h.lines.push(DiffLine {
                        kind: "del".to_string(),
                        text: deleted.to_string(),
                    });
                } else if let Some(ctx) = line.strip_prefix(' ') {
                    h.lines.push(DiffLine {
                        kind: "ctx".to_string(),
                        text: ctx.to_string(),
                    });
                }
            }
        }
    }

    flush_hunk(
        &mut cur_file,
        &mut cur_hunk,
        &mut cur_hunk_raw,
        &old_header,
        &new_header,
    );
    if let Some(f) = cur_file.take() {
        files.push(f);
    }
    files
}

pub async fn git_diff_handler(
    headers: HeaderMap,
    Query(query): Query<WorktreeListQuery>,
) -> Response {
    let token_q = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&token_q)) {
        return desk::unauthorized_response();
    }
    let cwd = query.cwd.trim();
    if !PathBuf::from(cwd).is_dir() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Working directory does not exist" })),
        )
            .into_response();
    }

    let unstaged_out = Command::new("git")
        .args(["diff", "--no-color"])
        .current_dir(cwd)
        .output();
    let staged_out = Command::new("git")
        .args(["diff", "--cached", "--no-color"])
        .current_dir(cwd)
        .output();
    let status_out = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(cwd)
        .output();

    let mut files = Vec::new();
    if let Ok(res) = unstaged_out {
        if !res.status.success() {
            return Json(json!({
                "ok": false,
                "error": String::from_utf8_lossy(&res.stderr).trim().to_string(),
            }))
            .into_response();
        }
        files.extend(parse_unified_diff(
            &String::from_utf8_lossy(&res.stdout),
            false,
        ));
    }
    if let Ok(res) = staged_out {
        if res.status.success() {
            files.extend(parse_unified_diff(
                &String::from_utf8_lossy(&res.stdout),
                true,
            ));
        }
    }
    if let Ok(res) = status_out {
        if res.status.success() {
            for line in String::from_utf8_lossy(&res.stdout).lines() {
                if let Some(untracked) = line.strip_prefix("?? ") {
                    let p = untracked.trim().to_string();
                    files.push(DiffFile {
                        path: p,
                        status: "??".to_string(),
                        staged: false,
                        additions: 0,
                        deletions: 0,
                        hunks: Vec::new(),
                    });
                }
            }
        }
    }

    Json(json!({ "ok": true, "files": files })).into_response()
}

pub async fn git_stage_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<GitStageRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let args = if req.unstage {
        vec!["reset", "HEAD", "--", req.path.trim()]
    } else {
        vec!["add", "--", req.path.trim()]
    };
    let out = Command::new("git")
        .args(args)
        .current_dir(req.cwd.trim())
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

pub async fn git_apply_hunk_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<GitApplyHunkRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let args: Vec<&str> = match req.mode.as_str() {
        "stage" => vec!["apply", "--cached", "--unidiff-zero", "-"],
        "unstage" => vec!["apply", "--cached", "-R", "--unidiff-zero", "-"],
        "revert" => vec!["apply", "-R", "--unidiff-zero", "-"],
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": "Invalid hunk mode" })),
            )
                .into_response()
        }
    };

    let mut child = match Command::new("git")
        .args(args)
        .current_dir(req.cwd.trim())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": format!("git spawn error: {e}") })),
            )
                .into_response()
        }
    };

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(req.patch.as_bytes());
    }
    match child.wait_with_output() {
        Ok(res) if res.status.success() => Json(json!({ "ok": true })).into_response(),
        Ok(res) => Json(json!({
            "ok": false,
            "error": String::from_utf8_lossy(&res.stderr).trim().to_string(),
        }))
        .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("git apply error: {e}") })),
        )
            .into_response(),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UntrackedFilePayload {
    pub path: String,
    pub content_b64: String,
}

#[derive(Debug, Deserialize)]
pub struct GitPatchExportQuery {
    pub token: Option<String>,
    pub cwd: String,
    pub base_commit: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct GitPatchApplyRequest {
    pub cwd: String,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub create_worktree: bool,
    #[serde(default)]
    pub reset_clean: bool,
    #[serde(default)]
    pub patch: String,
    #[serde(default)]
    pub untracked: Vec<UntrackedFilePayload>,
}

fn expand_cwd(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed.starts_with('~') {
        let home = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME"));
        if let Ok(h) = home {
            return PathBuf::from(trimmed.replacen('~', &h, 1));
        }
    }
    PathBuf::from(trimmed)
}

fn is_safe_rel_path(rel: &str) -> bool {
    if rel.is_empty() || rel.contains('\0') {
        return false;
    }
    let p = std::path::Path::new(rel);
    if p.is_absolute() {
        return false;
    }
    p.components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
}

const MAX_UNTRACKED_FILE_BYTES: usize = 1024 * 1024;

pub fn export_patch_sync(
    raw_cwd: &str,
    base_commit: Option<&str>,
) -> Result<serde_json::Value, String> {
    let cwd = expand_cwd(raw_cwd);
    if !cwd.is_dir() {
        return Err("Target cwd directory does not exist".to_string());
    }
    let head_out = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&cwd)
        .output()
        .map_err(|e| format!("git rev-parse error: {e}"))?;
    if !head_out.status.success() {
        return Err(String::from_utf8_lossy(&head_out.stderr).trim().to_string());
    }
    let head = String::from_utf8_lossy(&head_out.stdout).trim().to_string();
    let base = base_commit
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("HEAD");

    let diff_out = Command::new("git")
        .args(["diff", "--binary", base])
        .current_dir(&cwd)
        .output()
        .map_err(|e| format!("git diff error: {e}"))?;
    if !diff_out.status.success() {
        return Err(String::from_utf8_lossy(&diff_out.stderr).trim().to_string());
    }
    let patch = String::from_utf8_lossy(&diff_out.stdout).to_string();

    let ls_out = Command::new("git")
        .args(["ls-files", "--others", "--exclude-standard", "-z"])
        .current_dir(&cwd)
        .output()
        .map_err(|e| format!("git ls-files error: {e}"))?;
    let mut untracked = Vec::new();
    if ls_out.status.success() {
        for raw_path in ls_out.stdout.split(|&b| b == 0) {
            if raw_path.is_empty() {
                continue;
            }
            let rel = String::from_utf8_lossy(raw_path).to_string();
            if !is_safe_rel_path(&rel) {
                continue;
            }
            let full = cwd.join(&rel);
            if let Ok(bytes) = std::fs::read(&full) {
                if bytes.len() <= MAX_UNTRACKED_FILE_BYTES {
                    untracked.push(UntrackedFilePayload {
                        path: rel,
                        content_b64: B64.encode(&bytes),
                    });
                }
            }
        }
    }

    let has_changes = !patch.trim().is_empty() || !untracked.is_empty();
    Ok(json!({
        "ok": true,
        "head": head,
        "base_commit": base,
        "patch": patch,
        "untracked": untracked,
        "has_changes": has_changes,
    }))
}

pub fn apply_patch_sync(req: &GitPatchApplyRequest) -> Result<serde_json::Value, String> {
    let base_cwd = expand_cwd(&req.cwd);
    if !base_cwd.is_dir() {
        return Err("Target cwd directory does not exist".to_string());
    }

    let target_cwd = if req.create_worktree {
        let branch = req
            .branch
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Branch is required when create_worktree is true".to_string())?;
        let base_name = base_cwd
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("repo");
        let safe_dir = format!("{base_name}-wt-{}", branch.replace(['/', '\\', ' '], "-"));
        let expected_wt = base_cwd.parent().unwrap_or(&base_cwd).join(&safe_dir);
        if expected_wt.is_dir() {
            expected_wt
        } else {
            let created = create_worktree_sync(base_cwd.to_string_lossy().as_ref(), branch)?;
            PathBuf::from(created)
        }
    } else {
        base_cwd
    };

    if req.reset_clean {
        let reset_out = Command::new("git")
            .args(["reset", "--hard", "HEAD"])
            .current_dir(&target_cwd)
            .output()
            .map_err(|e| format!("git reset error: {e}"))?;
        if !reset_out.status.success() {
            return Err(String::from_utf8_lossy(&reset_out.stderr)
                .trim()
                .to_string());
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
    }

    if !req.patch.trim().is_empty() {
        let mut child = Command::new("git")
            .args(["apply", "--binary", "--whitespace=nowarn", "-"])
            .current_dir(&target_cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("git apply spawn error: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(req.patch.as_bytes());
        }
        let out = child
            .wait_with_output()
            .map_err(|e| format!("git apply error: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
    }

    let mut untracked_count = 0usize;
    for item in &req.untracked {
        if !is_safe_rel_path(&item.path) {
            return Err(format!("Invalid untracked path: {}", item.path));
        }
        let bytes = B64
            .decode(item.content_b64.as_bytes())
            .map_err(|e| format!("Invalid base64 for {}: {e}", item.path))?;
        let dest = target_cwd.join(&item.path);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating parent dir: {e}"))?;
        }
        std::fs::write(&dest, bytes).map_err(|e| format!("Failed writing {}: {e}", item.path))?;
        untracked_count += 1;
    }

    Ok(json!({
        "ok": true,
        "target_cwd": target_cwd.to_string_lossy().to_string(),
        "applied_bytes": req.patch.len(),
        "untracked_count": untracked_count,
    }))
}

pub async fn git_patch_export_handler(
    headers: HeaderMap,
    Query(query): Query<GitPatchExportQuery>,
) -> Response {
    let token_q = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&token_q)) {
        return desk::unauthorized_response();
    }
    let cwd = query.cwd;
    let base = query.base_commit;
    match tokio::task::spawn_blocking(move || export_patch_sync(&cwd, base.as_deref())).await {
        Ok(Ok(val)) => Json(val).into_response(),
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

pub async fn git_patch_apply_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<GitPatchApplyRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    match tokio::task::spawn_blocking(move || apply_patch_sync(&req)).await {
        Ok(Ok(val)) => Json(val).into_response(),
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

    #[test]
    fn parse_unified_diff_extracts_hunks_and_counts() {
        let sample = "diff --git a/src/app.ts b/src/app.ts\n--- a/src/app.ts\n+++ b/src/app.ts\n@@ -1,3 +1,4 @@\n const a = 1\n-const b = 2\n+const b = 3\n+const c = 4\n";
        let files = parse_unified_diff(sample, false);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "src/app.ts");
        assert_eq!(files[0].additions, 2);
        assert_eq!(files[0].deletions, 1);
        assert_eq!(files[0].hunks.len(), 1);
        assert_eq!(files[0].hunks[0].new_start, 1);
        assert!(files[0].hunks[0].patch.contains("+++ b/src/app.ts"));
    }

    #[test]
    fn export_and_apply_patch_roundtrip_handles_modified_and_untracked_files() {
        let base = std::env::temp_dir().join(format!("niocm_patch_sync_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("src");
        let dst = base.join("dst");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();

        for dir in [&src, &dst] {
            assert!(Command::new("git")
                .args(["init"])
                .current_dir(dir)
                .status()
                .unwrap()
                .success());
            assert!(Command::new("git")
                .args(["config", "user.email", "test@example.com"])
                .current_dir(dir)
                .status()
                .unwrap()
                .success());
            assert!(Command::new("git")
                .args(["config", "user.name", "Test"])
                .current_dir(dir)
                .status()
                .unwrap()
                .success());
            std::fs::write(dir.join("README.md"), "hello\n").unwrap();
            assert!(Command::new("git")
                .args(["add", "."])
                .current_dir(dir)
                .status()
                .unwrap()
                .success());
            assert!(Command::new("git")
                .args(["commit", "-m", "init"])
                .current_dir(dir)
                .status()
                .unwrap()
                .success());
        }

        // Modify tracked file and add untracked nested file in src
        std::fs::write(src.join("README.md"), "hello world\n").unwrap();
        std::fs::create_dir_all(src.join("nested")).unwrap();
        std::fs::write(src.join("nested/new.txt"), "brand new\n").unwrap();

        let exported = export_patch_sync(src.to_string_lossy().as_ref(), None).unwrap();
        assert_eq!(exported["has_changes"], true);

        let untracked: Vec<UntrackedFilePayload> =
            serde_json::from_value(exported["untracked"].clone()).unwrap();
        let applied = apply_patch_sync(&GitPatchApplyRequest {
            cwd: dst.to_string_lossy().to_string(),
            branch: None,
            create_worktree: false,
            reset_clean: true,
            patch: exported["patch"].as_str().unwrap_or("").to_string(),
            untracked,
        })
        .unwrap();
        assert_eq!(applied["ok"], true);
        assert_eq!(applied["untracked_count"], 1);
        assert_eq!(
            std::fs::read_to_string(dst.join("README.md"))
                .unwrap()
                .replace("\r\n", "\n"),
            "hello world\n"
        );
        assert_eq!(
            std::fs::read_to_string(dst.join("nested/new.txt"))
                .unwrap()
                .replace("\r\n", "\n"),
            "brand new\n"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn apply_patch_rejects_parent_traversal_untracked_path() {
        let base = std::env::temp_dir().join(format!("niocm_patch_trav_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let res = apply_patch_sync(&GitPatchApplyRequest {
            cwd: base.to_string_lossy().to_string(),
            branch: None,
            create_worktree: false,
            reset_clean: false,
            patch: String::new(),
            untracked: vec![UntrackedFilePayload {
                path: "../escape.txt".to_string(),
                content_b64: B64.encode(b"bad"),
            }],
        });
        assert!(res.is_err());
        let _ = std::fs::remove_dir_all(&base);
    }
}
