use crate::{assemble, desk, gpu, worktree};
use axum::{
    extract::{Path, Query},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    process::Command,
    sync::{LazyLock, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BakeoffContenderConfig {
    pub id: String,
    pub agent: String,
    #[serde(default = "default_desk_id")]
    pub desk_id: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub extra_flags: String,
    #[serde(default)]
    pub use_gpu_hub: bool,
}

fn default_desk_id() -> String {
    "local".to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BakeoffContenderState {
    pub config: BakeoffContenderConfig,
    pub branch: String,
    pub worktree_path: String,
    pub status: String,
    pub prompt: String,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default)]
    pub files_changed: usize,
    #[serde(default)]
    pub additions: usize,
    #[serde(default)]
    pub deletions: usize,
    #[serde(default)]
    pub changed_files: Vec<String>,
    #[serde(default)]
    pub diff_preview: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BakeoffRun {
    pub id: String,
    pub prompt: String,
    pub cwd: String,
    pub status: String,
    #[serde(default)]
    pub winner_id: String,
    pub contenders: Vec<BakeoffContenderState>,
    pub created_at_ms: u128,
    pub updated_at_ms: u128,
}

#[derive(Debug, Deserialize)]
pub struct CreateBakeoffRequest {
    pub prompt: String,
    #[serde(default)]
    pub cwd: String,
    pub contenders: Vec<BakeoffContenderConfig>,
}

#[derive(Debug, Deserialize)]
pub struct PickWinnerRequest {
    pub winner_id: String,
}

static BAKEOFF_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn bakeoff_runs_path() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".nio")
        .join("niodb")
        .join("bakeoff_runs.json")
}

pub fn load_runs() -> Vec<BakeoffRun> {
    let _g = BAKEOFF_LOCK.lock().ok();
    let Ok(raw) = fs::read_to_string(bakeoff_runs_path()) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<BakeoffRun>>(&raw).unwrap_or_default()
}

fn save_runs(runs: &[BakeoffRun]) {
    let _g = BAKEOFF_LOCK.lock().ok();
    let path = bakeoff_runs_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(runs) {
        let _ = fs::write(path, bytes);
    }
}

pub fn create_bakeoff(req: CreateBakeoffRequest) -> Result<BakeoffRun, String> {
    let prompt = req.prompt.trim().to_string();
    if prompt.is_empty() {
        return Err("Prompt is required".to_string());
    }
    if req.contenders.len() < 2 {
        return Err("At least 2 contenders are required for a Bake-Off".to_string());
    }
    let cwd = if req.cwd.trim().is_empty() {
        "~".to_string()
    } else {
        req.cwd.trim().to_string()
    };
    let expanded_cwd = worktree::expand_cwd_path(&cwd);
    let expanded_str = expanded_cwd.to_string_lossy().to_string();
    let now = now_ms();
    let gpu_cfg = gpu::load_gpu_config();

    let mut contenders = Vec::with_capacity(req.contenders.len());
    let mut created_worktrees: Vec<(String, String)> = Vec::new();

    for (idx, cfg) in req.contenders.into_iter().enumerate() {
        let cid = if cfg.id.trim().is_empty() {
            format!("c{}", idx + 1)
        } else {
            cfg.id.trim().to_string()
        };
        let safe_cid: String = cid
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        let branch = format!("bakeoff-{now}-{safe_cid}");
        let wt_path = match worktree::create_worktree_sync(&expanded_str, &branch) {
            Ok(p) => p,
            Err(err) => {
                for (p, b) in &created_worktrees {
                    let _ = worktree::remove_worktree_sync(&expanded_str, p, Some(b));
                }
                return Err(format!(
                    "Failed to create worktree for contender '{cid}': {err}"
                ));
            }
        };
        created_worktrees.push((wt_path.clone(), branch.clone()));
        let env = assemble::build_stage_env(cfg.use_gpu_hub, &gpu_cfg);
        let full_prompt = format!(
            "[Nio Bake-Off — Contender {cid}] In {wt_path}, complete this task cleanly and concisely: {prompt}"
        );
        contenders.push(BakeoffContenderState {
            config: BakeoffContenderConfig { id: cid, ..cfg },
            branch,
            worktree_path: wt_path,
            status: "running".to_string(),
            prompt: full_prompt,
            env,
            files_changed: 0,
            additions: 0,
            deletions: 0,
            changed_files: Vec::new(),
            diff_preview: String::new(),
        });
    }

    let run = BakeoffRun {
        id: format!("bk_{now}"),
        prompt,
        cwd,
        status: "running".to_string(),
        winner_id: String::new(),
        contenders,
        created_at_ms: now,
        updated_at_ms: now,
    };
    let mut runs = load_runs();
    runs.insert(0, run.clone());
    runs.truncate(20);
    save_runs(&runs);
    Ok(run)
}

fn inspect_contender_diff(c: &mut BakeoffContenderState) {
    if c.worktree_path.is_empty() {
        return;
    }
    let diff_out = Command::new("git")
        .args(["diff", "HEAD"])
        .current_dir(&c.worktree_path)
        .output();
    let mut parsed_files = Vec::new();
    let mut diff_text = String::new();
    if let Ok(out) = diff_out {
        if out.status.success() {
            diff_text = String::from_utf8_lossy(&out.stdout).to_string();
            parsed_files = worktree::parse_unified_diff(&diff_text, false);
        }
    }
    let untracked_out = Command::new("git")
        .args(["ls-files", "--others", "--exclude-standard"])
        .current_dir(&c.worktree_path)
        .output();
    let mut changed_files: Vec<String> = parsed_files.iter().map(|f| f.path.clone()).collect();
    if let Ok(uout) = untracked_out {
        if uout.status.success() {
            for line in String::from_utf8_lossy(&uout.stdout).lines() {
                let f = line.trim();
                if !f.is_empty() && !changed_files.iter().any(|x| x == f) {
                    changed_files.push(f.to_string());
                }
            }
        }
    }
    c.additions = parsed_files.iter().map(|f| f.additions).sum();
    c.deletions = parsed_files.iter().map(|f| f.deletions).sum();
    c.files_changed = changed_files.len();
    c.changed_files = changed_files;
    c.diff_preview = diff_text.chars().take(4000).collect();
}

pub fn compare_bakeoff(run_id: &str) -> Result<BakeoffRun, String> {
    let mut runs = load_runs();
    let Some(run) = runs.iter_mut().find(|r| r.id == run_id) else {
        return Err("Bake-Off run not found".to_string());
    };
    for c in &mut run.contenders {
        inspect_contender_diff(c);
    }
    run.updated_at_ms = now_ms();
    let cloned = run.clone();
    save_runs(&runs);
    Ok(cloned)
}

pub fn pick_winner(run_id: &str, winner_id: &str) -> Result<BakeoffRun, String> {
    let mut runs = load_runs();
    let Some(run) = runs.iter_mut().find(|r| r.id == run_id) else {
        return Err("Bake-Off run not found".to_string());
    };
    let Some(winner) = run.contenders.iter().find(|c| c.config.id == winner_id) else {
        return Err(format!("Contender '{winner_id}' not found"));
    };
    if winner.worktree_path.is_empty() {
        return Err("Winner worktree is no longer available".to_string());
    }

    let exported = worktree::export_patch_sync(&winner.worktree_path, None)?;
    let patch = exported["patch"].as_str().unwrap_or("").to_string();
    let untracked: Vec<worktree::UntrackedFilePayload> =
        serde_json::from_value(exported["untracked"].clone()).unwrap_or_default();

    worktree::apply_patch_sync(&worktree::GitPatchApplyRequest {
        cwd: run.cwd.clone(),
        branch: None,
        create_worktree: false,
        reset_clean: false,
        patch,
        untracked,
    })?;

    for c in &mut run.contenders {
        inspect_contender_diff(c);
        c.status = if c.config.id == winner_id {
            "winner".to_string()
        } else {
            "discarded".to_string()
        };
        if !c.worktree_path.is_empty() {
            let _ = worktree::remove_worktree_sync(&run.cwd, &c.worktree_path, Some(&c.branch));
            c.worktree_path.clear();
        }
    }
    run.winner_id = winner_id.to_string();
    run.status = "completed".to_string();
    run.updated_at_ms = now_ms();
    let cloned = run.clone();
    save_runs(&runs);
    Ok(cloned)
}

pub fn discard_bakeoff(run_id: &str) -> Result<BakeoffRun, String> {
    let mut runs = load_runs();
    let Some(run) = runs.iter_mut().find(|r| r.id == run_id) else {
        return Err("Bake-Off run not found".to_string());
    };
    for c in &mut run.contenders {
        if !c.worktree_path.is_empty() {
            let _ = worktree::remove_worktree_sync(&run.cwd, &c.worktree_path, Some(&c.branch));
            c.worktree_path.clear();
        }
        c.status = "discarded".to_string();
    }
    run.status = "discarded".to_string();
    run.updated_at_ms = now_ms();
    let cloned = run.clone();
    save_runs(&runs);
    Ok(cloned)
}

pub async fn list_bakeoff_runs_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    Json(json!({ "ok": true, "runs": load_runs() })).into_response()
}

pub async fn create_bakeoff_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<CreateBakeoffRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    match tokio::task::spawn_blocking(move || create_bakeoff(req)).await {
        Ok(Ok(run)) => Json(json!({ "ok": true, "run": run })).into_response(),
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

pub async fn compare_bakeoff_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Path(id): Path<String>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    match tokio::task::spawn_blocking(move || compare_bakeoff(&id)).await {
        Ok(Ok(run)) => Json(json!({ "ok": true, "run": run })).into_response(),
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

pub async fn pick_winner_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Path(id): Path<String>,
    Json(req): Json<PickWinnerRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    match tokio::task::spawn_blocking(move || pick_winner(&id, &req.winner_id)).await {
        Ok(Ok(run)) => Json(json!({ "ok": true, "run": run })).into_response(),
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

pub async fn discard_bakeoff_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Path(id): Path<String>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    match tokio::task::spawn_blocking(move || discard_bakeoff(&id)).await {
        Ok(Ok(run)) => Json(json!({ "ok": true, "run": run })).into_response(),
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
    fn create_bakeoff_requires_two_contenders() {
        let res = create_bakeoff(CreateBakeoffRequest {
            prompt: "Test".to_string(),
            cwd: ".".to_string(),
            contenders: vec![BakeoffContenderConfig {
                id: "A".to_string(),
                agent: "claude".to_string(),
                desk_id: "local".to_string(),
                model: String::new(),
                extra_flags: String::new(),
                use_gpu_hub: false,
            }],
        });
        assert!(res.is_err());
    }

    #[test]
    fn bakeoff_create_compare_and_pick_winner_roundtrip() {
        let base = std::env::temp_dir().join(format!("niocm_bakeoff_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let repo = base.join("repo");
        std::fs::create_dir_all(&repo).unwrap();

        assert!(Command::new("git")
            .args(["init"])
            .current_dir(&repo)
            .status()
            .unwrap()
            .success());
        assert!(Command::new("git")
            .args(["config", "user.email", "test@example.com"])
            .current_dir(&repo)
            .status()
            .unwrap()
            .success());
        assert!(Command::new("git")
            .args(["config", "user.name", "Test"])
            .current_dir(&repo)
            .status()
            .unwrap()
            .success());
        std::fs::write(repo.join("app.txt"), "base\n").unwrap();
        assert!(Command::new("git")
            .args(["add", "."])
            .current_dir(&repo)
            .status()
            .unwrap()
            .success());
        assert!(Command::new("git")
            .args(["commit", "-m", "init"])
            .current_dir(&repo)
            .status()
            .unwrap()
            .success());

        let run = create_bakeoff(CreateBakeoffRequest {
            prompt: "Update app".to_string(),
            cwd: repo.to_string_lossy().to_string(),
            contenders: vec![
                BakeoffContenderConfig {
                    id: "A".to_string(),
                    agent: "claude".to_string(),
                    desk_id: "local".to_string(),
                    model: String::new(),
                    extra_flags: String::new(),
                    use_gpu_hub: false,
                },
                BakeoffContenderConfig {
                    id: "B".to_string(),
                    agent: "codex".to_string(),
                    desk_id: "local".to_string(),
                    model: String::new(),
                    extra_flags: String::new(),
                    use_gpu_hub: false,
                },
            ],
        })
        .unwrap();

        assert_eq!(run.contenders.len(), 2);
        let wt_a = run.contenders[0].worktree_path.clone();
        let wt_b = run.contenders[1].worktree_path.clone();
        std::fs::write(PathBuf::from(&wt_a).join("app.txt"), "winner A\n").unwrap();
        std::fs::write(PathBuf::from(&wt_b).join("app.txt"), "loser B\n").unwrap();

        let compared = compare_bakeoff(&run.id).unwrap();
        assert_eq!(compared.contenders[0].files_changed, 1);
        assert_eq!(compared.contenders[0].additions, 1);

        let finished = pick_winner(&run.id, "A").unwrap();
        assert_eq!(finished.status, "completed");
        assert_eq!(finished.winner_id, "A");
        assert_eq!(
            std::fs::read_to_string(repo.join("app.txt"))
                .unwrap()
                .replace("\r\n", "\n"),
            "winner A\n"
        );
        assert!(!PathBuf::from(&wt_a).exists());
        assert!(!PathBuf::from(&wt_b).exists());

        let _ = std::fs::remove_dir_all(&base);
    }
}
