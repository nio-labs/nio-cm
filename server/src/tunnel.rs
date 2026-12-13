use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Query,
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::watch,
};
use tokio_tungstenite::tungstenite::Message as TgMessage;

use crate::desk::{is_authorized, unauthorized_response, TokenQuery};

#[derive(Deserialize)]
pub struct TunnelQuery {
    pub port: u16,
    pub token: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ForwardRuleInfo {
    pub id: String,
    pub desk_id: String,
    pub remote_port: u16,
    pub local_port: u16,
}

struct ActiveForward {
    info: ForwardRuleInfo,
    stop_tx: watch::Sender<bool>,
}

static ACTIVE_FORWARDS: LazyLock<Mutex<HashMap<String, ActiveForward>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub async fn ws_tunnel_handler(
    ws: WebSocketUpgrade,
    headers: HeaderMap,
    Query(query): Query<TunnelQuery>,
) -> Response {
    let tok = TokenQuery {
        token: query.token.clone(),
    };
    if !is_authorized(&headers, Some(&tok)) {
        return unauthorized_response();
    }
    if query.port == 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Invalid remote port" })),
        )
            .into_response();
    }
    let port = query.port;
    ws.on_upgrade(move |socket| handle_remote_tunnel(socket, port))
}

async fn handle_remote_tunnel(ws: WebSocket, port: u16) {
    let Ok(tcp) = TcpStream::connect(("127.0.0.1", port)).await else {
        tracing::warn!("Port forward target 127.0.0.1:{port} unreachable");
        return;
    };
    let (mut tcp_read, mut tcp_write) = tcp.into_split();
    let (mut ws_tx, mut ws_rx) = ws.split();

    let ws_to_tcp = tokio::spawn(async move {
        while let Some(Ok(msg)) = ws_rx.next().await {
            match msg {
                Message::Binary(data) => {
                    if tcp_write.write_all(&data).await.is_err() {
                        break;
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
    });

    let tcp_to_ws = tokio::spawn(async move {
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            match tcp_read.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if ws_tx
                        .send(Message::Binary(buf[..n].to_vec()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
    });

    tokio::select! {
        _ = ws_to_tcp => {},
        _ = tcp_to_ws => {},
    }
}

pub fn build_tunnel_ws_url(remote_ws_url: &str, remote_port: u16, token: Option<&str>) -> String {
    let trimmed = remote_ws_url.trim().trim_end_matches('/');
    let base = if let Some(prefix) = trimmed.strip_suffix("/ws") {
        prefix
    } else if let Some(idx) = trimmed.find("/ws?") {
        &trimmed[..idx]
    } else {
        trimmed
    };
    let mut url = format!("{base}/ws/tunnel?port={remote_port}");
    if let Some(tok) = token.map(str::trim).filter(|t| !t.is_empty()) {
        url.push_str("&token=");
        url.push_str(tok);
    }
    url
}

pub async fn start_port_forward(
    desk_id: String,
    remote_ws_url: String,
    token: Option<String>,
    remote_port: u16,
    local_port: u16,
) -> Result<ForwardRuleInfo, String> {
    if remote_port == 0 || local_port == 0 {
        return Err("Port numbers must be between 1 and 65535".to_string());
    }

    let listener = TcpListener::bind(("127.0.0.1", local_port))
        .await
        .map_err(|e| format!("Failed to bind 127.0.0.1:{local_port}: {e}"))?;

    let id = format!("fwd_{desk_id}_{remote_port}_{local_port}");
    let info = ForwardRuleInfo {
        id: id.clone(),
        desk_id,
        remote_port,
        local_port,
    };

    let (stop_tx, mut stop_rx) = watch::channel(false);
    if let Ok(mut map) = ACTIVE_FORWARDS.lock() {
        if let Some(prev) = map.remove(&id) {
            let _ = prev.stop_tx.send(true);
        }
        map.insert(
            id.clone(),
            ActiveForward {
                info: info.clone(),
                stop_tx,
            },
        );
    }

    let tunnel_url = build_tunnel_ws_url(&remote_ws_url, remote_port, token.as_deref());
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = stop_rx.changed() => {
                    if *stop_rx.borrow() {
                        break;
                    }
                }
                accepted = listener.accept() => {
                    let Ok((tcp, _)) = accepted else {
                        break;
                    };
                    let url = tunnel_url.clone();
                    tokio::spawn(async move {
                        relay_local_to_ws(tcp, &url).await;
                    });
                }
            }
        }
    });

    Ok(info)
}

async fn relay_local_to_ws(tcp: TcpStream, tunnel_url: &str) {
    let Ok((ws_stream, _)) = tokio_tungstenite::connect_async(tunnel_url).await else {
        tracing::warn!("Failed to connect tunnel WebSocket: {tunnel_url}");
        return;
    };
    let (mut tcp_read, mut tcp_write) = tcp.into_split();
    let (mut ws_tx, mut ws_rx) = ws_stream.split();

    let tcp_to_ws = tokio::spawn(async move {
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            match tcp_read.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if ws_tx
                        .send(TgMessage::Binary(buf[..n].to_vec()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
    });

    let ws_to_tcp = tokio::spawn(async move {
        while let Some(Ok(msg)) = ws_rx.next().await {
            match msg {
                TgMessage::Binary(data) => {
                    if tcp_write.write_all(&data).await.is_err() {
                        break;
                    }
                }
                TgMessage::Close(_) => break,
                _ => {}
            }
        }
    });

    tokio::select! {
        _ = tcp_to_ws => {},
        _ = ws_to_tcp => {},
    }
}

pub fn stop_port_forward(id: &str) -> bool {
    if let Ok(mut map) = ACTIVE_FORWARDS.lock() {
        if let Some(entry) = map.remove(id) {
            let _ = entry.stop_tx.send(true);
            return true;
        }
    }
    false
}

pub fn list_port_forwards() -> Vec<ForwardRuleInfo> {
    let mut items: Vec<ForwardRuleInfo> = ACTIVE_FORWARDS
        .lock()
        .map(|m| m.values().map(|v| v.info.clone()).collect())
        .unwrap_or_default();
    items.sort_by_key(|a| (a.local_port, a.remote_port));
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_tunnel_ws_url_with_port_and_token() {
        assert_eq!(
            build_tunnel_ws_url("ws://100.64.0.2:1422/ws", 3000, Some("niocm_abc")),
            "ws://100.64.0.2:1422/ws/tunnel?port=3000&token=niocm_abc"
        );
        assert_eq!(
            build_tunnel_ws_url("wss://demo.up.railway.app/ws?token=old", 5173, None),
            "wss://demo.up.railway.app/ws/tunnel?port=5173"
        );
    }
}
