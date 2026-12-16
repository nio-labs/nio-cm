use crate::{alerts, desk, vault};
use axum::{
    extract::{Path, Query},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::Read,
    path::{Path as StdPath, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, LazyLock, Mutex,
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};

const MAX_RUNS: usize = 50;
const MAX_OUTPUT_BYTES: usize = 256 * 1024;
const DEFAULT_TIMEOUT_SECS: u64 = 900;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FleetTargetRecord {
    pub desk_id: String,
    pub desk_name: String,
    pub job_id: String,
    pub command: String,
    #[serde(default)]
    pub effective_cwd: String,
    pub status: String,
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub output_tail: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FleetRunRecord {
    pub id: String,
    pub preset: String,
    pub mode: String,
    pub cwd: String,
    pub command: String,
    #[serde(default)]
    pub setup_cmd: String,
    #[serde(default)]
    pub teardown_cmd: String,
    #[serde(default)]
    pub use_worktree: bool,
    #[serde(default)]
    pub warm_runner: bool,
    #[serde(default)]
    pub sync_patch: bool,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    pub created_at_ms: u64,
    pub targets: Vec<FleetTargetRecord>,
}

fn default_timeout_secs() -> u64 {
    DEFAULT_TIMEOUT_SECS
}

#[derive(Debug, Deserialize)]
pub struct FleetProbeQuery {
    pub token: Option<String>,
    pub cwd: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct FleetExecRequest {
    pub job_id: Option<String>,
    pub cwd: Option<String>,
    pub command: String,
    pub setup_cmd: Option<String>,
    pub teardown_cmd: Option<String>,
    pub use_worktree: Option<bool>,
    pub warm_runner: Option<bool>,
    pub timeout_secs: Option<u64>,
    pub vault_project: Option<String>,
    pub env: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Deserialize)]
pub struct SaveFleetRunRequest {
    pub run: FleetRunRecord,
}

#[derive(Clone, Debug, Serialize)]
pub struct FleetJobState {
    pub job_id: String,
    pub status: String,
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
    pub effective_cwd: String,
    pub output_tail: String,
}

struct LiveJob {
    state: Arc<Mutex<FleetJobState>>,
    aborted: Arc<AtomicBool>,
    pid: Arc<Mutex<Option<u32>>>,
}

static LIVE_JOBS: LazyLock<Mutex<HashMap<String, Arc<LiveJob>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static RUNS_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn runs_path() -> PathBuf {
    home_dir()
        .join(".nio")
        .join("niodb")
        .join("fleet_runs.json")
}

fn fleet_worktrees_root() -> PathBuf {
    home_dir().join(".nio").join("fleet-worktrees")
}

fn load_runs() -> Vec<FleetRunRecord> {
    let Ok(raw) = fs::read_to_string(runs_path()) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<FleetRunRecord>>(&raw).unwrap_or_default()
}

fn save_runs(runs: &[FleetRunRecord]) {
    let path = runs_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    if let Ok(bytes) = serde_json::to_vec_pretty(runs) {
        if fs::write(&tmp, &bytes).is_ok() {
            if fs::rename(&tmp, &path).is_err() {
                let _ = fs::write(&path, &bytes);
                let _ = fs::remove_file(&tmp);
            }
        } else {
            let _ = fs::write(&path, &bytes);
        }
    }
}

pub fn mask_with_env_values(input: &str, secret_values: &[String]) -> String {
    let mut out = vault::mask_secrets(input);
    for val in secret_values {
        let trimmed = val.trim();
        if trimmed.len() >= 4 {
            out = out.replace(trimmed, "***REDACTED***");
        }
    }
    out
}

pub fn append_bounded_tail(buf: &mut String, chunk: &str, max_bytes: usize) {
    if chunk.is_empty() {
        return;
    }
    buf.push_str(chunk);
    if buf.len() > max_bytes {
        let mut cut = buf.len() - max_bytes;
        while cut < buf.len() && !buf.is_char_boundary(cut) {
            cut += 1;
        }
        buf.drain(..cut);
    }
}

fn command_exists(bin: &str) -> bool {
    let finder = if cfg!(windows) { "where" } else { "which" };
    Command::new(finder)
        .arg(bin)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

pub fn probe_environment(cwd: &str) -> serde_json::Value {
    let trimmed = cwd.trim();
    let target = StdPath::new(if trimmed.is_empty() { "." } else { trimmed });
    let cwd_exists = target.is_dir();
    let is_git_repo = cwd_exists
        && Command::new("git")
            .args(["rev-parse", "--is-inside-work-tree"])
            .current_dir(target)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());

    let mut tools = BTreeMap::new();
    for tool in [
        "git",
        "playwright",
        "vitest",
        "cargo",
        "pytest",
        "k6",
        "pnpm",
        "npm",
    ] {
        tools.insert(tool.to_string(), command_exists(tool));
    }

    json!({
        "ok": true,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "cwd": target.to_string_lossy(),
        "cwd_exists": cwd_exists,
        "is_git_repo": is_git_repo,
        "tools": tools
    })
}

fn kill_process_tree(pid: u32) {
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-TERM", &format!("-{pid}")])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = Command::new("kill")
            .args(["-KILL", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn prepare_worktree(repo_cwd: &StdPath, key: &str, warm: bool) -> Result<PathBuf, String> {
    let safe_key: String = key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let wt_dir = fleet_worktrees_root().join(safe_key);
    if warm && wt_dir.is_dir() {
        return Ok(wt_dir);
    }
    if wt_dir.exists() {
        let _ = Command::new("git")
            .args(["worktree", "remove", "--force", &wt_dir.to_string_lossy()])
            .current_dir(repo_cwd)
            .status();
        let _ = fs::remove_dir_all(&wt_dir);
    }
    if let Some(parent) = wt_dir.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed to create worktree root: {e}"))?;
    }
    let out = Command::new("git")
        .args([
            "worktree",
            "add",
            "--detach",
            &wt_dir.to_string_lossy(),
            "HEAD",
        ])
        .current_dir(repo_cwd)
        .output()
        .map_err(|e| format!("Failed to run git worktree add: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(wt_dir)
}

fn cleanup_worktree(repo_cwd: &StdPath, wt_dir: &StdPath) {
    let _ = Command::new("git")
        .args(["worktree", "remove", "--force", &wt_dir.to_string_lossy()])
        .current_dir(repo_cwd)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = fs::remove_dir_all(wt_dir);
}

fn run_shell_step(
    cmd_str: &str,
    cwd: &StdPath,
    env_map: &BTreeMap<String, String>,
    secret_values: &[String],
    timeout_secs: u64,
    job: Option<&Arc<LiveJob>>,
) -> (Option<i32>, bool, bool) {
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/C", cmd_str]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-lc", cmd_str]);
        c
    };
    cmd.current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env_map {
        cmd.env(k, v);
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            if let Some(j) = job {
                let mut st = j.state.lock().unwrap_or_else(|e| e.into_inner());
                let line = format!("\n[fleet] Failed to spawn command: {e}\n");
                append_bounded_tail(&mut st.output_tail, &line, MAX_OUTPUT_BYTES);
            }
            return (None, false, false);
        }
    };

    let pid = child.id();
    if let Some(j) = job {
        *j.pid.lock().unwrap_or_else(|e| e.into_inner()) = Some(pid);
    }

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let append_pipe = |pipe: Option<Box<dyn Read + Send>>,
                       job_ref: Option<Arc<LiveJob>>,
                       secrets: Vec<String>| {
        std::thread::spawn(move || {
            let Some(mut reader) = pipe else { return };
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let text =
                            mask_with_env_values(&String::from_utf8_lossy(&buf[..n]), &secrets);
                        if let Some(ref j) = job_ref {
                            let mut st = j.state.lock().unwrap_or_else(|e| e.into_inner());
                            append_bounded_tail(&mut st.output_tail, &text, MAX_OUTPUT_BYTES);
                        }
                    }
                }
            }
        })
    };

    let t_out = append_pipe(
        stdout.map(|s| Box::new(s) as Box<dyn Read + Send>),
        job.cloned(),
        secret_values.to_vec(),
    );
    let t_err = append_pipe(
        stderr.map(|s| Box::new(s) as Box<dyn Read + Send>),
        job.cloned(),
        secret_values.to_vec(),
    );

    let start = Instant::now();
    let mut timed_out = false;
    let mut aborted = false;
    let mut exit_code = None;

    loop {
        if let Some(j) = job {
            if j.aborted.load(Ordering::SeqCst) {
                aborted = true;
                kill_process_tree(pid);
                let _ = child.kill();
                break;
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                exit_code = status.code();
                break;
            }
            Ok(None) => {
                if start.elapsed().as_secs() >= timeout_secs {
                    timed_out = true;
                    kill_process_tree(pid);
                    let _ = child.kill();
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(_) => break,
        }
    }

    let _ = child.wait();
    let _ = t_out.join();
    let _ = t_err.join();
    if let Some(j) = job {
        *j.pid.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    (exit_code, timed_out, aborted)
}

fn execute_job_blocking(req: FleetExecRequest, job: Arc<LiveJob>) {
    let start = Instant::now();
    let cwd_raw = req.cwd.as_deref().unwrap_or(".").trim();
    let base_cwd = PathBuf::from(if cwd_raw.is_empty() { "." } else { cwd_raw });
    let timeout_secs = req
        .timeout_secs
        .unwrap_or(DEFAULT_TIMEOUT_SECS)
        .clamp(5, 7200);
    let warm = req.warm_runner.unwrap_or(false);
    let use_wt = req.use_worktree.unwrap_or(false);

    // Load Vault secrets in-memory if requested (never written to disk)
    let mut env_map = BTreeMap::new();
    let mut secret_values = Vec::new();
    if let Some(ref proj) = req.vault_project {
        let proj = proj.trim();
        if !proj.is_empty() {
            let store = vault::load_vault();
            if let Some(entries) = store.projects.get(proj) {
                for (k, v) in entries {
                    env_map.insert(k.clone(), v.clone());
                    secret_values.push(v.clone());
                }
            }
        }
    }
    if let Some(extra) = req.env {
        for (k, v) in extra {
            secret_values.push(v.clone());
            env_map.insert(k, v);
        }
    }

    let mut created_wt: Option<PathBuf> = None;
    let effective_cwd = if use_wt {
        let job_key = {
            let st = job.state.lock().unwrap_or_else(|e| e.into_inner());
            if warm {
                format!("warm-{}", st.job_id.split('-').next().unwrap_or("default"))
            } else {
                st.job_id.clone()
            }
        };
        match prepare_worktree(&base_cwd, &job_key, warm) {
            Ok(wt) => {
                created_wt = Some(wt.clone());
                wt
            }
            Err(err) => {
                let mut st = job.state.lock().unwrap_or_else(|e| e.into_inner());
                append_bounded_tail(
                    &mut st.output_tail,
                    &format!("[fleet] Worktree error: {err}\n"),
                    MAX_OUTPUT_BYTES,
                );
                st.status = "failed".to_string();
                st.duration_ms = start.elapsed().as_millis() as u64;
                return;
            }
        }
    } else {
        base_cwd.clone()
    };

    {
        let mut st = job.state.lock().unwrap_or_else(|e| e.into_inner());
        st.effective_cwd = effective_cwd.to_string_lossy().to_string();
    }

    let mut final_status = "passed".to_string();
    let mut final_code: Option<i32> = Some(0);

    // 1. Optional setup_cmd
    if let Some(setup) = req
        .setup_cmd
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let (code, timed_out, aborted) = run_shell_step(
            setup,
            &effective_cwd,
            &env_map,
            &secret_values,
            timeout_secs,
            Some(&job),
        );
        if aborted {
            final_status = "aborted".to_string();
            final_code = code;
        } else if timed_out {
            final_status = "timed_out".to_string();
            final_code = code;
        } else if code != Some(0) {
            final_status = "failed".to_string();
            final_code = code;
        }
    }

    // 2. Main command (if setup succeeded)
    if final_status == "passed" {
        let (code, timed_out, aborted) = run_shell_step(
            req.command.trim(),
            &effective_cwd,
            &env_map,
            &secret_values,
            timeout_secs,
            Some(&job),
        );
        final_code = code;
        if aborted {
            final_status = "aborted".to_string();
        } else if timed_out {
            final_status = "timed_out".to_string();
        } else if code != Some(0) {
            final_status = "failed".to_string();
        }
    }

    // 3. Guaranteed teardown_cmd (even on failure, timeout, or abort)
    if let Some(teardown) = req
        .teardown_cmd
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let _ = run_shell_step(
            teardown,
            &effective_cwd,
            &env_map,
            &secret_values,
            120,
            Some(&job),
        );
    }

    if !warm {
        if let Some(ref wt) = created_wt {
            cleanup_worktree(&base_cwd, wt);
        }
    }

    let mut st = job.state.lock().unwrap_or_else(|e| e.into_inner());
    st.status = final_status;
    st.exit_code = final_code;
    st.duration_ms = start.elapsed().as_millis() as u64;
}

pub async fn probe_handler(headers: HeaderMap, Query(query): Query<FleetProbeQuery>) -> Response {
    let tq = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&tq)) {
        return desk::unauthorized_response();
    }
    let cwd = query.cwd.unwrap_or_else(|| ".".to_string());
    let result = tokio::task::spawn_blocking(move || probe_environment(&cwd))
        .await
        .unwrap_or_else(|_| json!({ "ok": false, "error": "Probe task failed" }));
    Json(result).into_response()
}

pub async fn exec_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<FleetExecRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    if req.command.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "command is required" })),
        )
            .into_response();
    }

    let job_id = req
        .job_id
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("flt-{}", now_ms()));

    let state = FleetJobState {
        job_id: job_id.clone(),
        status: "running".to_string(),
        exit_code: None,
        duration_ms: 0,
        effective_cwd: req.cwd.clone().unwrap_or_else(|| ".".to_string()),
        output_tail: String::new(),
    };
    let job = Arc::new(LiveJob {
        state: Arc::new(Mutex::new(state.clone())),
        aborted: Arc::new(AtomicBool::new(false)),
        pid: Arc::new(Mutex::new(None)),
    });

    {
        let mut jobs = LIVE_JOBS.lock().unwrap_or_else(|e| e.into_inner());
        jobs.insert(job_id.clone(), job.clone());
    }

    std::thread::spawn(move || execute_job_blocking(req, job));

    Json(json!({ "ok": true, "job": state })).into_response()
}

pub async fn exec_status_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Path(job_id): Path<String>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let job_opt = {
        let jobs = LIVE_JOBS.lock().unwrap_or_else(|e| e.into_inner());
        jobs.get(&job_id).cloned()
    };
    let Some(job) = job_opt else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "Fleet job not found" })),
        )
            .into_response();
    };
    let st = job.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
    Json(json!({ "ok": true, "job": st })).into_response()
}

pub async fn exec_abort_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Path(job_id): Path<String>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let job_opt = {
        let jobs = LIVE_JOBS.lock().unwrap_or_else(|e| e.into_inner());
        jobs.get(&job_id).cloned()
    };
    let Some(job) = job_opt else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "Fleet job not found" })),
        )
            .into_response();
    };
    job.aborted.store(true, Ordering::SeqCst);
    if let Some(pid) = *job.pid.lock().unwrap_or_else(|e| e.into_inner()) {
        kill_process_tree(pid);
    }
    Json(json!({ "ok": true })).into_response()
}

pub async fn list_runs_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let _g = RUNS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let runs = load_runs();
    Json(json!({ "ok": true, "runs": runs })).into_response()
}

pub async fn save_run_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<SaveFleetRunRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let _g = RUNS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut runs = load_runs();
    let mut clean_run = req.run;
    for t in &mut clean_run.targets {
        t.output_tail = vault::mask_secrets(&t.output_tail);
        if t.status == "passed" {
            record_desk_outcome(&t.desk_id, true);
        } else if t.status == "failed" || t.status == "timed_out" {
            record_desk_outcome(&t.desk_id, false);
        }
    }
    if let Some(pos) = runs.iter().position(|r| r.id == clean_run.id) {
        runs[pos] = clean_run.clone();
    } else {
        runs.insert(0, clean_run.clone());
        if runs.len() > MAX_RUNS {
            runs.truncate(MAX_RUNS);
        }
    }
    save_runs(&runs);
    let any_active = clean_run
        .targets
        .iter()
        .any(|t| matches!(t.status.as_str(), "pending" | "syncing" | "running"));
    if !any_active {
        let failed_desks: Vec<String> = clean_run
            .targets
            .iter()
            .filter(|t| t.status == "failed" || t.status == "timed_out")
            .map(|t| format!("{} ({})", t.desk_name, t.status))
            .collect();
        if !failed_desks.is_empty() {
            let alert_cfg = alerts::load_alert_config();
            if alert_cfg.webhook_enabled && !alert_cfg.webhook_url.trim().is_empty() {
                let title = format!("Fleet Matrix Failed: {}", clean_run.command);
                let msg = format!("Failed Desks: {}", failed_desks.join(", "));
                let desk_list = failed_desks.join(", ");
                tokio::spawn(async move {
                    let _ = alerts::send_webhook(
                        &alert_cfg.webhook_url,
                        &alert_cfg.webhook_format,
                        "fleet_failed",
                        &title,
                        &msg,
                        "Fleet Runner",
                        &desk_list,
                    )
                    .await;
                });
            }
        }
    }
    Json(json!({ "ok": true, "run": clean_run })).into_response()
}

// ---------------------------------------------------------------------------
// v0.7.8: Smart Sharding, Structured Report Parsing, History & SHA-256 Artifacts
// ---------------------------------------------------------------------------

const MAX_ARTIFACT_BYTES_PER_DESK: u64 = 50 * 1024 * 1024;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TestHistoryEntry {
    pub passes: u32,
    pub fails: u32,
    pub last_duration_ms: u64,
    #[serde(default)]
    pub failed_oses: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct ShardPlanRequest {
    pub command: String,
    pub desk_ids: Vec<String>,
    pub files: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ShardAssignment {
    pub desk_id: String,
    pub shard_index: usize,
    pub total_shards: usize,
    pub command: String,
    pub estimated_ms: u64,
    pub files: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct ParseReportRequest {
    pub format: String, // "playwright" | "junit"
    pub raw: String,
    pub os: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ParsedTestFailure {
    pub name: String,
    pub message: String,
    pub duration_ms: u64,
    pub tag: String, // "flaky" | "os_specific" | "new_regression"
}

#[derive(Clone, Debug, Serialize)]
pub struct ParsedReportSummary {
    pub passed: u32,
    pub failed: u32,
    pub flaky: u32,
    pub skipped: u32,
    pub total: u32,
    pub failures: Vec<ParsedTestFailure>,
}

#[derive(Debug, Deserialize)]
pub struct CollectArtifactsRequest {
    pub run_id: String,
    pub desk_id: String,
    pub cwd: String,
    pub paths: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ArtifactEntry {
    pub run_id: String,
    pub desk_id: String,
    pub rel_path: String,
    pub kind: String,
    pub size_bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Deserialize)]
pub struct ArtifactListQuery {
    pub token: Option<String>,
    pub run_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ArtifactDownloadQuery {
    pub token: Option<String>,
    pub run_id: String,
    pub desk_id: String,
    pub path: String,
}

fn history_path() -> PathBuf {
    home_dir()
        .join(".nio")
        .join("niodb")
        .join("fleet_test_history.json")
}

fn fleet_storage_root() -> PathBuf {
    home_dir().join(".nio").join("storage").join("fleet")
}

fn load_test_history() -> BTreeMap<String, TestHistoryEntry> {
    let Ok(raw) = fs::read_to_string(history_path()) else {
        return BTreeMap::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn save_test_history(hist: &BTreeMap<String, TestHistoryEntry>) {
    let path = history_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(hist) {
        let _ = fs::write(path, bytes);
    }
}

fn sanitize_segment(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

pub fn plan_shards(
    command: &str,
    desk_ids: &[String],
    files: &[String],
    hist: &BTreeMap<String, TestHistoryEntry>,
) -> Vec<ShardAssignment> {
    let total = desk_ids.len().max(1);
    if files.is_empty() {
        return desk_ids
            .iter()
            .enumerate()
            .map(|(i, desk_id)| {
                let idx = i + 1;
                let cmd = if command.contains("{{shard}}") || command.contains("{{total}}") {
                    command
                        .replace("{{shard}}", &idx.to_string())
                        .replace("{{total}}", &total.to_string())
                } else {
                    format!("{command} --shard={idx}/{total}")
                };
                ShardAssignment {
                    desk_id: desk_id.clone(),
                    shard_index: idx,
                    total_shards: total,
                    command: cmd,
                    estimated_ms: 0,
                    files: Vec::new(),
                }
            })
            .collect();
    }

    // Longest-processing-time (LPT) greedy bin packing using historical durations
    let mut weighted: Vec<(String, u64)> = files
        .iter()
        .map(|f| {
            let dur = hist
                .get(f)
                .map(|h| h.last_duration_ms.max(100))
                .unwrap_or(1000);
            (f.clone(), dur)
        })
        .collect();
    weighted.sort_by_key(|a| std::cmp::Reverse(a.1));

    let mut bins: Vec<(u64, Vec<String>)> = vec![(0, Vec::new()); total];
    for (file, dur) in weighted {
        if let Some((best_idx, _)) = bins.iter().enumerate().min_by_key(|(_, b)| b.0) {
            bins[best_idx].0 += dur;
            bins[best_idx].1.push(file);
        }
    }

    desk_ids
        .iter()
        .enumerate()
        .map(|(i, desk_id)| {
            let (est, assigned) = bins.get(i).cloned().unwrap_or((0, Vec::new()));
            let joined = assigned.join(" ");
            let cmd = if assigned.is_empty() {
                command.to_string()
            } else if command.contains("{{files}}") {
                command.replace("{{files}}", &joined)
            } else {
                format!("{command} {joined}")
            };
            ShardAssignment {
                desk_id: desk_id.clone(),
                shard_index: i + 1,
                total_shards: total,
                command: cmd,
                estimated_ms: est,
                files: assigned,
            }
        })
        .collect()
}

fn classify_failure(entry: &TestHistoryEntry, os: &str) -> String {
    if entry.passes > 0 && entry.fails > 0 {
        "flaky".to_string()
    } else if !os.is_empty() && entry.failed_oses.iter().any(|o| o != os) {
        "new_regression".to_string()
    } else if !os.is_empty() && entry.failed_oses.len() == 1 && entry.failed_oses[0] == os {
        "os_specific".to_string()
    } else {
        "new_regression".to_string()
    }
}

fn collect_pw_suites(
    suites: &[serde_json::Value],
    prefix: &str,
    os: &str,
    hist: &mut BTreeMap<String, TestHistoryEntry>,
    summary: &mut ParsedReportSummary,
) {
    for s in suites {
        let title = s.get("title").and_then(|v| v.as_str()).unwrap_or("");
        let next_prefix = if prefix.is_empty() {
            title.to_string()
        } else if title.is_empty() {
            prefix.to_string()
        } else {
            format!("{prefix} > {title}")
        };
        if let Some(specs) = s.get("specs").and_then(|v| v.as_array()) {
            for sp in specs {
                let sp_title = sp.get("title").and_then(|v| v.as_str()).unwrap_or("spec");
                let full_name = if next_prefix.is_empty() {
                    sp_title.to_string()
                } else {
                    format!("{next_prefix} > {sp_title}")
                };
                if let Some(tests) = sp.get("tests").and_then(|v| v.as_array()) {
                    for t in tests {
                        summary.total += 1;
                        let status = t.get("status").and_then(|v| v.as_str()).unwrap_or("");
                        let results = t.get("results").and_then(|v| v.as_array());
                        let dur = results
                            .and_then(|r| r.last())
                            .and_then(|r| r.get("duration"))
                            .and_then(|d| d.as_u64())
                            .unwrap_or(0);
                        let err_msg = results
                            .and_then(|r| r.last())
                            .and_then(|r| r.get("error"))
                            .and_then(|e| e.get("message"))
                            .and_then(|m| m.as_str())
                            .unwrap_or("")
                            .to_string();

                        let entry = hist.entry(full_name.clone()).or_default();
                        entry.last_duration_ms = dur;

                        match status {
                            "expected" | "passed" => {
                                summary.passed += 1;
                                entry.passes += 1;
                            }
                            "flaky" => {
                                summary.flaky += 1;
                                entry.passes += 1;
                                entry.fails += 1;
                            }
                            "skipped" => {
                                summary.skipped += 1;
                            }
                            _ => {
                                summary.failed += 1;
                                entry.fails += 1;
                                if !os.is_empty() && !entry.failed_oses.iter().any(|o| o == os) {
                                    entry.failed_oses.push(os.to_string());
                                }
                                let tag = classify_failure(entry, os);
                                summary.failures.push(ParsedTestFailure {
                                    name: full_name.clone(),
                                    message: err_msg,
                                    duration_ms: dur,
                                    tag,
                                });
                            }
                        }
                    }
                }
            }
        }
        if let Some(children) = s.get("suites").and_then(|v| v.as_array()) {
            collect_pw_suites(children, &next_prefix, os, hist, summary);
        }
    }
}

pub fn parse_playwright_json(
    raw: &str,
    os: &str,
    hist: &mut BTreeMap<String, TestHistoryEntry>,
) -> Result<ParsedReportSummary, String> {
    let val: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid Playwright JSON: {e}"))?;
    let mut summary = ParsedReportSummary {
        passed: 0,
        failed: 0,
        flaky: 0,
        skipped: 0,
        total: 0,
        failures: Vec::new(),
    };
    if let Some(suites) = val.get("suites").and_then(|v| v.as_array()) {
        collect_pw_suites(suites, "", os, hist, &mut summary);
    }
    Ok(summary)
}

fn extract_attr(tag: &str, attr: &str) -> Option<String> {
    let needle = format!("{attr}=\"");
    let start = tag.find(&needle)? + needle.len();
    let rest = &tag[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

pub fn parse_junit_xml(
    raw: &str,
    os: &str,
    hist: &mut BTreeMap<String, TestHistoryEntry>,
) -> ParsedReportSummary {
    let mut summary = ParsedReportSummary {
        passed: 0,
        failed: 0,
        flaky: 0,
        skipped: 0,
        total: 0,
        failures: Vec::new(),
    };
    let mut cursor = raw;
    while let Some(idx) = cursor.find("<testcase") {
        let rest = &cursor[idx..];
        let Some(tag_end) = rest.find('>') else {
            break;
        };
        let open_tag = &rest[..=tag_end];
        let name = extract_attr(open_tag, "name").unwrap_or_else(|| "testcase".to_string());
        let dur_ms = extract_attr(open_tag, "time")
            .and_then(|t| t.parse::<f64>().ok())
            .map(|s| (s * 1000.0) as u64)
            .unwrap_or(0);

        let body = if open_tag.ends_with("/>") {
            ""
        } else if let Some(close_idx) = rest.find("</testcase>") {
            &rest[tag_end + 1..close_idx]
        } else {
            ""
        };

        summary.total += 1;
        let entry = hist.entry(name.clone()).or_default();
        entry.last_duration_ms = dur_ms;

        if body.contains("<failure") || body.contains("<error") {
            summary.failed += 1;
            entry.fails += 1;
            if !os.is_empty() && !entry.failed_oses.iter().any(|o| o == os) {
                entry.failed_oses.push(os.to_string());
            }
            let msg = extract_attr(body, "message").unwrap_or_else(|| "Test failed".to_string());
            let tag = classify_failure(entry, os);
            summary.failures.push(ParsedTestFailure {
                name,
                message: msg,
                duration_ms: dur_ms,
                tag,
            });
        } else if body.contains("<skipped") {
            summary.skipped += 1;
        } else {
            summary.passed += 1;
            entry.passes += 1;
        }

        cursor = &rest[tag_end + 1..];
    }
    summary
}

fn classify_artifact_kind(path: &StdPath) -> String {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" => "screenshot".to_string(),
        "zip" => "trace".to_string(),
        "json" | "xml" => "report".to_string(),
        "exe" | "msi" | "dmg" | "appimage" | "deb" => "binary".to_string(),
        _ => "file".to_string(),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn gather_files_under(base_canon: &StdPath, dir: &StdPath, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 4 || out.len() >= 100 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            gather_files_under(base_canon, &p, depth + 1, out);
        } else if p.is_file() {
            if let Ok(cp) = fs::canonicalize(&p) {
                if cp.starts_with(base_canon) {
                    out.push(cp);
                }
            }
        }
    }
}

pub fn collect_artifacts_sync(
    run_id: &str,
    desk_id: &str,
    cwd: &str,
    requested_paths: &[String],
) -> Result<Vec<ArtifactEntry>, String> {
    let base = StdPath::new(cwd.trim());
    let base_canon =
        fs::canonicalize(base).map_err(|_| "Working directory not found".to_string())?;
    let safe_run = sanitize_segment(run_id);
    let safe_desk = sanitize_segment(desk_id);
    let dest_root = fleet_storage_root().join(&safe_run).join(&safe_desk);
    fs::create_dir_all(&dest_root).map_err(|e| format!("Storage dir error: {e}"))?;

    let defaults = [
        "playwright-report/results.json".to_string(),
        "test-results".to_string(),
    ];
    let candidates = if requested_paths.is_empty() {
        &defaults[..]
    } else {
        requested_paths
    };

    let mut files_to_pull = Vec::new();
    for rel in candidates {
        let rel_path = StdPath::new(rel.trim());
        if rel_path.is_absolute()
            || rel_path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(format!("Path traversal blocked: {rel}"));
        }
        let joined = base_canon.join(rel_path);
        if joined.is_file() {
            let canon = fs::canonicalize(&joined).map_err(|e| e.to_string())?;
            if !canon.starts_with(&base_canon) {
                return Err(format!("Path escapes workspace: {rel}"));
            }
            files_to_pull.push(canon);
        } else if joined.is_dir() {
            gather_files_under(&base_canon, &joined, 0, &mut files_to_pull);
        }
    }

    let mut total_bytes: u64 = 0;
    let mut collected = Vec::new();
    for src in files_to_pull {
        let Ok(rel) = src.strip_prefix(&base_canon) else {
            continue;
        };
        let bytes = fs::read(&src).map_err(|e| format!("Read artifact error: {e}"))?;
        let size = bytes.len() as u64;
        if total_bytes + size > MAX_ARTIFACT_BYTES_PER_DESK {
            break;
        }
        total_bytes += size;
        let digest = sha256_hex(&bytes);
        let dest_path = dest_root.join(rel);
        if let Some(parent) = dest_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(&dest_path, &bytes).map_err(|e| format!("Write artifact error: {e}"))?;
        collected.push(ArtifactEntry {
            run_id: safe_run.clone(),
            desk_id: safe_desk.clone(),
            rel_path: rel.to_string_lossy().replace('\\', "/"),
            kind: classify_artifact_kind(rel),
            size_bytes: size,
            sha256: digest,
        });
    }

    Ok(collected)
}

pub async fn plan_shards_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<ShardPlanRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let hist = load_test_history();
    let files = req.files.unwrap_or_default();
    let shards = plan_shards(&req.command, &req.desk_ids, &files, &hist);
    Json(json!({ "ok": true, "shards": shards })).into_response()
}

pub async fn parse_report_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<ParseReportRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let mut hist = load_test_history();
    let os = req.os.as_deref().unwrap_or("").trim();
    let summary = match req.format.trim().to_lowercase().as_str() {
        "playwright" => match parse_playwright_json(&req.raw, os, &mut hist) {
            Ok(s) => s,
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "ok": false, "error": e })),
                )
                    .into_response()
            }
        },
        _ => parse_junit_xml(&req.raw, os, &mut hist),
    };
    save_test_history(&hist);
    Json(json!({ "ok": true, "summary": summary })).into_response()
}

pub async fn collect_artifacts_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<CollectArtifactsRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let paths = req.paths.unwrap_or_default();
    match tokio::task::spawn_blocking(move || {
        collect_artifacts_sync(&req.run_id, &req.desk_id, &req.cwd, &paths)
    })
    .await
    {
        Ok(Ok(files)) => Json(json!({ "ok": true, "files": files })).into_response(),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": "Artifact task failed" })),
        )
            .into_response(),
    }
}

pub async fn list_artifacts_handler(
    headers: HeaderMap,
    Query(query): Query<ArtifactListQuery>,
) -> Response {
    let tq = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&tq)) {
        return desk::unauthorized_response();
    }
    let root = fleet_storage_root();
    let run_filter = query.run_id.as_deref().map(sanitize_segment);
    let mut items = Vec::new();
    if let Some(run_id) = run_filter {
        let run_dir = root.join(&run_id);
        if let Ok(desks) = fs::read_dir(&run_dir) {
            for d in desks.flatten() {
                if !d.path().is_dir() {
                    continue;
                }
                let desk_id = d.file_name().to_string_lossy().to_string();
                if let Ok(canon_d) = fs::canonicalize(d.path()) {
                    let mut files = Vec::new();
                    gather_files_under(&canon_d, &canon_d, 0, &mut files);
                    for f in files {
                        if let Ok(rel) = f.strip_prefix(&canon_d) {
                            let bytes = fs::read(&f).unwrap_or_default();
                            items.push(ArtifactEntry {
                                run_id: run_id.clone(),
                                desk_id: desk_id.clone(),
                                rel_path: rel.to_string_lossy().replace('\\', "/"),
                                kind: classify_artifact_kind(rel),
                                size_bytes: bytes.len() as u64,
                                sha256: sha256_hex(&bytes),
                            });
                        }
                    }
                }
            }
        }
    }
    Json(json!({ "ok": true, "files": items })).into_response()
}

pub async fn download_artifact_handler(
    headers: HeaderMap,
    Query(query): Query<ArtifactDownloadQuery>,
) -> Response {
    let tq = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&tq)) {
        return desk::unauthorized_response();
    }
    let rel = StdPath::new(query.path.trim());
    if rel.is_absolute()
        || rel
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Invalid artifact path" })),
        )
            .into_response();
    }
    let base = fleet_storage_root()
        .join(sanitize_segment(&query.run_id))
        .join(sanitize_segment(&query.desk_id));
    let Ok(base_canon) = fs::canonicalize(&base) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(target_canon) = fs::canonicalize(base_canon.join(rel)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !target_canon.starts_with(&base_canon) || !target_canon.is_file() {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(bytes) = fs::read(&target_canon) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let mime = mime_guess::from_path(&target_canon)
        .first_or_octet_stream()
        .to_string();
    Response::builder()
        .status(StatusCode::OK)
        .header(axum::http::header::CONTENT_TYPE, mime)
        .body(axum::body::Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

// ---------------------------------------------------------------------------
// v0.7.9: Load/GPU Benchmark Aggregation, Retention Pruning & Circuit Breaker
// ---------------------------------------------------------------------------

const CIRCUIT_FAIL_THRESHOLD: u32 = 3;
const CIRCUIT_COOLDOWN_MS: u64 = 5 * 60 * 1000;

#[derive(Clone, Debug, Default, Serialize)]
pub struct CircuitEntry {
    pub desk_id: String,
    pub consecutive_failures: u32,
    pub open_until_ms: u64,
    pub is_open: bool,
}

static CIRCUIT_STATE: LazyLock<Mutex<HashMap<String, (u32, u64)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn record_desk_outcome(desk_id: &str, ok: bool) {
    let mut map = CIRCUIT_STATE.lock().unwrap_or_else(|e| e.into_inner());
    if ok {
        map.insert(desk_id.to_string(), (0, 0));
    } else {
        let (fails, _) = map.get(desk_id).copied().unwrap_or((0, 0));
        let next = fails + 1;
        let open_until = if next >= CIRCUIT_FAIL_THRESHOLD {
            now_ms() + CIRCUIT_COOLDOWN_MS
        } else {
            0
        };
        map.insert(desk_id.to_string(), (next, open_until));
    }
}

#[derive(Debug, Deserialize)]
pub struct MetricSampleInput {
    pub desk_id: String,
    pub output_tail: String,
}

#[derive(Debug, Deserialize)]
pub struct AggregateMetricsRequest {
    pub samples: Vec<MetricSampleInput>,
}

#[derive(Clone, Debug, Serialize)]
pub struct DeskMetricSummary {
    pub desk_id: String,
    pub rps: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub error_rate: f64,
    pub tok_s: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct AggregateMetricsSummary {
    pub total_desks: usize,
    pub total_rps: f64,
    pub avg_p95_ms: f64,
    pub max_p99_ms: f64,
    pub avg_error_rate: f64,
    pub total_tok_s: f64,
    pub per_desk: Vec<DeskMetricSummary>,
}

fn parse_first_f64_after(text: &str, needles: &[&str]) -> Option<f64> {
    let lower = text.to_lowercase();
    for needle in needles {
        if let Some(pos) = lower.find(&needle.to_lowercase()) {
            let after = &text[pos + needle.len()..];
            let num_str: String = after
                .chars()
                .skip_while(|c| !c.is_ascii_digit() && *c != '.')
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if let Ok(v) = num_str.parse::<f64>() {
                return Some(v);
            }
        }
    }
    None
}

pub fn aggregate_metrics(samples: &[MetricSampleInput]) -> AggregateMetricsSummary {
    let mut per_desk = Vec::new();
    let mut total_rps = 0.0;
    let mut sum_p95 = 0.0;
    let mut p95_count = 0usize;
    let mut max_p99 = 0.0f64;
    let mut sum_err = 0.0;
    let mut err_count = 0usize;
    let mut total_tok_s = 0.0;

    for s in samples {
        let rps = parse_first_f64_after(&s.output_tail, &["requests/sec:", "rps:", "rps="])
            .unwrap_or(0.0);
        let p95 = parse_first_f64_after(&s.output_tail, &["p(95)=", "p95=", "p95:"]).unwrap_or(0.0);
        let p99 = parse_first_f64_after(&s.output_tail, &["p(99)=", "p99=", "p99:"]).unwrap_or(p95);
        let err = parse_first_f64_after(&s.output_tail, &["http_req_failed", "error_rate:"])
            .unwrap_or(0.0);
        let tok_s = parse_first_f64_after(&s.output_tail, &["tok/s:", "tokens/s:", "eval rate:"])
            .unwrap_or(0.0);

        total_rps += rps;
        if p95 > 0.0 {
            sum_p95 += p95;
            p95_count += 1;
        }
        if p99 > max_p99 {
            max_p99 = p99;
        }
        if err > 0.0 {
            sum_err += err;
            err_count += 1;
        }
        total_tok_s += tok_s;

        per_desk.push(DeskMetricSummary {
            desk_id: s.desk_id.clone(),
            rps,
            p95_ms: p95,
            p99_ms: p99,
            error_rate: err,
            tok_s,
        });
    }

    AggregateMetricsSummary {
        total_desks: samples.len(),
        total_rps,
        avg_p95_ms: if p95_count > 0 {
            sum_p95 / p95_count as f64
        } else {
            0.0
        },
        max_p99_ms: max_p99,
        avg_error_rate: if err_count > 0 {
            sum_err / err_count as f64
        } else {
            0.0
        },
        total_tok_s,
        per_desk,
    }
}

#[derive(Debug, Deserialize)]
pub struct RetentionPruneRequest {
    pub max_runs: Option<usize>,
    pub max_age_days: Option<u64>,
}

fn dir_size_bytes(dir: &StdPath) -> u64 {
    let Ok(rd) = fs::read_dir(dir) else {
        return 0;
    };
    let mut sum = 0u64;
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            sum += dir_size_bytes(&p);
        } else if let Ok(m) = p.metadata() {
            sum += m.len();
        }
    }
    sum
}

pub fn prune_retention_sync(max_runs: usize, max_age_days: u64) -> serde_json::Value {
    let _g = RUNS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut runs = load_runs();
    let before = runs.len();
    let cutoff_ms = now_ms().saturating_sub(max_age_days * 24 * 60 * 60 * 1000);
    runs.retain(|r| r.created_at_ms >= cutoff_ms);
    if runs.len() > max_runs {
        runs.truncate(max_runs);
    }
    let pruned_runs = before.saturating_sub(runs.len());
    save_runs(&runs);

    let keep_ids: std::collections::HashSet<String> =
        runs.iter().map(|r| sanitize_segment(&r.id)).collect();
    let mut pruned_dirs = 0usize;
    let mut freed_bytes = 0u64;
    let root = fleet_storage_root();
    if let Ok(rd) = fs::read_dir(&root) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                let name = e.file_name().to_string_lossy().to_string();
                if !keep_ids.contains(&name) {
                    freed_bytes += dir_size_bytes(&p);
                    if fs::remove_dir_all(&p).is_ok() {
                        pruned_dirs += 1;
                    }
                }
            }
        }
    }

    json!({
        "ok": true,
        "pruned_runs": pruned_runs,
        "pruned_dirs": pruned_dirs,
        "freed_bytes": freed_bytes,
        "remaining_runs": runs.len()
    })
}

pub async fn aggregate_metrics_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<AggregateMetricsRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let summary = aggregate_metrics(&req.samples);
    Json(json!({ "ok": true, "summary": summary })).into_response()
}

pub async fn prune_retention_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<RetentionPruneRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let max_runs = req.max_runs.unwrap_or(MAX_RUNS).clamp(1, 500);
    let max_age_days = req.max_age_days.unwrap_or(7).clamp(1, 365);
    let res = tokio::task::spawn_blocking(move || prune_retention_sync(max_runs, max_age_days))
        .await
        .unwrap_or_else(|_| json!({ "ok": false, "error": "Prune failed" }));
    Json(res).into_response()
}

pub async fn circuit_status_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let now = now_ms();
    let map = CIRCUIT_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let items: Vec<CircuitEntry> = map
        .iter()
        .map(|(desk_id, (fails, open_until))| CircuitEntry {
            desk_id: desk_id.clone(),
            consecutive_failures: *fails,
            open_until_ms: *open_until,
            is_open: *open_until > now,
        })
        .collect();
    Json(json!({ "ok": true, "circuits": items })).into_response()
}

#[derive(Debug, Deserialize)]
pub struct CircuitResetRequest {
    pub desk_id: Option<String>,
}

pub async fn circuit_reset_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<CircuitResetRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let mut map = CIRCUIT_STATE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(id) = req
        .desk_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        map.remove(id);
    } else {
        map.clear();
    }
    Json(json!({ "ok": true })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_with_env_values_redacts_secrets_and_vault_tokens() {
        let masked = mask_with_env_values(
            "token=sk-proj-abc12345678901234567 custom=my_secret_value_99",
            &["my_secret_value_99".to_string()],
        );
        assert!(!masked.contains("sk-proj-abc12345678901234567"));
        assert!(!masked.contains("my_secret_value_99"));
        assert!(masked.contains("***REDACTED***"));
    }

    #[test]
    fn bounded_ring_keeps_tail_within_limit() {
        let mut buf = String::new();
        append_bounded_tail(&mut buf, &"a".repeat(200), 100);
        append_bounded_tail(&mut buf, "TAIL", 100);
        assert_eq!(buf.len(), 100);
        assert!(buf.ends_with("TAIL"));
    }

    #[test]
    fn probe_environment_detects_cwd_and_git() {
        let res = probe_environment(".");
        assert_eq!(res["ok"], true);
        assert_eq!(res["cwd_exists"], true);
        assert!(res["tools"].is_object());
    }

    #[test]
    fn exec_job_runs_setup_run_and_guaranteed_teardown_on_failure() {
        let tmp = std::env::temp_dir().join(format!("niocm_fleet_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let marker = tmp.join("teardown_ran.txt");

        let state = FleetJobState {
            job_id: "test-job-1".to_string(),
            status: "running".to_string(),
            exit_code: None,
            duration_ms: 0,
            effective_cwd: tmp.to_string_lossy().to_string(),
            output_tail: String::new(),
        };
        let job = Arc::new(LiveJob {
            state: Arc::new(Mutex::new(state)),
            aborted: Arc::new(AtomicBool::new(false)),
            pid: Arc::new(Mutex::new(None)),
        });

        let teardown = "echo done > teardown_ran.txt".to_string();

        execute_job_blocking(
            FleetExecRequest {
                job_id: Some("test-job-1".to_string()),
                cwd: Some(tmp.to_string_lossy().to_string()),
                command: "exit 2".to_string(),
                setup_cmd: Some("echo setup-ok".to_string()),
                teardown_cmd: Some(teardown),
                use_worktree: Some(false),
                warm_runner: Some(false),
                timeout_secs: Some(30),
                vault_project: None,
                env: None,
            },
            job.clone(),
        );

        let st = job.state.lock().unwrap();
        assert_eq!(st.status, "failed");
        assert_eq!(st.exit_code, Some(2));
        assert!(st.output_tail.contains("setup-ok"));
        assert!(
            marker.exists(),
            "teardown_cmd must run even when run_cmd fails"
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn plan_shards_balances_slow_tests_across_desks() {
        let mut hist = BTreeMap::new();
        hist.insert(
            "slow.spec.ts".to_string(),
            TestHistoryEntry {
                passes: 1,
                fails: 0,
                last_duration_ms: 9000,
                failed_oses: vec![],
            },
        );
        hist.insert(
            "med1.spec.ts".to_string(),
            TestHistoryEntry {
                passes: 1,
                fails: 0,
                last_duration_ms: 4000,
                failed_oses: vec![],
            },
        );
        hist.insert(
            "med2.spec.ts".to_string(),
            TestHistoryEntry {
                passes: 1,
                fails: 0,
                last_duration_ms: 4000,
                failed_oses: vec![],
            },
        );
        let shards = plan_shards(
            "npx playwright test",
            &["local".to_string(), "mac".to_string()],
            &[
                "slow.spec.ts".to_string(),
                "med1.spec.ts".to_string(),
                "med2.spec.ts".to_string(),
            ],
            &hist,
        );
        assert_eq!(shards.len(), 2);
        assert_eq!(shards[0].estimated_ms, 9000);
        assert_eq!(shards[1].estimated_ms, 8000);
    }

    #[test]
    fn parse_playwright_json_extracts_exact_counts_and_failures() {
        let raw = r#"{
          "suites": [{
            "title": "auth.spec.ts",
            "specs": [
              { "title": "logs in", "tests": [{ "status": "expected", "results": [{ "duration": 120 }] }] },
              { "title": "flaky flow", "tests": [{ "status": "flaky", "results": [{ "duration": 300 }] }] },
              { "title": "broken on mac", "tests": [{ "status": "unexpected", "results": [{ "duration": 500, "error": { "message": "Timeout waiting" } }] }] }
            ]
          }]
        }"#;
        let mut hist = BTreeMap::new();
        let summary = parse_playwright_json(raw, "macos", &mut hist);
        let s = summary.unwrap();
        assert_eq!(s.passed, 1);
        assert_eq!(s.flaky, 1);
        assert_eq!(s.failed, 1);
        assert_eq!(s.failures[0].tag, "os_specific");
        assert!(s.failures[0].message.contains("Timeout"));
    }

    #[test]
    fn parse_junit_xml_extracts_counts_and_failures() {
        let raw = r#"<testsuite>
            <testcase name="ok_test" time="0.25"/>
            <testcase name="bad_test" time="1.5"><failure message="Assertion failed"/></testcase>
        </testsuite>"#;
        let mut hist = BTreeMap::new();
        let s = parse_junit_xml(raw, "linux", &mut hist);
        assert_eq!(s.passed, 1);
        assert_eq!(s.failed, 1);
        assert_eq!(s.failures[0].name, "bad_test");
    }

    #[test]
    fn collect_artifacts_computes_sha256_and_blocks_traversal() {
        let tmp = std::env::temp_dir().join(format!("niocm_art_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("test-results")).unwrap();
        fs::write(tmp.join("test-results/shot.png"), b"fake-png-bytes").unwrap();

        let err = collect_artifacts_sync(
            "run1",
            "local",
            tmp.to_string_lossy().as_ref(),
            &["../secret.txt".to_string()],
        );
        assert!(err.is_err());

        let files = collect_artifacts_sync(
            "run1",
            "local",
            tmp.to_string_lossy().as_ref(),
            &["test-results".to_string()],
        )
        .unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].kind, "screenshot");
        assert_eq!(files[0].sha256.len(), 64);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn aggregate_metrics_parses_k6_and_tok_s() {
        let samples = vec![
            MetricSampleInput {
                desk_id: "win".to_string(),
                output_tail: "requests/sec: 120.5\np(95)=42.0ms\np(99)=85.0ms\ntok/s: 45.2"
                    .to_string(),
            },
            MetricSampleInput {
                desk_id: "mac".to_string(),
                output_tail: "requests/sec: 80.0\np(95)=58.0ms\np(99)=110.0ms\ntok/s: 64.8"
                    .to_string(),
            },
        ];
        let agg = aggregate_metrics(&samples);
        assert_eq!(agg.total_desks, 2);
        assert!((agg.total_rps - 200.5).abs() < 0.01);
        assert!((agg.avg_p95_ms - 50.0).abs() < 0.01);
        assert!((agg.max_p99_ms - 110.0).abs() < 0.01);
        assert!((agg.total_tok_s - 110.0).abs() < 0.01);
    }

    #[test]
    fn circuit_breaker_opens_after_threshold_and_resets_on_success() {
        record_desk_outcome("cb-test-desk", false);
        record_desk_outcome("cb-test-desk", false);
        record_desk_outcome("cb-test-desk", false);
        {
            let map = CIRCUIT_STATE.lock().unwrap();
            let (fails, open_until) = map.get("cb-test-desk").copied().unwrap();
            assert_eq!(fails, 3);
            assert!(open_until > now_ms());
        }
        record_desk_outcome("cb-test-desk", true);
        {
            let map = CIRCUIT_STATE.lock().unwrap();
            let (fails, open_until) = map.get("cb-test-desk").copied().unwrap();
            assert_eq!(fails, 0);
            assert_eq!(open_until, 0);
        }
    }
}
