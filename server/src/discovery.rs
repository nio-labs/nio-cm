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
    fs,
    net::SocketAddr,
    path::PathBuf,
    sync::{LazyLock, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, UdpSocket},
};

const UDP_DISCOVERY_PORT: u16 = 14229;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiscoveryConfig {
    pub discoverable: bool,
    pub display_name: String,
}

impl Default for DiscoveryConfig {
    fn default() -> Self {
        Self {
            discoverable: false,
            display_name: desk::local_hostname(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LanBeacon {
    pub niocm_beacon: u8,
    pub name: String,
    pub hostname: String,
    pub os: String,
    pub arch: String,
    pub port: u16,
}

#[derive(Clone, Debug, Serialize)]
pub struct DiscoveredDesk {
    pub id: String,
    pub name: String,
    pub hostname: String,
    pub os: String,
    pub arch: String,
    pub transport: String,
    pub http_url: String,
    pub ws_url: String,
    pub discoverable: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PairRequest {
    pub request_id: String,
    pub requester_name: String,
    pub requester_os: String,
    pub status: String, // "pending" | "approved" | "rejected"
    pub ws_url: Option<String>,
    pub token: Option<String>,
    pub desk_name: String,
    pub created_at_ms: u128,
}

#[derive(Debug, Deserialize)]
pub struct CreatePairRequestBody {
    pub requester_name: String,
    pub requester_os: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RespondPairBody {
    pub request_id: String,
    pub approve: bool,
}

#[derive(Clone, Debug)]
struct CachedLanPeer {
    beacon: LanBeacon,
    ip: String,
    last_seen_ms: u128,
}

static LAN_PEERS: LazyLock<Mutex<HashMap<String, CachedLanPeer>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static PAIR_REQUESTS: LazyLock<Mutex<HashMap<String, PairRequest>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn config_path() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".nio")
        .join("niodb")
        .join("discovery_config.json")
}

pub fn get_config() -> DiscoveryConfig {
    let Ok(raw) = fs::read_to_string(config_path()) else {
        return DiscoveryConfig::default();
    };
    serde_json::from_str::<DiscoveryConfig>(&raw).unwrap_or_default()
}

pub fn set_config(mut cfg: DiscoveryConfig) -> DiscoveryConfig {
    if cfg.display_name.trim().is_empty() {
        cfg.display_name = desk::local_hostname();
    }
    let path = config_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(&cfg) {
        let _ = fs::write(path, bytes);
    }
    cfg
}

pub fn build_local_beacon() -> LanBeacon {
    let cfg = get_config();
    LanBeacon {
        niocm_beacon: 1,
        name: cfg.display_name,
        hostname: desk::local_hostname(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        port: desk::server_port(),
    }
}

pub fn parse_beacon_packet(raw: &str) -> Option<LanBeacon> {
    let b = serde_json::from_str::<LanBeacon>(raw.trim()).ok()?;
    if b.niocm_beacon != 1 || b.hostname.trim().is_empty() {
        return None;
    }
    Some(b)
}

pub fn start_discovery_service() {
    tokio::spawn(async {
        let bind_addr = SocketAddr::from(([0, 0, 0, 0], UDP_DISCOVERY_PORT));
        let Ok(sock) = UdpSocket::bind(bind_addr).await else {
            return;
        };
        let _ = sock.set_broadcast(true);
        let bcast_addr = SocketAddr::from(([255, 255, 255, 255], UDP_DISCOVERY_PORT));
        let self_host = desk::local_hostname();
        let mut buf = [0u8; 2048];
        let mut tick = tokio::time::interval(Duration::from_secs(4));

        loop {
            tokio::select! {
                _ = tick.tick() => {
                    let cfg = get_config();
                    if cfg.discoverable {
                        if let Ok(payload) = serde_json::to_vec(&build_local_beacon()) {
                            let _ = sock.send_to(&payload, bcast_addr).await;
                        }
                    }
                    let now = now_ms();
                    if let Ok(mut map) = LAN_PEERS.lock() {
                        map.retain(|_, p| now.saturating_sub(p.last_seen_ms) < 20_000);
                    }
                }
                recv_res = sock.recv_from(&mut buf) => {
                    if let Ok((n, src)) = recv_res {
                        let text = String::from_utf8_lossy(&buf[..n]);
                        if let Some(beacon) = parse_beacon_packet(&text) {
                            if beacon.hostname.eq_ignore_ascii_case(&self_host) {
                                continue;
                            }
                            let ip = src.ip().to_string();
                            let key = format!("lan-{ip}-{}", beacon.port);
                            if let Ok(mut map) = LAN_PEERS.lock() {
                                map.insert(key, CachedLanPeer {
                                    beacon,
                                    ip,
                                    last_seen_ms: now_ms(),
                                });
                            }
                        }
                    }
                }
            }
        }
    });
}

async fn probe_tailscale_peer(host: String, port: u16) -> Option<LanBeacon> {
    let addr = format!("{host}:{port}");
    let mut stream = tokio::time::timeout(Duration::from_millis(900), TcpStream::connect(&addr))
        .await
        .ok()?
        .ok()?;
    let req =
        format!("GET /api/discovery/beacon HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    tokio::time::timeout(Duration::from_millis(700), stream.write_all(req.as_bytes()))
        .await
        .ok()?
        .ok()?;

    let mut resp = Vec::with_capacity(1024);
    let _ = tokio::time::timeout(Duration::from_millis(900), stream.read_to_end(&mut resp)).await;
    let txt = String::from_utf8_lossy(&resp);
    let body = txt.split("\r\n\r\n").nth(1)?;
    let val: serde_json::Value = serde_json::from_str(body.trim()).ok()?;
    if !val
        .get("discoverable")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return None;
    }
    serde_json::from_value::<LanBeacon>(val.get("beacon")?.clone()).ok()
}

pub async fn discover_all_peers() -> Vec<DiscoveredDesk> {
    let mut out = Vec::new();
    let now = now_ms();

    // 1. Cached LAN UDP peers
    if let Ok(mut map) = LAN_PEERS.lock() {
        map.retain(|_, p| now.saturating_sub(p.last_seen_ms) < 20_000);
        for (id, peer) in map.iter() {
            out.push(DiscoveredDesk {
                id: id.clone(),
                name: peer.beacon.name.clone(),
                hostname: peer.beacon.hostname.clone(),
                os: peer.beacon.os.clone(),
                arch: peer.beacon.arch.clone(),
                transport: "lan".to_string(),
                http_url: format!("http://{}:{}", peer.ip, peer.beacon.port),
                ws_url: format!("ws://{}:{}/ws", peer.ip, peer.beacon.port),
                discoverable: true,
            });
        }
    }

    // 2. Online Tailscale peers that have discoverable=true
    let port = desk::server_port();
    let (_, ts_peers) = desk::discover_tailscale(port);
    let mut tasks = Vec::new();
    for p in ts_peers.into_iter().filter(|p| p.online) {
        let host = if !p.ip.is_empty() {
            p.ip.clone()
        } else {
            p.dns_name.clone()
        };
        if host.is_empty() {
            continue;
        }
        tasks.push(tokio::spawn(async move {
            let beacon = probe_tailscale_peer(host.clone(), port).await?;
            Some(DiscoveredDesk {
                id: format!("ts-{}", p.id),
                name: beacon.name,
                hostname: beacon.hostname,
                os: beacon.os,
                arch: beacon.arch,
                transport: "tailscale".to_string(),
                http_url: format!("http://{host}:{port}"),
                ws_url: p.ws_url,
                discoverable: true,
            })
        }));
    }

    for t in tasks {
        if let Ok(Some(d)) = t.await {
            out.push(d);
        }
    }

    out
}

pub fn create_pair_request(req: CreatePairRequestBody) -> Result<PairRequest, String> {
    if !get_config().discoverable {
        return Err("This Desk is not set to discoverable.".to_string());
    }
    let now = now_ms();
    let seq = (now % 100_000) as u64;
    let request_id = format!("pair_{now}_{seq:05}");
    let item = PairRequest {
        request_id: request_id.clone(),
        requester_name: req.requester_name.trim().to_string(),
        requester_os: req.requester_os.unwrap_or_else(|| "unknown".to_string()),
        status: "pending".to_string(),
        ws_url: None,
        token: None,
        desk_name: get_config().display_name,
        created_at_ms: now,
    };
    if let Ok(mut map) = PAIR_REQUESTS.lock() {
        map.retain(|_, r| now.saturating_sub(r.created_at_ms) < 300_000);
        map.insert(request_id, item.clone());
    }
    Ok(item)
}

pub fn respond_pair_request(request_id: &str, approve: bool) -> Option<PairRequest> {
    let mut map = PAIR_REQUESTS.lock().ok()?;
    let item = map.get_mut(request_id)?;
    if approve {
        item.status = "approved".to_string();
        item.token = desk::auth_token().map(str::to_string);
        let (ts_ws, _) = desk::discover_tailscale(desk::server_port());
        item.ws_url = ts_ws.or_else(|| Some(format!("ws://127.0.0.1:{}/ws", desk::server_port())));
    } else {
        item.status = "rejected".to_string();
    }
    Some(item.clone())
}

pub async fn beacon_handler() -> Json<serde_json::Value> {
    let cfg = get_config();
    if !cfg.discoverable {
        return Json(json!({ "discoverable": false }));
    }
    Json(json!({
        "discoverable": true,
        "beacon": build_local_beacon(),
    }))
}

pub async fn get_config_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    Json(json!({ "ok": true, "config": get_config() })).into_response()
}

pub async fn set_config_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(cfg): Json<DiscoveryConfig>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let updated = set_config(cfg);
    Json(json!({ "ok": true, "config": updated })).into_response()
}

pub async fn list_peers_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let peers = discover_all_peers().await;
    Json(json!({ "ok": true, "peers": peers })).into_response()
}

pub async fn request_pair_handler(Json(req): Json<CreatePairRequestBody>) -> Response {
    match create_pair_request(req) {
        Ok(item) => Json(json!({
            "ok": true,
            "request_id": item.request_id,
            "status": item.status,
            "desk_name": item.desk_name,
        }))
        .into_response(),
        Err(e) => (
            StatusCode::FORBIDDEN,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

pub async fn poll_pair_handler(Path(request_id): Path<String>) -> Response {
    let now = now_ms();
    let Ok(mut map) = PAIR_REQUESTS.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    map.retain(|_, r| now.saturating_sub(r.created_at_ms) < 300_000);
    match map.get(&request_id) {
        Some(item) => Json(json!({
            "ok": true,
            "request_id": item.request_id,
            "status": item.status,
            "desk_name": item.desk_name,
            "ws_url": item.ws_url,
            "token": item.token,
        }))
        .into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "Pair request expired or not found" })),
        )
            .into_response(),
    }
}

pub async fn pending_pairs_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let now = now_ms();
    let items: Vec<PairRequest> = PAIR_REQUESTS
        .lock()
        .map(|mut map| {
            map.retain(|_, r| now.saturating_sub(r.created_at_ms) < 300_000);
            map.values()
                .filter(|r| r.status == "pending")
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    Json(json!({ "ok": true, "requests": items })).into_response()
}

pub async fn respond_pair_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(body): Json<RespondPairBody>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    match respond_pair_request(&body.request_id, body.approve) {
        Some(item) => Json(json!({ "ok": true, "request": item })).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "Pair request not found" })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_beacon_packet_validates_version_and_hostname() {
        let valid = r#"{"niocm_beacon":1,"name":"T14","hostname":"thinkpad-t14","os":"linux","arch":"x86_64","port":1422}"#;
        let parsed = parse_beacon_packet(valid).expect("valid beacon");
        assert_eq!(parsed.name, "T14");
        assert_eq!(parsed.port, 1422);
        assert!(parse_beacon_packet(r#"{"niocm_beacon":2,"hostname":"x"}"#).is_none());
    }
}
