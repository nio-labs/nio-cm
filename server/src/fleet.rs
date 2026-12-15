use crate::{desk, vault};
use axum::{
    extract::{Path, Query},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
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
    Json(json!({ "ok": true, "run": clean_run })).into_response()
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
}
