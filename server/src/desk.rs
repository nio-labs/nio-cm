use axum::{
    extract::Query,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    process::Command,
    sync::{LazyLock, Mutex, OnceLock},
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

/// Expands a leading `~`, `~/`, or `~\` in a workspace path to the user's home directory.
pub fn expand_tilde_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return PathBuf::from(".");
    }
    if trimmed == "~" || trimmed.starts_with("~/") || trimmed.starts_with("~\\") {
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            let home_path = PathBuf::from(home);
            if trimmed == "~" {
                return home_path;
            }
            return home_path.join(&trimmed[2..]);
        }
    }
    PathBuf::from(trimmed)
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

#[derive(Clone, Debug, Default, Serialize)]
pub struct DeskTelemetry {
    pub cpu_percent: u8,
    pub mem_used_mb: u64,
    pub mem_total_mb: u64,
    pub disk_free_gb: f64,
    pub disk_total_gb: f64,
}

static TELEMETRY_CACHE: LazyLock<Mutex<(u128, DeskTelemetry)>> =
    LazyLock::new(|| Mutex::new((0, DeskTelemetry::default())));

fn now_ms_desk() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

#[cfg(target_os = "windows")]
fn sample_telemetry_os() -> DeskTelemetry {
    let script = "$os=Get-CimInstance Win32_OperatingSystem; $cpu=(Get-CimInstance Win32_Processor | Measure-Object -Property LoadPercentage -Average).Average; $d=Get-PSDrive C; Write-Output \"$cpu|$([math]::Round($os.TotalVisibleMemorySize/1024))|$([math]::Round(($os.TotalVisibleMemorySize-$os.FreePhysicalMemory)/1024))|$([math]::Round($d.Free/1GB,1))|$([math]::Round(($d.Used+$d.Free)/1GB,1))\"";
    let Ok(out) = Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", script])
        .output()
    else {
        return DeskTelemetry::default();
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let parts: Vec<&str> = text.trim().split('|').collect();
    if parts.len() < 5 {
        return DeskTelemetry::default();
    }
    DeskTelemetry {
        cpu_percent: parts[0]
            .trim()
            .parse::<f64>()
            .unwrap_or(0.0)
            .clamp(0.0, 100.0) as u8,
        mem_total_mb: parts[1].trim().parse().unwrap_or(0),
        mem_used_mb: parts[2].trim().parse().unwrap_or(0),
        disk_free_gb: parts[3].trim().parse().unwrap_or(0.0),
        disk_total_gb: parts[4].trim().parse().unwrap_or(0.0),
    }
}

#[cfg(target_os = "linux")]
fn sample_telemetry_os() -> DeskTelemetry {
    let mut t = DeskTelemetry::default();
    let cores = std::thread::available_parallelism()
        .map(|n| n.get() as f64)
        .unwrap_or(1.0);
    if let Ok(load) = std::fs::read_to_string("/proc/loadavg") {
        if let Some(first) = load.split_whitespace().next() {
            if let Ok(val) = first.parse::<f64>() {
                t.cpu_percent = ((val / cores) * 100.0).clamp(0.0, 100.0) as u8;
            }
        }
    }
    if let Ok(mem) = std::fs::read_to_string("/proc/meminfo") {
        let mut total_kb = 0u64;
        let mut avail_kb = 0u64;
        for line in mem.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                total_kb = rest
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
            } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
                avail_kb = rest
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
            }
        }
        t.mem_total_mb = total_kb / 1024;
        t.mem_used_mb = total_kb.saturating_sub(avail_kb) / 1024;
    }
    if let Ok(out) = Command::new("df").args(["-k", "."]).output() {
        let txt = String::from_utf8_lossy(&out.stdout);
        if let Some(line) = txt.lines().nth(1) {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() >= 4 {
                let total_kb = cols[1].parse::<f64>().unwrap_or(0.0);
                let avail_kb = cols[3].parse::<f64>().unwrap_or(0.0);
                t.disk_total_gb = (total_kb / (1024.0 * 1024.0) * 10.0).round() / 10.0;
                t.disk_free_gb = (avail_kb / (1024.0 * 1024.0) * 10.0).round() / 10.0;
            }
        }
    }
    t
}

#[cfg(target_os = "macos")]
fn sample_telemetry_os() -> DeskTelemetry {
    let mut t = DeskTelemetry::default();
    let cores = std::thread::available_parallelism()
        .map(|n| n.get() as f64)
        .unwrap_or(1.0);
    if let Ok(out) = Command::new("sysctl").args(["-n", "vm.loadavg"]).output() {
        let txt = String::from_utf8_lossy(&out.stdout);
        let first = txt
            .trim()
            .trim_start_matches('{')
            .split_whitespace()
            .next()
            .unwrap_or("0");
        if let Ok(val) = first.parse::<f64>() {
            t.cpu_percent = ((val / cores) * 100.0).clamp(0.0, 100.0) as u8;
        }
    }
    if let Ok(out) = Command::new("sysctl").args(["-n", "hw.memsize"]).output() {
        let bytes = String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse::<u64>()
            .unwrap_or(0);
        t.mem_total_mb = bytes / (1024 * 1024);
    }
    if let Ok(out) = Command::new("df").args(["-k", "."]).output() {
        let txt = String::from_utf8_lossy(&out.stdout);
        if let Some(line) = txt.lines().nth(1) {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() >= 4 {
                let total_kb = cols[1].parse::<f64>().unwrap_or(0.0);
                let avail_kb = cols[3].parse::<f64>().unwrap_or(0.0);
                t.disk_total_gb = (total_kb / (1024.0 * 1024.0) * 10.0).round() / 10.0;
                t.disk_free_gb = (avail_kb / (1024.0 * 1024.0) * 10.0).round() / 10.0;
            }
        }
    }
    t
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
fn sample_telemetry_os() -> DeskTelemetry {
    DeskTelemetry::default()
}

pub fn get_telemetry() -> DeskTelemetry {
    let now = now_ms_desk();
    if let Ok(guard) = TELEMETRY_CACHE.lock() {
        if guard.0 > 0 && now.saturating_sub(guard.0) < 8_000 {
            return guard.1.clone();
        }
    }
    let fresh = sample_telemetry_os();
    if let Ok(mut guard) = TELEMETRY_CACHE.lock() {
        *guard = (now, fresh.clone());
    }
    fresh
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
        "telemetry": get_telemetry(),
    })
}

pub async fn desk_telemetry_handler(
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Response {
    if !is_authorized(&headers, Some(&query)) {
        return unauthorized_response();
    }
    Json(json!({ "ok": true, "telemetry": get_telemetry() })).into_response()
}

pub async fn desk_info_handler(headers: HeaderMap, Query(query): Query<TokenQuery>) -> Response {
    if !is_authorized(&headers, Some(&query)) {
        return unauthorized_response();
    }
    Json(desk_info_json(server_port())).into_response()
}

pub fn build_mobile_pair_payload(port: u16) -> Value {
    let (tailscale_ws, _) = discover_tailscale(port);
    let host = local_hostname();
    let local_base = format!("http://{host}:{port}");
    let base_http = tailscale_ws
        .as_deref()
        .map(|ws| {
            ws.replacen("wss://", "https://", 1)
                .replacen("ws://", "http://", 1)
                .trim_end_matches("/ws")
                .to_string()
        })
        .unwrap_or_else(|| local_base.clone());

    let tok = auth_token();
    let url = match tok {
        Some(t) if !t.is_empty() => format!("{base_http}/?token={t}"),
        _ => format!("{base_http}/"),
    };
    let ws_base = tailscale_ws.unwrap_or_else(|| format!("ws://{host}:{port}/ws"));
    json!({
        "ok": true,
        "url": url,
        "ws_url": ws_base,
        "tailscale": base_http != local_base,
        "token_included": tok.is_some_and(|t| !t.is_empty()),
    })
}

pub async fn desk_pair_handler(headers: HeaderMap, Query(query): Query<TokenQuery>) -> Response {
    if !is_authorized(&headers, Some(&query)) {
        return unauthorized_response();
    }
    Json(build_mobile_pair_payload(server_port())).into_response()
}

pub fn random_hex_16() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::getrandom(&mut bytes).is_err() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        bytes.copy_from_slice(&nanos.to_le_bytes());
    }
    let mut out = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
    }
    out
}

pub fn generate_pairing_token() -> String {
    format!("niocm_{}", random_hex_16())
}

static RELAY_WS_URL: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));
static RELAY_HTTP_URL: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));
static RELAY_STATUS: LazyLock<Mutex<String>> = LazyLock::new(|| Mutex::new("stopped".to_string()));

pub fn relay_ws_url() -> Option<String> {
    RELAY_WS_URL
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn start_relay_tunnel(port: u16) {
    {
        let mut st = RELAY_STATUS.lock().unwrap_or_else(|e| e.into_inner());
        if *st == "starting" || *st == "active" {
            return;
        }
        *st = "starting".to_string();
    }
    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader};
        use std::process::Stdio;
        let Ok(mut child) = Command::new("cloudflared")
            .args(["tunnel", "--url", &format!("http://127.0.0.1:{port}")])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
        else {
            *RELAY_STATUS.lock().unwrap_or_else(|e| e.into_inner()) =
                "cloudflared_not_installed".to_string();
            return;
        };

        if let Some(stderr) = child.stderr.take() {
            let reader = BufReader::new(stderr);
            for line in reader.lines().map_while(Result::ok) {
                if let Some(pos) = line.find("https://") {
                    let rest = &line[pos..];
                    let url: String = rest
                        .chars()
                        .take_while(|c| !c.is_whitespace() && *c != '|')
                        .collect();
                    if url.contains("trycloudflare.com") {
                        let ws = url.replacen("https://", "wss://", 1) + "/ws";
                        *RELAY_HTTP_URL.lock().unwrap_or_else(|e| e.into_inner()) = Some(url);
                        *RELAY_WS_URL.lock().unwrap_or_else(|e| e.into_inner()) = Some(ws);
                        *RELAY_STATUS.lock().unwrap_or_else(|e| e.into_inner()) =
                            "active".to_string();
                    }
                }
            }
        }
        let _ = child.wait();
        *RELAY_STATUS.lock().unwrap_or_else(|e| e.into_inner()) = "stopped".to_string();
    });
}

pub async fn relay_status_handler(headers: HeaderMap, Query(query): Query<TokenQuery>) -> Response {
    if !is_authorized(&headers, Some(&query)) {
        return unauthorized_response();
    }
    let status = RELAY_STATUS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let http_url = RELAY_HTTP_URL
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let ws_url = relay_ws_url();
    Json(json!({
        "ok": true,
        "status": status,
        "http_url": http_url,
        "ws_url": ws_url,
    }))
    .into_response()
}

pub async fn relay_toggle_handler(headers: HeaderMap, Query(query): Query<TokenQuery>) -> Response {
    if !is_authorized(&headers, Some(&query)) {
        return unauthorized_response();
    }
    start_relay_tunnel(server_port());
    let status = RELAY_STATUS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    Json(json!({ "ok": true, "status": status })).into_response()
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

#[derive(Clone, Debug, Serialize)]
pub struct SshHostEntry {
    pub host: String,
    pub hostname: String,
    pub user: String,
    pub port: u16,
}

pub fn parse_ssh_config(raw: &str) -> Vec<SshHostEntry> {
    let mut hosts = Vec::new();
    let mut current: Option<SshHostEntry> = None;

    for line in raw.lines() {
        let trimmed = line.split('#').next().unwrap_or("").trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(key) = parts.next() else {
            continue;
        };
        let rest = parts.collect::<Vec<_>>().join(" ");
        if key.eq_ignore_ascii_case("Host") {
            if let Some(prev) = current.take() {
                hosts.push(prev);
            }
            let first = rest.split_whitespace().next().unwrap_or("");
            if !first.is_empty() && !first.contains('*') && !first.contains('?') {
                current = Some(SshHostEntry {
                    host: first.to_string(),
                    hostname: first.to_string(),
                    user: String::new(),
                    port: 22,
                });
            }
        } else if let Some(cur) = current.as_mut() {
            if key.eq_ignore_ascii_case("HostName") && !rest.is_empty() {
                cur.hostname = rest;
            } else if key.eq_ignore_ascii_case("User") && !rest.is_empty() {
                cur.user = rest;
            } else if key.eq_ignore_ascii_case("Port") {
                if let Ok(p) = rest.parse::<u16>() {
                    cur.port = p;
                }
            }
        }
    }
    if let Some(last) = current.take() {
        hosts.push(last);
    }
    hosts
}

pub async fn ssh_hosts_handler(headers: HeaderMap, Query(query): Query<TokenQuery>) -> Response {
    if !is_authorized(&headers, Some(&query)) {
        return unauthorized_response();
    }
    let hosts = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(std::path::PathBuf::from)
        .and_then(|h| std::fs::read_to_string(h.join(".ssh").join("config")).ok())
        .map(|raw| parse_ssh_config(&raw))
        .unwrap_or_default();
    Json(json!({ "ok": true, "hosts": hosts })).into_response()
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

    #[test]
    fn mobile_pair_payload_contains_valid_urls() {
        let payload = build_mobile_pair_payload(1422);
        assert_eq!(payload["ok"], true);
        let url = payload["url"].as_str().unwrap_or_default();
        assert!(url.starts_with("http://") || url.starts_with("https://"));
        let ws_url = payload["ws_url"].as_str().unwrap_or_default();
        assert!(ws_url.starts_with("ws://") || ws_url.starts_with("wss://"));
    }

    #[test]
    fn parse_ssh_config_skips_wildcards_and_reads_hosts() {
        let sample = "Host *\n  ServerAliveInterval 60\n\nHost prod-box\n  HostName 10.0.0.5\n  User ubuntu\n  Port 2222\n";
        let hosts = parse_ssh_config(sample);
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].host, "prod-box");
        assert_eq!(hosts[0].hostname, "10.0.0.5");
        assert_eq!(hosts[0].user, "ubuntu");
        assert_eq!(hosts[0].port, 2222);
    }
}
