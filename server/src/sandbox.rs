use crate::desk;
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
    net::TcpListener,
    path::Path as FsPath,
    process::Command,
    sync::{LazyLock, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::net::TcpStream;

const DEFAULT_SANDBOX_IMAGE: &str = "ghcr.io/nio-labs/nio-cm:latest";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SandboxInfo {
    pub id: String,
    pub name: String,
    pub container_name: String,
    pub image: String,
    pub port: u16,
    pub ws_url: String,
    pub token: String,
    pub mount_cwd: Option<String>,
    pub host_desk: String,
    pub created_at_ms: u128,
}

#[derive(Debug, Deserialize)]
pub struct CreateSandboxRequest {
    pub name: Option<String>,
    pub image: Option<String>,
    pub mount_cwd: Option<String>,
    #[serde(default)]
    pub read_only_mount: bool,
    pub memory_mb: Option<u32>,
    pub cpus: Option<f32>,
    #[serde(default)]
    pub expose_lan: bool,
}

static SANDBOXES: LazyLock<Mutex<HashMap<String, SandboxInfo>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn allocate_ephemeral_port() -> Result<u16, String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("Failed to allocate ephemeral port: {e}"))?;
    listener
        .local_addr()
        .map(|a| a.port())
        .map_err(|e| format!("Failed to read allocated port: {e}"))
}

pub fn is_valid_image_ref(image: &str) -> bool {
    let t = image.trim();
    !t.is_empty() && t.len() <= 200 && !t.chars().any(char::is_whitespace) && !t.starts_with('-')
}

pub fn build_docker_run_args(
    container_name: &str,
    port: u16,
    token: &str,
    req: &CreateSandboxRequest,
) -> Result<Vec<String>, String> {
    let image = req
        .image
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_SANDBOX_IMAGE);
    if !is_valid_image_ref(image) {
        return Err("Invalid Docker image reference".to_string());
    }

    let bind_ip = if req.expose_lan {
        "0.0.0.0"
    } else {
        "127.0.0.1"
    };
    // Inside the sandbox container niocm always binds its default port 1422.
    const CONTAINER_NIOCM_PORT: u16 = 1422;
    let mut args = vec![
        "run".to_string(),
        "-d".to_string(),
        "--rm".to_string(),
        "--name".to_string(),
        container_name.to_string(),
        "-p".to_string(),
        format!("{bind_ip}:{port}:{CONTAINER_NIOCM_PORT}"),
        "-e".to_string(),
        format!("NIOCM_TOKEN={token}"),
    ];

    if let Some(mem) = req.memory_mb.filter(|&m| m >= 128) {
        args.push("--memory".to_string());
        args.push(format!("{mem}m"));
    }
    if let Some(cpus) = req.cpus.filter(|&c| c > 0.0 && c <= 64.0) {
        args.push("--cpus".to_string());
        args.push(format!("{cpus:.2}"));
    }

    if let Some(raw_cwd) = req
        .mount_cwd
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "~")
    {
        if !FsPath::new(raw_cwd).is_dir() {
            return Err(format!("Mount folder does not exist: {raw_cwd}"));
        }
        let mode = if req.read_only_mount { ":ro" } else { "" };
        args.push("-v".to_string());
        args.push(format!("{raw_cwd}:/workspace{mode}"));
        args.push("-w".to_string());
        args.push("/workspace".to_string());
    }

    args.push(image.to_string());
    Ok(args)
}

fn resolve_sandbox_ws_url(port: u16, expose_lan: bool) -> String {
    if !expose_lan {
        return format!("ws://127.0.0.1:{port}/ws");
    }
    let (ts_ws, _) = desk::discover_tailscale(port);
    if let Some(ws) = ts_ws {
        return ws;
    }
    format!("ws://{}:{port}/ws", desk::local_hostname())
}

async fn wait_for_port(port: u16) {
    let addr = format!("127.0.0.1:{port}");
    for _ in 0..24 {
        if TcpStream::connect(&addr).await.is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

pub async fn create_sandbox(req: CreateSandboxRequest) -> Result<SandboxInfo, String> {
    let id = format!("sbx_{}", &desk::random_hex_16()[..10]);
    let container_name = format!("niocm-{id}");
    let port = allocate_ephemeral_port()?;
    let token = desk::generate_pairing_token();
    let docker_args = build_docker_run_args(&container_name, port, &token, &req)?;

    let out =
        tokio::task::spawn_blocking(move || Command::new("docker").args(&docker_args).output())
            .await
            .map_err(|e| format!("Task join error: {e}"))?
            .map_err(|e| format!("Failed to invoke docker: {e}"))?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "docker run failed".to_string()
        } else {
            stderr
        });
    }

    wait_for_port(port).await;

    let image = req
        .image
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_SANDBOX_IMAGE)
        .to_string();
    let name = req
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("Sandbox ({})", desk::local_hostname()));

    let info = SandboxInfo {
        id: id.clone(),
        name,
        container_name,
        image,
        port,
        ws_url: resolve_sandbox_ws_url(port, req.expose_lan),
        token,
        mount_cwd: req
            .mount_cwd
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        host_desk: desk::local_hostname(),
        created_at_ms: now_ms(),
    };

    if let Ok(mut map) = SANDBOXES.lock() {
        map.insert(id, info.clone());
    }
    Ok(info)
}

pub fn list_sandboxes() -> Vec<SandboxInfo> {
    let mut list: Vec<SandboxInfo> = SANDBOXES
        .lock()
        .map(|m| m.values().cloned().collect())
        .unwrap_or_default();
    list.sort_by_key(|b| std::cmp::Reverse(b.created_at_ms));
    list
}

pub async fn destroy_sandbox(id: &str) -> Result<bool, String> {
    let removed = SANDBOXES.lock().ok().and_then(|mut m| m.remove(id));
    let Some(info) = removed else {
        return Ok(false);
    };
    let container_name = info.container_name;
    let _ = tokio::task::spawn_blocking(move || {
        Command::new("docker")
            .args(["rm", "-f", &container_name])
            .output()
    })
    .await;
    Ok(true)
}

pub async fn reap_all_sandboxes() {
    let containers: Vec<String> = SANDBOXES
        .lock()
        .map(|mut m| m.drain().map(|(_, info)| info.container_name).collect())
        .unwrap_or_default();
    if containers.is_empty() {
        return;
    }
    let _ = tokio::task::spawn_blocking(move || {
        for name in containers {
            let _ = Command::new("docker").args(["rm", "-f", &name]).output();
        }
    })
    .await;
}

pub async fn list_sandboxes_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    Json(json!({ "ok": true, "sandboxes": list_sandboxes() })).into_response()
}

pub async fn create_sandbox_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<CreateSandboxRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    match create_sandbox(req).await {
        Ok(sandbox) => Json(json!({ "ok": true, "sandbox": sandbox })).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

pub async fn destroy_sandbox_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Path(id): Path<String>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    match destroy_sandbox(&id).await {
        Ok(removed) => Json(json!({ "ok": removed, "id": id })).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_image_refs() {
        assert!(is_valid_image_ref("ghcr.io/nio-labs/nio-cm:latest"));
        assert!(is_valid_image_ref("ubuntu:24.04"));
        assert!(!is_valid_image_ref(""));
        assert!(!is_valid_image_ref("--privileged"));
        assert!(!is_valid_image_ref("bad image"));
    }

    #[test]
    fn builds_docker_run_args_with_mount_and_limits() {
        let temp_ws = std::env::temp_dir();
        let req = CreateSandboxRequest {
            name: Some("Test".into()),
            image: Some("ghcr.io/nio-labs/nio-cm:latest".into()),
            mount_cwd: Some(temp_ws.to_string_lossy().to_string()),
            read_only_mount: true,
            memory_mb: Some(1024),
            cpus: Some(2.0),
            expose_lan: false,
        };
        let args = build_docker_run_args("niocm-sbx-1", 15555, "niocm_tok", &req)
            .expect("should build args");
        assert!(args.contains(&"127.0.0.1:15555:1422".to_string()));
        assert!(args.contains(&"NIOCM_TOKEN=niocm_tok".to_string()));
        assert!(args.contains(&"1024m".to_string()));
        assert!(args.contains(&"2.00".to_string()));
        assert!(args.iter().any(|a| a.ends_with(":/workspace:ro")));
    }
}
