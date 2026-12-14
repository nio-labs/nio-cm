use crate::desk;
use axum::{
    extract::Query,
    http::HeaderMap,
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    process::Stdio,
    sync::{LazyLock, Mutex},
};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AlertConfig {
    #[serde(default)]
    pub webhook_enabled: bool,
    #[serde(default = "default_webhook_format")]
    pub webhook_format: String,
    #[serde(default)]
    pub webhook_url: String,
}

fn default_webhook_format() -> String {
    "slack".to_string()
}

static ALERT_CONFIG_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

fn alert_config_path() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".nio")
        .join("niodb")
        .join("alert_config.json")
}

pub fn load_alert_config() -> AlertConfig {
    let _g = ALERT_CONFIG_LOCK.lock().ok();
    let Ok(raw) = fs::read_to_string(alert_config_path()) else {
        return AlertConfig::default();
    };
    serde_json::from_str::<AlertConfig>(&raw).unwrap_or_default()
}

pub fn save_alert_config(cfg: &AlertConfig) {
    let _g = ALERT_CONFIG_LOCK.lock().ok();
    let path = alert_config_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(cfg) {
        let _ = fs::write(path, bytes);
    }
}

pub async fn get_alert_config_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    Json(json!({ "ok": true, "config": load_alert_config() })).into_response()
}

pub async fn set_alert_config_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(cfg): Json<AlertConfig>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    save_alert_config(&cfg);
    Json(json!({ "ok": true, "config": cfg })).into_response()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebhookFormat {
    Slack,
    Discord,
    Generic,
}

impl WebhookFormat {
    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "slack" => Self::Slack,
            "discord" => Self::Discord,
            _ => Self::Generic,
        }
    }
}

pub fn validate_webhook_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Webhook URL is empty".to_string());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Webhook URL must not contain whitespace".to_string());
    }
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err("Webhook URL must start with https:// or http://".to_string());
    }
    Ok(trimmed.to_string())
}

pub fn build_webhook_payload(
    format: WebhookFormat,
    event: &str,
    title: &str,
    message: &str,
    pane: &str,
    desk: &str,
) -> Value {
    match format {
        WebhookFormat::Slack => json!({
            "text": format!("*[NioCM]* {title}\n{message} _(Desk: {desk} | Pane: {pane} | Event: {event})_")
        }),
        WebhookFormat::Discord => json!({
            "content": format!("**[NioCM]** {title}\n{message} *(Desk: {desk} | Pane: {pane} | Event: {event})*")
        }),
        WebhookFormat::Generic => json!({
            "source": "niocm",
            "event": event,
            "title": title,
            "message": message,
            "pane": pane,
            "desk": desk,
        }),
    }
}

pub async fn send_webhook(
    url: &str,
    format_str: &str,
    event: &str,
    title: &str,
    message: &str,
    pane: &str,
    desk: &str,
) -> Result<(), String> {
    let valid_url = validate_webhook_url(url)?;
    let format = WebhookFormat::from_str(format_str);
    let payload = build_webhook_payload(format, event, title, message, pane, desk);
    let body = serde_json::to_vec(&payload).map_err(|e| format!("JSON encode error: {e}"))?;

    let mut child = Command::new("curl")
        .args([
            "-sS",
            "--fail-with-body",
            "--max-time",
            "8",
            "-X",
            "POST",
            "-H",
            "Content-Type: application/json",
            "--data-binary",
            "@-",
            &valid_url,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to invoke curl for webhook: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(&body)
            .await
            .map_err(|e| format!("Failed to write webhook payload: {e}"))?;
    }

    let output = child
        .wait_with_output()
        .await
        .map_err(|e| format!("Webhook request error: {e}"))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let out = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if !err.is_empty() { err } else { out };
        return Err(if detail.is_empty() {
            format!("Webhook failed with status {}", output.status)
        } else {
            format!("Webhook failed: {detail}")
        });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_webhook_urls() {
        assert!(validate_webhook_url("https://hooks.slack.com/services/T/B/X").is_ok());
        assert!(validate_webhook_url("http://127.0.0.1:8080/hook").is_ok());
        assert!(validate_webhook_url("").is_err());
        assert!(validate_webhook_url("ftp://example.com/hook").is_err());
        assert!(validate_webhook_url("https://example.com/bad path").is_err());
    }

    #[test]
    fn builds_slack_discord_and_generic_payloads() {
        let slack = build_webhook_payload(
            WebhookFormat::Slack,
            "needs_input",
            "Agent waiting",
            "Approve tool call?",
            "Claude",
            "local",
        );
        assert!(slack["text"].as_str().unwrap().contains("*[NioCM]*"));

        let discord = build_webhook_payload(
            WebhookFormat::Discord,
            "error",
            "Build failed",
            "Exit code 1",
            "Shell",
            "vps",
        );
        assert!(discord["content"].as_str().unwrap().contains("**[NioCM]**"));

        let generic = build_webhook_payload(
            WebhookFormat::Generic,
            "done",
            "Finished",
            "All tests passed",
            "NioAI",
            "local",
        );
        assert_eq!(generic["source"], "niocm");
        assert_eq!(generic["event"], "done");
    }
}
