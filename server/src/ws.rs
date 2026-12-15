use crate::pty::{PtyManager, SubMsg};
use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::{mpsc, Mutex};

#[derive(Debug, Deserialize)]
pub struct WsRequest {
    pub id: u64,
    pub command: String,
    pub args: Option<Value>,
}

#[derive(Debug, Serialize)]
pub struct WsReply {
    pub id: u64,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct WsEvent {
    pub event: String,
    pub payload: Value,
}

pub async fn handle_socket_with_scope(
    socket: WebSocket,
    pty_manager: Arc<Mutex<PtyManager>>,
    share_scope: Option<crate::share::ShareScope>,
) {
    let (mut ws_sender, mut ws_receiver) = socket.split();

    // Internal channel for messages destined for the client (replies, events, pty streams)
    let (tx, mut rx) = mpsc::channel::<String>(512);

    // Forwarding task: rx -> ws_sender
    let forward_task = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if ws_sender.send(Message::Text(msg)).await.is_err() {
                break;
            }
        }
    });

    let client_sessions = Arc::new(Mutex::new(Vec::<String>::new()));

    while let Some(Ok(msg)) = ws_receiver.next().await {
        if let Message::Text(text) = msg {
            let req: Result<WsRequest, _> = serde_json::from_str(&text);
            match req {
                Ok(req) => {
                    let pty_ref = pty_manager.clone();
                    let tx_ref = tx.clone();
                    let sessions_ref = client_sessions.clone();
                    let scope_ref = share_scope.clone();

                    tokio::spawn(async move {
                        let res = if let Some(scope) = scope_ref {
                            let req_sid = req
                                .args
                                .as_ref()
                                .and_then(|a| a.get("sessionId").or_else(|| a.get("session_id")))
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            let allowed = req_sid == scope.session_id
                                && matches!(
                                    req.command.as_str(),
                                    "pty_attach" | "pty_write" | "pty_resize"
                                )
                                && (!scope.read_only || req.command == "pty_attach");
                            if !allowed {
                                Err("Forbidden: scoped share session".to_string())
                            } else {
                                handle_command(
                                    req.command.as_str(),
                                    req.args,
                                    pty_ref,
                                    tx_ref.clone(),
                                    sessions_ref,
                                )
                                .await
                            }
                        } else {
                            handle_command(
                                req.command.as_str(),
                                req.args,
                                pty_ref,
                                tx_ref.clone(),
                                sessions_ref,
                            )
                            .await
                        };
                        let reply = match res {
                            Ok(val) => WsReply {
                                id: req.id,
                                ok: true,
                                result: Some(val),
                                error: None,
                            },
                            Err(err) => WsReply {
                                id: req.id,
                                ok: false,
                                result: None,
                                error: Some(err),
                            },
                        };
                        if let Ok(json_str) = serde_json::to_string(&reply) {
                            let _ = tx_ref.send(json_str).await;
                        }
                    });
                }
                Err(err) => {
                    let err_reply = json!({
                        "id": 0,
                        "ok": false,
                        "error": format!("Invalid JSON request: {}", err)
                    });
                    let _ = tx.send(err_reply.to_string()).await;
                }
            }
        } else if let Message::Close(_) = msg {
            break;
        }
    }

    // Clean up sessions spawned by this connection
    let sessions_to_kill = {
        let s = client_sessions.lock().await;
        s.clone()
    };
    {
        let mut mgr = pty_manager.lock().await;
        for sid in sessions_to_kill {
            let _ = mgr.kill(&sid);
        }
    }

    forward_task.abort();
}

fn process_cwd(pid: u32) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_link(format!("/proc/{pid}/cwd"))
            .ok()
            .map(|path| path.to_string_lossy().into_owned())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        None
    }
}

fn spawn_pty_subscriber(
    sid_clone: String,
    cwd_pid: u32,
    mut sub_rx: mpsc::Receiver<SubMsg>,
    tx_clone: mpsc::Sender<String>,
) {
    tokio::spawn(async move {
        let mut cwd_poll = tokio::time::interval(std::time::Duration::from_millis(350));
        cwd_poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut last_cwd = process_cwd(cwd_pid);
        loop {
            tokio::select! {
                _ = cwd_poll.tick() => {
                    if let Some(cwd) = process_cwd(cwd_pid) {
                        if last_cwd.as_deref() != Some(cwd.as_str()) {
                            last_cwd = Some(cwd.clone());
                            let ev = WsEvent {
                                event: "pty_cwd".to_string(),
                                payload: json!({"sessionId": sid_clone, "cwd": cwd}),
                            };
                            if let Ok(json_str) = serde_json::to_string(&ev) {
                                if tx_clone.send(json_str).await.is_err() { break; }
                            }
                        }
                    }
                }
                msg = sub_rx.recv() => {
                    let Some(msg) = msg else { break; };
                    match msg {
                        SubMsg::Out { from, data } => {
                            let text = String::from_utf8_lossy(&data).to_string();
                            let ev = WsEvent {
                                event: "pty_output".to_string(),
                                payload: json!({
                                    "sessionId": sid_clone,
                                    "from": from,
                                    "data": text
                                }),
                            };
                            if let Ok(json_str) = serde_json::to_string(&ev) {
                                if tx_clone.send(json_str).await.is_err() {
                                    break;
                                }
                            }
                        }
                        SubMsg::Exit { code } => {
                            let ev = WsEvent {
                                event: "pty_exit".to_string(),
                                payload: json!({
                                    "sessionId": sid_clone,
                                    "code": code
                                }),
                            };
                            if let Ok(json_str) = serde_json::to_string(&ev) {
                                let _ = tx_clone.send(json_str).await;
                            }
                            break;
                        }
                    }
                }
            }
        }
    });
}

async fn handle_command(
    cmd: &str,
    args: Option<Value>,
    pty_manager: Arc<Mutex<PtyManager>>,
    client_tx: mpsc::Sender<String>,
    client_sessions: Arc<Mutex<Vec<String>>>,
) -> Result<Value, String> {
    let args = args.unwrap_or(Value::Null);

    match cmd {
        "pty_spawn" => {
            let session_id = args["sessionId"]
                .as_str()
                .ok_or("Missing sessionId")?
                .to_string();
            let shell = args["shell"].as_str().map(|s| s.to_string());
            let raw_args = args["args"].as_array().map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect::<Vec<String>>()
            });
            let cwd = args["cwd"].as_str().map(|s| s.to_string());
            let cols = args["cols"].as_u64().unwrap_or(80) as u32;
            let rows = args["rows"].as_u64().unwrap_or(24) as u32;
            let env = args["env"].as_object().map(|obj| {
                obj.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                    .collect::<std::collections::HashMap<String, String>>()
            });

            let (sub_tx, sub_rx) = mpsc::channel::<SubMsg>(128);

            let res = {
                let mut mgr = pty_manager.lock().await;
                mgr.spawn_with_env(
                    session_id.clone(),
                    crate::pty::PtySpawnOptions {
                        shell,
                        args: raw_args,
                        cwd,
                        cols,
                        rows,
                        env,
                    },
                )?
            };

            // Attach subscriber
            {
                let mgr = pty_manager.lock().await;
                let _ = mgr.attach(&session_id, sub_tx, 0);
            }

            client_sessions.lock().await.push(session_id.clone());
            spawn_pty_subscriber(session_id, res.pid, sub_rx, client_tx);

            Ok(json!({
                "sessionId": res.id,
                "pid": res.pid
            }))
        }
        "pty_attach" => {
            let session_id = args["sessionId"]
                .as_str()
                .or_else(|| args["session_id"].as_str())
                .ok_or("Missing sessionId")?
                .to_string();
            let from = args["from"].as_u64().unwrap_or(0);
            let (sub_tx, sub_rx) = mpsc::channel::<SubMsg>(256);
            let attach_info = {
                let mgr = pty_manager.lock().await;
                mgr.attach(&session_id, sub_tx, from)?
            };
            spawn_pty_subscriber(session_id.clone(), attach_info.pid, sub_rx, client_tx);
            Ok(json!({
                "sessionId": session_id,
                "pid": attach_info.pid,
                "from": attach_info.from,
                "end": attach_info.end,
            }))
        }
        "pty_write" => {
            let session_id = args["sessionId"].as_str().ok_or("Missing sessionId")?;
            let data = args["data"].as_str().ok_or("Missing data")?;
            let mut mgr = pty_manager.lock().await;
            mgr.write(session_id, data)?;
            Ok(json!({ "status": "ok" }))
        }
        "pty_resize" => {
            let session_id = args["sessionId"].as_str().ok_or("Missing sessionId")?;
            let cols = args["cols"].as_u64().unwrap_or(80) as u32;
            let rows = args["rows"].as_u64().unwrap_or(24) as u32;
            let mut mgr = pty_manager.lock().await;
            mgr.resize(session_id, cols, rows)?;
            Ok(json!({ "status": "ok" }))
        }
        "pty_kill" => {
            let session_id = args["sessionId"].as_str().ok_or("Missing sessionId")?;
            let mut mgr = pty_manager.lock().await;
            mgr.kill(session_id)?;
            Ok(json!({ "status": "ok" }))
        }
        "get_system_info" => {
            let os = std::env::consts::OS;
            let arch = std::env::consts::ARCH;
            let has_nio = crate::nio_setup::find_nio_binary().is_some();
            let has_niodb = which_command("niodb") || which_command("nio-db");
            let has_niojs = which_command("nio-js");

            Ok(json!({
                "os": os,
                "arch": arch,
                "tools": {
                    "nio": has_nio,
                    "nioDb": has_niodb,
                    "nioJs": has_niojs
                }
            }))
        }
        "ping" => Ok(json!({ "pong": true })),
        "get_desk_info" => Ok(crate::desk::desk_info_json(crate::desk::server_port())),
        "port_forward_start" => {
            let desk_id = args["deskId"].as_str().unwrap_or("remote").to_string();
            let remote_url = args["remoteUrl"]
                .as_str()
                .ok_or("Missing remoteUrl")?
                .to_string();
            let token = args["token"].as_str().map(str::to_string);
            let remote_port = args["remotePort"]
                .as_u64()
                .and_then(|p| u16::try_from(p).ok())
                .ok_or("Invalid remotePort")?;
            let local_port = args["localPort"]
                .as_u64()
                .and_then(|p| u16::try_from(p).ok())
                .ok_or("Invalid localPort")?;
            let info = crate::tunnel::start_port_forward(
                desk_id,
                remote_url,
                token,
                remote_port,
                local_port,
            )
            .await?;
            Ok(json!({ "forward": info }))
        }
        "port_forward_stop" => {
            let id = args["id"].as_str().ok_or("Missing id")?;
            let stopped = crate::tunnel::stop_port_forward(id);
            Ok(json!({ "status": if stopped { "stopped" } else { "not_found" } }))
        }
        "port_forward_list" => Ok(json!({ "forwards": crate::tunnel::list_port_forwards() })),
        "save_handoff" => {
            let from_agent = args["fromAgent"].as_str().unwrap_or("unknown").to_string();
            let to_agent = args["toAgent"].as_str().unwrap_or("unknown").to_string();
            let cwd = args["cwd"].as_str().unwrap_or("~").to_string();
            let context = args["context"].as_str().unwrap_or("").to_string();
            let data_id = args["dataId"].as_str().map(str::to_string);
            let record = crate::handoff::save_handoff(data_id, from_agent, to_agent, cwd, context);
            Ok(json!({
                "data_id": record.data_id,
                "mcp_url": crate::handoff::mcp_url()
            }))
        }
        "list_handoffs" => {
            let limit = args["limit"].as_u64().unwrap_or(20) as usize;
            Ok(json!({ "handoffs": crate::handoff::list_handoffs(limit) }))
        }
        "send_alert_webhook" => {
            let url = args["url"].as_str().ok_or("Missing webhook url")?;
            let format = args["format"].as_str().unwrap_or("generic");
            let event = args["event"].as_str().unwrap_or("alert");
            let title = args["title"].as_str().unwrap_or("NioCM Alert");
            let message = args["message"].as_str().unwrap_or("");
            let pane = args["pane"].as_str().unwrap_or("unknown");
            let desk = args["desk"].as_str().unwrap_or("local");
            crate::alerts::send_webhook(url, format, event, title, message, pane, desk).await?;
            Ok(json!({ "status": "sent" }))
        }
        "run_pipeline_command" => {
            let command = args["command"].as_str().ok_or("Missing command")?;
            let cwd = args["cwd"].as_str().unwrap_or("~");
            let timeout_secs = args["timeoutSecs"].as_u64().unwrap_or(120);
            let (ok, exit_code, output, duration_ms) =
                crate::cron::run_oneshot_command(command, cwd, timeout_secs).await?;
            Ok(json!({
                "ok": ok,
                "exit_code": exit_code,
                "output": output,
                "duration_ms": duration_ms,
            }))
        }
        "list_dirs" => {
            let raw_path = args["path"].as_str().unwrap_or("~");
            let path = expand_tilde(raw_path);
            let mut dirs = vec![];

            if path != "/" {
                dirs.push("..".to_string());
            }

            if let Ok(entries) = std::fs::read_dir(&path) {
                for entry in entries.filter_map(Result::ok) {
                    if let Ok(ft) = entry.file_type() {
                        if ft.is_dir() {
                            dirs.push(entry.file_name().to_string_lossy().to_string());
                        }
                    }
                }
            }
            dirs.sort();
            Ok(json!({ "dirs": dirs, "current": path }))
        }
        "list_files" => {
            let raw_path = args["path"].as_str().unwrap_or("~");
            let path = expand_tilde(raw_path);
            let mut dirs = vec![];
            let mut files = vec![];

            if path != "/" {
                dirs.push("..".to_string());
            }

            if let Ok(entries) = std::fs::read_dir(&path) {
                for entry in entries.filter_map(Result::ok) {
                    if let Ok(ft) = entry.file_type() {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if ft.is_dir() {
                            dirs.push(name);
                        } else if ft.is_file() {
                            files.push(name);
                        }
                    }
                }
            }
            dirs.sort();
            files.sort();
            Ok(json!({ "dirs": dirs, "files": files, "current": path }))
        }
        "read_file" => {
            let raw_path = args["path"].as_str().ok_or("Missing path")?;
            let path = expand_tilde(raw_path);
            let meta =
                std::fs::metadata(&path).map_err(|e| format!("Cannot stat '{path}': {e}"))?;
            if meta.len() > 2 * 1024 * 1024 {
                return Err("File exceeds 2 MiB editor limit".to_string());
            }
            let content = std::fs::read_to_string(&path)
                .map_err(|e| format!("Cannot read '{path}' as UTF-8 text: {e}"))?;
            Ok(json!({ "path": path, "content": content }))
        }
        "write_file" => {
            let raw_path = args["path"].as_str().ok_or("Missing path")?;
            let path = expand_tilde(raw_path);
            let content = args["content"].as_str().ok_or("Missing content")?;
            std::fs::write(&path, content).map_err(|e| format!("Failed to write '{path}': {e}"))?;
            Ok(json!({ "status": "ok", "path": path, "bytes": content.len() }))
        }
        _ => Err(format!("Unknown command: {}", cmd)),
    }
}

fn expand_tilde(raw: &str) -> String {
    if raw == "~" || raw.starts_with("~/") || raw.starts_with("~\\") {
        if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
            return raw.replacen('~', &home, 1);
        }
    }
    raw.to_string()
}

fn which_command(cmd: &str) -> bool {
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            let full = dir.join(cmd);
            if full.is_file() {
                return true;
            }
            #[cfg(windows)]
            {
                let exe = dir.join(format!("{}.exe", cmd));
                if exe.is_file() {
                    return true;
                }
            }
        }
    }
    false
}
