use crate::{desk, gpu, worktree};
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
    sync::{LazyLock, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AssembleRole {
    Planning,
    Developing,
    Verifying,
    Auditing,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AssembleStageConfig {
    pub role: AssembleRole,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub agent: String,
    #[serde(default = "default_desk_id")]
    pub desk_id: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub extra_flags: String,
    #[serde(default)]
    pub use_worktree: bool,
    #[serde(default)]
    pub use_gpu_hub: bool,
}

fn default_true() -> bool {
    true
}

fn default_desk_id() -> String {
    "local".to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AssembleStageState {
    pub config: AssembleStageConfig,
    pub status: String,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default)]
    pub handoff_id: String,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub started_at_ms: u128,
    #[serde(default)]
    pub finished_at_ms: u128,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AssembleRun {
    pub id: String,
    pub goal: String,
    pub cwd: String,
    #[serde(default)]
    pub worktree_branch: String,
    #[serde(default)]
    pub worktree_path: String,
    pub status: String,
    pub stages: Vec<AssembleStageState>,
    pub created_at_ms: u128,
    pub updated_at_ms: u128,
}

#[derive(Debug, Deserialize)]
pub struct CreateAssembleRunRequest {
    pub goal: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub worktree_branch: String,
    #[serde(default)]
    pub worktree_path: String,
    pub stages: Vec<AssembleStageConfig>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateAssembleStageRequest {
    pub role: AssembleRole,
    pub status: String,
    #[serde(default)]
    pub handoff_id: Option<String>,
    #[serde(default)]
    pub output: Option<String>,
}

static ASSEMBLE_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn assemble_runs_path() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".nio")
        .join("niodb")
        .join("assemble_runs.json")
}

pub fn load_runs() -> Vec<AssembleRun> {
    let _g = ASSEMBLE_LOCK.lock().ok();
    let Ok(raw) = fs::read_to_string(assemble_runs_path()) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<AssembleRun>>(&raw).unwrap_or_default()
}

fn save_runs(runs: &[AssembleRun]) {
    let _g = ASSEMBLE_LOCK.lock().ok();
    let path = assemble_runs_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(runs) {
        let _ = fs::write(path, bytes);
    }
}

pub fn build_stage_env(use_gpu_hub: bool, gpu_cfg: &gpu::GpuConfig) -> HashMap<String, String> {
    let mut env = HashMap::new();
    if use_gpu_hub && gpu_cfg.enabled {
        let ollama = gpu_cfg.ollama_url.trim();
        if !ollama.is_empty() {
            env.insert("OLLAMA_HOST".to_string(), ollama.to_string());
        }
        let openai = gpu_cfg.openai_base_url.trim();
        if !openai.is_empty() {
            env.insert("OPENAI_BASE_URL".to_string(), openai.to_string());
        }
    }
    env
}

pub fn build_stage_prompt(
    role: &AssembleRole,
    goal: &str,
    cwd: &str,
    use_gpu_hub: bool,
    gpu_cfg: &gpu::GpuConfig,
) -> String {
    let stage_env = build_stage_env(use_gpu_hub, gpu_cfg);
    let mut hints = Vec::new();
    if let Some(v) = stage_env.get("OLLAMA_HOST") {
        hints.push(format!("OLLAMA_HOST={v}"));
    }
    if let Some(v) = stage_env.get("OPENAI_BASE_URL") {
        hints.push(format!("OPENAI_BASE_URL={v}"));
    }
    let gpu_note = if hints.is_empty() {
        String::new()
    } else {
        format!(
            " GPU Hub inference endpoint available ({}).",
            hints.join(", ")
        )
    };
    match role {
        AssembleRole::Planning => format!(
            "[Nio Rhino — Planning Stage] In {cwd}, analyze the repository and produce a concise architecture & implementation plan for this goal: {goal}.{gpu_note}"
        ),
        AssembleRole::Developing => format!(
            "[Nio Rhino — Developing Stage] In {cwd}, implement the required code changes cleanly and minimally for this goal: {goal}.{gpu_note}"
        ),
        AssembleRole::Verifying => format!(
            "[Nio Rhino — Verifying Stage] In {cwd}, run the relevant tests, typechecks, linters, and builds to verify the implementation for: {goal}.{gpu_note}"
        ),
        AssembleRole::Auditing => format!(
            "[Nio Rhino — Auditing Stage] In {cwd}, inspect `git diff` for security, regressions, and edge cases related to: {goal}.{gpu_note}"
        ),
    }
}

pub fn create_run(req: CreateAssembleRunRequest) -> Result<AssembleRun, String> {
    let goal = req.goal.trim().to_string();
    if goal.is_empty() {
        return Err("Goal is required".to_string());
    }
    let has_developing = req
        .stages
        .iter()
        .any(|s| s.role == AssembleRole::Developing && s.enabled);
    if !has_developing {
        return Err("Developing stage must be enabled".to_string());
    }
    let cwd = if req.cwd.trim().is_empty() {
        "~".to_string()
    } else {
        req.cwd.trim().to_string()
    };
    let expanded_cwd = if cwd.starts_with('~') {
        std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .map(|h| cwd.replacen('~', &h, 1))
            .unwrap_or_else(|_| cwd.clone())
    } else {
        cwd.clone()
    };
    let now = now_ms();
    let wants_worktree = req
        .stages
        .iter()
        .any(|s| s.role == AssembleRole::Developing && s.enabled && s.use_worktree);
    let mut worktree_branch = req.worktree_branch.trim().to_string();
    let mut worktree_path = req.worktree_path.trim().to_string();
    if wants_worktree && worktree_path.is_empty() {
        if worktree_branch.is_empty() {
            worktree_branch = format!("assemble-{now}");
        }
        match worktree::create_worktree_sync(&expanded_cwd, &worktree_branch) {
            Ok(created_path) => {
                worktree_path = created_path;
            }
            Err(err) => {
                return Err(format!(
                    "Failed to create worktree '{worktree_branch}': {err}"
                ));
            }
        }
    }

    let effective_cwd = if worktree_path.is_empty() {
        cwd.clone()
    } else {
        worktree_path.clone()
    };

    let gpu_cfg = gpu::load_gpu_config();
    let stages = req
        .stages
        .into_iter()
        .map(|cfg| {
            let status = if cfg.enabled { "pending" } else { "skipped" }.to_string();
            let prompt = if cfg.enabled {
                build_stage_prompt(&cfg.role, &goal, &effective_cwd, cfg.use_gpu_hub, &gpu_cfg)
            } else {
                String::new()
            };
            let env = if cfg.enabled {
                build_stage_env(cfg.use_gpu_hub, &gpu_cfg)
            } else {
                HashMap::new()
            };
            AssembleStageState {
                config: cfg,
                status,
                prompt,
                env,
                handoff_id: String::new(),
                output: String::new(),
                started_at_ms: 0,
                finished_at_ms: 0,
            }
        })
        .collect();

    let run = AssembleRun {
        id: format!("asm_{now}"),
        goal,
        cwd,
        worktree_branch,
        worktree_path,
        status: "running".to_string(),
        stages,
        created_at_ms: now,
        updated_at_ms: now,
    };

    let mut runs = load_runs();
    runs.insert(0, run.clone());
    runs.truncate(30);
    save_runs(&runs);
    Ok(run)
}

pub fn update_stage(run_id: &str, req: UpdateAssembleStageRequest) -> Result<AssembleRun, String> {
    let mut runs = load_runs();
    let Some(run) = runs.iter_mut().find(|r| r.id == run_id) else {
        return Err("Assemble run not found".to_string());
    };
    let now = now_ms();
    let Some(stage) = run.stages.iter_mut().find(|s| s.config.role == req.role) else {
        return Err("Stage not found".to_string());
    };
    stage.status = req.status.clone();
    if req.status == "running" && stage.started_at_ms == 0 {
        stage.started_at_ms = now;
    }
    if req.status == "completed" || req.status == "failed" || req.status == "skipped" {
        stage.finished_at_ms = now;
    }
    if let Some(hid) = req.handoff_id {
        stage.handoff_id = hid;
    }
    if let Some(out) = req.output {
        stage.output = out.chars().take(2000).collect();
    }

    if run.stages.iter().any(|s| s.status == "failed") {
        run.status = "failed".to_string();
    } else if run
        .stages
        .iter()
        .all(|s| s.status == "completed" || s.status == "skipped")
    {
        run.status = "completed".to_string();
    } else if run.status != "aborted" {
        run.status = "running".to_string();
    }
    run.updated_at_ms = now;
    let cloned = run.clone();
    save_runs(&runs);
    Ok(cloned)
}

pub fn abort_run(run_id: &str) -> Result<AssembleRun, String> {
    let mut runs = load_runs();
    let Some(run) = runs.iter_mut().find(|r| r.id == run_id) else {
        return Err("Assemble run not found".to_string());
    };
    let now = now_ms();
    run.status = "aborted".to_string();
    run.updated_at_ms = now;
    for s in &mut run.stages {
        if s.status == "pending" || s.status == "running" {
            s.status = "skipped".to_string();
            s.finished_at_ms = now;
        }
    }
    let cloned = run.clone();
    save_runs(&runs);
    Ok(cloned)
}

pub async fn list_assemble_runs_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    Json(json!({ "ok": true, "runs": load_runs() })).into_response()
}

pub async fn create_assemble_run_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<CreateAssembleRunRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    match create_run(req) {
        Ok(run) => Json(json!({ "ok": true, "run": run })).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        )
            .into_response(),
    }
}

pub async fn update_assemble_stage_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Path(id): Path<String>,
    Json(req): Json<UpdateAssembleStageRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    match update_stage(&id, req) {
        Ok(run) => Json(json!({ "ok": true, "run": run })).into_response(),
        Err(err) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": err })),
        )
            .into_response(),
    }
}

pub async fn abort_assemble_run_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Path(id): Path<String>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    match abort_run(&id) {
        Ok(run) => Json(json!({ "ok": true, "run": run })).into_response(),
        Err(err) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": err })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_stage_prompt_includes_role_and_gpu_hint() {
        let cfg = gpu::GpuConfig {
            enabled: true,
            is_hub: true,
            hub_desk_id: "gpu-box".to_string(),
            ollama_url: "http://10.0.0.5:11434".to_string(),
            openai_base_url: String::new(),
        };
        let p = build_stage_prompt(
            &AssembleRole::Developing,
            "Add /healthz endpoint",
            "/tmp/repo",
            true,
            &cfg,
        );
        assert!(p.contains("Developing Stage"));
        assert!(p.contains("Add /healthz endpoint"));
        assert!(p.contains("OLLAMA_HOST=http://10.0.0.5:11434"));
    }

    #[test]
    fn build_stage_env_populates_gpu_hub_vars() {
        let cfg = gpu::GpuConfig {
            enabled: true,
            is_hub: true,
            hub_desk_id: "gpu-box".to_string(),
            ollama_url: "http://10.0.0.5:11434".to_string(),
            openai_base_url: "http://10.0.0.5:8000/v1".to_string(),
        };
        let env = build_stage_env(true, &cfg);
        assert_eq!(
            env.get("OLLAMA_HOST").map(String::as_str),
            Some("http://10.0.0.5:11434")
        );
        assert_eq!(
            env.get("OPENAI_BASE_URL").map(String::as_str),
            Some("http://10.0.0.5:8000/v1")
        );
        assert!(build_stage_env(false, &cfg).is_empty());
    }

    #[test]
    fn create_run_requires_developing_stage() {
        let res = create_run(CreateAssembleRunRequest {
            goal: "Test".to_string(),
            cwd: "~".to_string(),
            worktree_branch: String::new(),
            worktree_path: String::new(),
            stages: vec![AssembleStageConfig {
                role: AssembleRole::Planning,
                enabled: true,
                agent: "claude".to_string(),
                desk_id: "local".to_string(),
                model: String::new(),
                extra_flags: String::new(),
                use_worktree: false,
                use_gpu_hub: false,
            }],
        });
        assert!(res.is_err());
    }
}
