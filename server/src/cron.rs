use crate::{alerts, desk, memory, vault};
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
    process::Stdio,
    sync::{LazyLock, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::process::Command;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CronJob {
    pub id: String,
    pub name: String,
    pub command: String,
    pub cwd: String,
    pub interval_minutes: u64,
    pub enabled: bool,
    #[serde(default)]
    pub save_to_memory: bool,
    #[serde(default)]
    pub notify_on_error: bool,
    #[serde(default)]
    pub notify_on_success: bool,
    #[serde(default)]
    pub last_run_ms: u128,
    #[serde(default)]
    pub last_status: String,
    #[serde(default)]
    pub last_output: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateCronRequest {
    pub name: String,
    pub command: String,
    pub cwd: Option<String>,
    pub interval_minutes: u64,
    #[serde(default)]
    pub save_to_memory: bool,
    #[serde(default)]
    pub notify_on_error: bool,
    #[serde(default)]
    pub notify_on_success: bool,
}

static CRON_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn cron_path() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".nio")
        .join("niodb")
        .join("cron_jobs.json")
}

pub fn load_jobs() -> Vec<CronJob> {
    let _g = CRON_LOCK.lock().ok();
    let Ok(raw) = fs::read_to_string(cron_path()) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<CronJob>>(&raw).unwrap_or_default()
}

fn save_jobs(jobs: &[CronJob]) {
    let _g = CRON_LOCK.lock().ok();
    let path = cron_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(jobs) {
        let _ = fs::write(path, bytes);
    }
}

pub async fn run_oneshot_command(
    command: &str,
    cwd: &str,
    timeout_secs: u64,
) -> Result<(bool, i32, String, u128), String> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return Err("Command cannot be empty".to_string());
    }
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd.exe");
        c.args(["/C", trimmed]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", trimmed]);
        c
    };
    let expanded_cwd = if cwd.trim().starts_with('~') {
        std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .map(|h| cwd.trim().replacen('~', &h, 1))
            .unwrap_or_else(|_| cwd.trim().to_string())
    } else {
        cwd.trim().to_string()
    };
    if !expanded_cwd.is_empty() && PathBuf::from(&expanded_cwd).is_dir() {
        cmd.current_dir(&expanded_cwd);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let started = now_ms();
    let clamped_timeout = timeout_secs.clamp(5, 600);
    let (ok, exit_code, raw_out) =
        match tokio::time::timeout(Duration::from_secs(clamped_timeout), cmd.output()).await {
            Ok(Ok(out)) => {
                let combined = format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                (
                    out.status.success(),
                    out.status.code().unwrap_or(-1),
                    combined,
                )
            }
            Ok(Err(e)) => (false, -1, format!("Spawn error: {e}")),
            Err(_) => (
                false,
                -1,
                format!("Command timed out after {clamped_timeout}s"),
            ),
        };
    let duration_ms = now_ms().saturating_sub(started);
    let masked = vault::mask_secrets(raw_out.trim());
    let truncated: String = masked.chars().take(4000).collect();
    Ok((ok, exit_code, truncated, duration_ms))
}

pub fn should_notify_cron(job: &CronJob, status: &str) -> bool {
    if status == "ok" {
        job.notify_on_success
    } else {
        job.notify_on_error
    }
}

async fn execute_job(mut job: CronJob) -> CronJob {
    let cwd = job.cwd.trim();
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd.exe");
        c.args(["/C", &job.command]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", &job.command]);
        c
    };
    if !cwd.is_empty() && cwd != "~" && PathBuf::from(cwd).is_dir() {
        cmd.current_dir(cwd);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let started = now_ms();
    let (status_str, raw_out) =
        match tokio::time::timeout(Duration::from_secs(120), cmd.output()).await {
            Ok(Ok(out)) => {
                let combined = format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                let s = if out.status.success() { "ok" } else { "error" };
                (s.to_string(), combined)
            }
            Ok(Err(e)) => ("error".to_string(), format!("Spawn error: {e}")),
            Err(_) => (
                "timeout".to_string(),
                "Job timed out after 120s".to_string(),
            ),
        };

    let masked = vault::mask_secrets(raw_out.trim());
    let truncated: String = masked.chars().take(1000).collect();
    job.last_run_ms = started;
    job.last_status = status_str.clone();
    job.last_output = truncated.clone();

    if job.save_to_memory {
        let _ = memory::save_memory(memory::SaveMemoryInput {
            memory_id: None,
            desk_id: None,
            desk_name: None,
            repo: None,
            cwd: Some(job.cwd.clone()),
            summary: format!("Scheduled job '{}' ({status_str}): {truncated}", job.name),
            decisions: Vec::new(),
            commands: vec![job.command.clone()],
            tags: vec!["cron".to_string()],
            force: true,
        });
    }

    if should_notify_cron(&job, &status_str) {
        let cfg = alerts::load_alert_config();
        if cfg.webhook_enabled && !cfg.webhook_url.trim().is_empty() {
            let event = if status_str == "ok" {
                "cron_ok"
            } else {
                "cron_error"
            };
            let title = format!("Scheduled Job '{}' ({status_str})", job.name);
            let msg: String = if truncated.is_empty() {
                format!("Command: {}", job.command)
            } else {
                truncated.chars().take(280).collect()
            };
            let _ = alerts::send_webhook(
                &cfg.webhook_url,
                &cfg.webhook_format,
                event,
                &title,
                &msg,
                "cron",
                "local",
            )
            .await;
        }
    }
    job
}

pub fn start_cron_scheduler() {
    tokio::spawn(async {
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            let jobs = load_jobs();
            let now = now_ms();
            let mut changed = false;
            let mut updated = Vec::with_capacity(jobs.len());

            for job in jobs {
                let due = job.enabled
                    && job.interval_minutes > 0
                    && now.saturating_sub(job.last_run_ms)
                        >= (job.interval_minutes as u128) * 60_000;
                if due {
                    let ran = execute_job(job).await;
                    updated.push(ran);
                    changed = true;
                } else {
                    updated.push(job);
                }
            }

            if changed {
                save_jobs(&updated);
            }
        }
    });
}

pub async fn list_cron_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    Json(json!({ "ok": true, "jobs": load_jobs() })).into_response()
}

pub async fn create_cron_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<CreateCronRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    if req.name.trim().is_empty() || req.command.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Name and command are required" })),
        )
            .into_response();
    }
    let now = now_ms();
    let job = CronJob {
        id: format!("job_{now}"),
        name: req.name.trim().to_string(),
        command: req.command.trim().to_string(),
        cwd: req
            .cwd
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "~".to_string()),
        interval_minutes: req.interval_minutes.clamp(1, 10_080),
        enabled: true,
        save_to_memory: req.save_to_memory,
        notify_on_error: req.notify_on_error,
        notify_on_success: req.notify_on_success,
        last_run_ms: 0,
        last_status: "pending".to_string(),
        last_output: String::new(),
    };
    let mut jobs = load_jobs();
    jobs.push(job.clone());
    save_jobs(&jobs);
    Json(json!({ "ok": true, "job": job })).into_response()
}

pub async fn run_cron_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Path(id): Path<String>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let mut jobs = load_jobs();
    let Some(pos) = jobs.iter().position(|j| j.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "Job not found" })),
        )
            .into_response();
    };
    let ran = execute_job(jobs[pos].clone()).await;
    jobs[pos] = ran.clone();
    save_jobs(&jobs);
    Json(json!({ "ok": true, "job": ran })).into_response()
}

pub async fn toggle_cron_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Path(id): Path<String>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let mut jobs = load_jobs();
    let Some(job) = jobs.iter_mut().find(|j| j.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "Job not found" })),
        )
            .into_response();
    };
    job.enabled = !job.enabled;
    let cloned = job.clone();
    save_jobs(&jobs);
    Json(json!({ "ok": true, "job": cloned })).into_response()
}

pub async fn delete_cron_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Path(id): Path<String>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let mut jobs = load_jobs();
    let before = jobs.len();
    jobs.retain(|j| j.id != id);
    save_jobs(&jobs);
    Json(json!({ "ok": jobs.len() < before, "id": id })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cron_job_deserializes_with_defaults() {
        let raw = r#"{
            "id": "job_1",
            "name": "Check",
            "command": "echo ok",
            "cwd": "~",
            "interval_minutes": 5,
            "enabled": true
        }"#;
        let job: CronJob = serde_json::from_str(raw).expect("valid CronJob JSON");
        assert!(!job.save_to_memory);
        assert_eq!(job.last_run_ms, 0);
        assert_eq!(job.last_status, "");
        assert_eq!(job.last_output, "");
    }

    #[tokio::test]
    async fn execute_job_captures_success_and_error_status() {
        let ok_job = CronJob {
            id: "job_ok".to_string(),
            name: "Echo".to_string(),
            command: "echo hello_cron".to_string(),
            cwd: std::env::temp_dir().to_string_lossy().to_string(),
            interval_minutes: 1,
            enabled: true,
            save_to_memory: false,
            notify_on_error: false,
            notify_on_success: false,
            last_run_ms: 0,
            last_status: String::new(),
            last_output: String::new(),
        };
        let ran_ok = execute_job(ok_job).await;
        assert_eq!(ran_ok.last_status, "ok");
        assert_eq!(ran_ok.last_output, "hello_cron");
        assert!(ran_ok.last_run_ms > 0);

        let err_cmd = if cfg!(windows) { "exit /b 1" } else { "exit 1" };
        let err_job = CronJob {
            id: "job_err".to_string(),
            name: "Fail".to_string(),
            command: err_cmd.to_string(),
            cwd: std::env::temp_dir().to_string_lossy().to_string(),
            interval_minutes: 1,
            enabled: true,
            save_to_memory: false,
            notify_on_error: false,
            notify_on_success: false,
            last_run_ms: 0,
            last_status: String::new(),
            last_output: String::new(),
        };
        let ran_err = execute_job(err_job).await;
        assert_eq!(ran_err.last_status, "error");
    }

    #[test]
    fn cron_job_notify_policy_matches_status() {
        let mut job = CronJob {
            id: "j1".to_string(),
            name: "Check".to_string(),
            command: "echo ok".to_string(),
            cwd: "~".to_string(),
            interval_minutes: 5,
            enabled: true,
            save_to_memory: false,
            notify_on_error: true,
            notify_on_success: false,
            last_run_ms: 0,
            last_status: String::new(),
            last_output: String::new(),
        };
        assert!(!should_notify_cron(&job, "ok"));
        assert!(should_notify_cron(&job, "error"));
        assert!(should_notify_cron(&job, "timeout"));

        job.notify_on_success = true;
        assert!(should_notify_cron(&job, "ok"));
    }

    #[tokio::test]
    async fn run_oneshot_command_captures_output_and_exit_code() {
        let tmp = std::env::temp_dir().to_string_lossy().to_string();
        let (ok, code, out, _) = run_oneshot_command("echo pipeline_ok", &tmp, 10)
            .await
            .expect("oneshot ok");
        assert!(ok);
        assert_eq!(code, 0);
        assert_eq!(out, "pipeline_ok");

        let err_cmd = if cfg!(windows) { "exit /b 2" } else { "exit 2" };
        let (ok2, code2, _, _) = run_oneshot_command(err_cmd, &tmp, 10)
            .await
            .expect("oneshot err");
        assert!(!ok2);
        assert_eq!(code2, 2);
    }
}
