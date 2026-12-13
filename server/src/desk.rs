use axum::{
    extract::Query,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    process::Command,
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};

static AUTH_TOKEN: OnceLock<Option<String>> = OnceLock::new();
static SERVER_PORT: OnceLock<u16> = OnceLock::new();

pub fn set_server_port(port: u16) {
    let _ = SERVER_PORT.set(port);
}

pub fn server_port() -> u16 {
    SERVER_PORT.get().copied().unwrap_or(1422)
}

#[derive(Deserialize, Default)]
pub struct TokenQuery {
    pub token: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct TailscalePeer {
    pub id: String,
    pub hostname: String,
    pub dns_name: String,
    pub ip: String,
    pub os: String,
    pub online: bool,
    pub ws_url: String,
}

pub fn set_auth_token(token: Option<String>) {
    let cleaned = token
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    let _ = AUTH_TOKEN.set(cleaned);
}

pub fn auth_token() -> Option<&'static str> {
    AUTH_TOKEN.get().and_then(|opt| opt.as_deref())
}

pub fn auth_required() -> bool {
    auth_token().is_some()
}

pub fn is_authorized(headers: &HeaderMap, query: Option<&TokenQuery>) -> bool {
    let Some(expected) = auth_token() else {
        return true;
    };
    if let Some(auth_val) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        if let Some(bearer) = auth_val.strip_prefix("Bearer ").map(str::trim) {
            if bearer == expected {
                return true;
            }
        }
    }
    if let Some(qtok) = query.and_then(|q| q.token.as_deref()).map(str::trim) {
        if qtok == expected {
            return true;
        }
    }
    false
}

pub fn unauthorized_response() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({ "error": "Unauthorized: invalid or missing NIOCM_TOKEN" })),
    )
        .into_response()
}

pub fn local_hostname() -> String {
    if let Ok(name) = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")) {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    Command::new("hostname")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "niocm-desk".to_string())
}

pub fn discover_tailscale(port: u16) -> (Option<String>, Vec<TailscalePeer>) {
    let Ok(out) = Command::new("tailscale")
        .args(["status", "--json"])
        .output()
    else {
        return (None, Vec::new());
    };
    if !out.status.success() {
        return (None, Vec::new());
    }
    let Ok(val) = serde_json::from_slice::<Value>(&out.stdout) else {
        return (None, Vec::new());
    };

    let self_endpoint = val["Self"]["DNSName"]
        .as_str()
        .map(|s| s.trim_end_matches('.').to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            val["Self"]["TailscaleIPs"]
                .as_array()
                .and_then(|arr| arr.first())
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .map(|host| format!("ws://{host}:{port}/ws"));

    let mut peers = Vec::new();
    if let Some(peer_map) = val["Peer"].as_object() {
        for (id, peer) in peer_map {
            let hostname = peer["HostName"].as_str().unwrap_or("").trim().to_string();
            let dns_name = peer["DNSName"]
                .as_str()
                .unwrap_or("")
                .trim_end_matches('.')
                .to_string();
            let ip = peer["TailscaleIPs"]
                .as_array()
                .and_then(|arr| arr.first())
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let os = peer["OS"].as_str().unwrap_or("unknown").to_string();
            let online = peer["Online"].as_bool().unwrap_or(false);
            let target_host = if !dns_name.is_empty() { &dns_name } else { &ip };
            if target_host.is_empty() {
                continue;
            }
            let ws_url = format!("ws://{target_host}:{port}/ws");
            let display_hostname = if hostname.is_empty() {
                target_host.clone()
            } else {
                hostname
            };
            peers.push(TailscalePeer {
                id: id.clone(),
                hostname: display_hostname,
                dns_name,
                ip,
                os,
                online,
                ws_url,
            });
        }
    }
    peers.sort_by(|a, b| b.online.cmp(&a.online).then(a.hostname.cmp(&b.hostname)));
    (self_endpoint, peers)
}

pub fn detect_machine_type() -> &'static str {
    if std::env::var_os("RAILWAY_ENVIRONMENT").is_some()
        || std::env::var_os("KOYEB_APP_NAME").is_some()
        || std::path::Path::new("/.dockerenv").exists()
    {
        return "Cloud Container";
    }
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "Apple Silicon Mac",
        ("macos", _) => "Intel Mac",
        ("windows", "aarch64") => "Windows ARM64 PC",
        ("windows", _) => "Windows x64 PC",
        ("linux", "aarch64") => "Linux ARM64 Host",
        ("linux", _) => "Linux x64 Host",
        _ => "Workstation",
    }
}

fn command_exists(bin: &str) -> bool {
    let mut dirs: Vec<std::path::PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();

    if let Some(home) = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(std::path::PathBuf::from)
    {
        dirs.push(home.join(".nio").join("bin"));
        dirs.push(home.join(".local").join("bin"));
        dirs.push(home.join(".cargo").join("bin"));
    }

    for dir in dirs {
        if cfg!(windows) {
            for ext in ["", ".exe", ".cmd", ".bat"] {
                if dir.join(format!("{bin}{ext}")).is_file() {
                    return true;
                }
            }
        } else if dir.join(bin).is_file() {
            return true;
        }
    }
    false
}

pub fn detect_available_agents() -> Vec<String> {
    const CANDIDATES: &[&str] = &[
        "nio", "agy", "claude", "codex", "cline", "opencode", "kilo", "dolphin",
    ];
    CANDIDATES
        .iter()
        .filter(|name| command_exists(name))
        .map(|s| (*s).to_string())
        .collect()
}

pub fn desk_info_json(port: u16) -> Value {
    let (self_ws, peers) = discover_tailscale(port);
    let cpu_cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let storage_cfg = crate::storage::get_config();
    json!({
        "hostname": local_hostname(),
        "machine_type": detect_machine_type(),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "cpu_cores": cpu_cores,
        "version": env!("CARGO_PKG_VERSION"),
        "auth_required": auth_required(),
        "tailscale_ws_url": self_ws,
        "tailscale_peers": peers,
        "storage_enabled": storage_cfg.enabled,
        "storage_root": storage_cfg.root_dir,
        "available_agents": detect_available_agents(),
    })
}

pub async fn desk_info_handler(headers: HeaderMap, Query(query): Query<TokenQuery>) -> Response {
    if !is_authorized(&headers, Some(&query)) {
        return unauthorized_response();
    }
    Json(desk_info_json(server_port())).into_response()
}

pub fn generate_pairing_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    format!("niocm_{:x}{:04x}", nanos, (pid ^ (nanos >> 16)) & 0xffff)
}

pub fn print_pair_info(port: u16, configured_token: Option<String>) {
    let token = configured_token
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(generate_pairing_token);
    let host = local_hostname();
    let (ts_ws, _) = discover_tailscale(port);
    let ws_url = ts_ws.unwrap_or_else(|| format!("ws://localhost:{port}/ws"));
    let payload = json!({
        "name": host,
        "url": ws_url,
        "token": token,
    });

    println!("┌────────────────────────────────────────────────────────┐");
    println!("│  🔗 NioCM Multi-Desk Pairing                           │");
    println!("└────────────────────────────────────────────────────────┘");
    println!("  Desk Name : {host}");
    println!("  WS URL    : {ws_url}");
    println!("  Token     : {token}");
    println!();
    println!("  Pairing JSON (paste into Add Desk):");
    println!("  {}", payload);
    println!();
    println!("  Start server with auth enabled:");
    println!("    NIOCM_TOKEN={token} niocm --port {port}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_token_has_expected_prefix() {
        let tok = generate_pairing_token();
        assert!(tok.starts_with("niocm_"));
        assert!(tok.len() > 12);
    }
}
