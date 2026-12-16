mod agents;
mod alerts;
mod apps;
mod assemble;
mod bakeoff;
mod checkpoints;
mod clipboard;
mod cron;
mod desk;
mod discovery;
mod doctor;
mod files;
mod fleet;
mod gpu;
mod handoff;
mod history;
mod inspector;
mod launcher;
mod memory;
mod nio_setup;
mod pty;
mod sandbox;
mod share;
mod snippets;
mod storage;
mod toolpacks;
mod tunnel;
mod vault;
mod worktree;
mod ws;

use axum::{
    extract::{ws::WebSocketUpgrade, Path as AxumPath, Query, State},
    http::{header, HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Json, Response},
    routing::{get, post},
    Router,
};
use pty::PtyManager;
use rust_embed::RustEmbed;
use serde_json::json;
use std::{net::SocketAddr, path::PathBuf, sync::Arc};
use tokio::sync::Mutex;
use tower_http::{
    cors::{Any, CorsLayer},
    services::ServeDir,
    trace::TraceLayer,
};

#[derive(RustEmbed)]
#[folder = "../web/dist/"]
struct EmbeddedAssets;

#[derive(Clone)]
struct AppState {
    pty_manager: Arc<Mutex<PtyManager>>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("niocm {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!(
            "{}",
            concat!(
                "niocm ",
                env!("CARGO_PKG_VERSION"),
                " — The Agentic Terminal Daemon\n\n",
                "USAGE:\n",
                "    niocm [OPTIONS]\n\n",
                "OPTIONS:\n",
                "    --port, -p <port>  Port to bind to (default 1422 or PORT env)\n",
                "    --host, -H <host>  Host to bind to (default 0.0.0.0 or HOST env)\n",
                "    --token <secret>   Require bearer/query token auth (or NIOCM_TOKEN env)\n",
                "    --pair             Print Multi-Desk pairing URL & token and exit\n",
                "    --relay            Start built-in cloudflared quick-tunnel relay\n",
                "    --doctor           Run environment & subsystem diagnostics and exit\n",
                "    --version, -V      Print version and exit\n",
                "    --help, -h         Print this help\n\n",
                "ENVIRONMENT:\n",
                "    PORT               Port to bind to (auto-detected on Railway & Koyeb)\n",
                "    HOST               Host to bind to (default 0.0.0.0)\n",
                "    NIOCM_TOKEN        Optional auth token for remote Multi-Desk connections\n",
                "    NIOCM_STATIC_DIR   Override static files directory\n",
            )
        );
        return Ok(());
    }

    let mut port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(1422);

    let mut host = std::env::var("HOST").unwrap_or_else(|_| "0.0.0.0".to_string());
    let mut token = std::env::var("NIOCM_TOKEN").ok();
    let mut pair_mode = false;
    let mut doctor_mode = false;
    let mut relay_mode = false;

    // CLI flags override
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--port" | "-p" => {
                if let Some(val) = args.get(i + 1) {
                    if let Ok(p) = val.parse() {
                        port = p;
                    }
                    i += 1;
                }
            }
            "--host" | "-H" => {
                if let Some(val) = args.get(i + 1) {
                    host = val.clone();
                    i += 1;
                }
            }
            "--token" => {
                if let Some(val) = args.get(i + 1) {
                    token = Some(val.clone());
                    i += 1;
                }
            }
            "--pair" => {
                pair_mode = true;
            }
            "--doctor" => {
                doctor_mode = true;
            }
            "--relay" => {
                relay_mode = true;
            }
            _ => {}
        }
        i += 1;
    }

    if pair_mode {
        desk::print_pair_info(port, token);
        return Ok(());
    }

    if doctor_mode {
        let code = doctor::print_doctor_report(token.as_deref());
        std::process::exit(code);
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "niocm=info,tower_http=info".into()),
        )
        .init();

    let pty_manager = Arc::new(Mutex::new(PtyManager::new()));
    handoff::set_server_port(port);
    desk::set_server_port(port);
    desk::set_auth_token(token);
    let state = AppState {
        pty_manager: pty_manager.clone(),
    };
    cron::start_cron_scheduler();
    discovery::start_discovery_service();
    if relay_mode {
        desk::start_relay_tunnel(port);
    }

    // Clean shutdown handler for SIGINT/Ctrl+C
    {
        let pty_ref = pty_manager.clone();
        tokio::spawn(async move {
            tokio::signal::ctrl_c()
                .await
                .expect("Failed to listen for Ctrl+C");
            tracing::info!("Received shutdown signal. Reaping all PTY sessions...");
            let mut mgr = pty_ref.lock().await;
            mgr.kill_all();
            drop(mgr);
            sandbox::reap_all_sandboxes().await;
            std::process::exit(0);
        });
    }

    // Detect web dist directory:
    // 1. Env var NIOCM_STATIC_DIR
    // 2. Current dir: ./web/dist
    // 3. Relative to executable: ../web/dist
    let dist_dir = std::env::var("NIOCM_STATIC_DIR")
        .ok()
        .map(PathBuf::from)
        .or_else(|| {
            if PathBuf::from("web/dist").is_dir() {
                Some(PathBuf::from("web/dist"))
            } else if PathBuf::from("../web/dist").is_dir() {
                Some(PathBuf::from("../web/dist"))
            } else {
                None
            }
        });

    let router = build_router(state, dist_dir);

    let addr: SocketAddr = format!("{}:{}", host, port)
        .parse()
        .unwrap_or_else(|_| SocketAddr::from(([0, 0, 0, 0], port)));

    let display_host = if host == "0.0.0.0" {
        "localhost"
    } else {
        &host
    };
    println!("┌────────────────────────────────────────────────────────┐");
    println!("│                                                        │");
    println!("│  🚀 NioCM — The Agentic Terminal Daemon               │");
    println!("│                                                        │");
    println!(
        "│  ➜ Local UI:    http://{}:{:<5}                 │",
        display_host, port
    );
    println!(
        "│  ➜ WebSocket:   ws://{}:{}/ws{:<4}              │",
        display_host, port, ""
    );
    println!("│  ➜ Core Agent:  NioAI (nio)                            │");
    println!("│                                                        │");
    println!("└────────────────────────────────────────────────────────┘");

    let listener = tokio::net::TcpListener::bind(addr).await?;
    // Agent installation may need network access. Serve the UI and health
    // endpoint while it runs so fresh installations can start immediately.
    tokio::spawn(async {
        nio_setup::ensure_nio_binary().await;
    });
    axum::serve(listener, router).await?;

    Ok(())
}

fn build_router(state: AppState, dist_dir: Option<PathBuf>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    Router::new()
        .route("/ws", get(ws_handler))
        .route("/ws/tunnel", get(tunnel::ws_tunnel_handler))
        .route("/ws/app-stream", get(apps::ws_app_stream_handler))
        .route("/mcp", post(mcp_auth_handler))
        .route("/api/handoff/:id", get(handoff_auth_handler))
        .route("/api/desk/info", get(desk::desk_info_handler))
        .route("/api/desk/pair", get(desk::desk_pair_handler))
        .route("/api/desk/telemetry", get(desk::desk_telemetry_handler))
        .route("/api/discovery/beacon", get(discovery::beacon_handler))
        .route(
            "/api/discovery/config",
            get(discovery::get_config_handler).post(discovery::set_config_handler),
        )
        .route("/api/discovery/peers", get(discovery::list_peers_handler))
        .route(
            "/api/discovery/request",
            post(discovery::request_pair_handler),
        )
        .route(
            "/api/discovery/request/:id",
            get(discovery::poll_pair_handler),
        )
        .route(
            "/api/discovery/pending",
            get(discovery::pending_pairs_handler),
        )
        .route(
            "/api/discovery/respond",
            post(discovery::respond_pair_handler),
        )
        .route(
            "/api/clipboard",
            get(clipboard::list_clipboard_handler)
                .post(clipboard::push_clipboard_handler)
                .delete(clipboard::clear_clipboard_handler),
        )
        .route(
            "/api/sandboxes",
            get(sandbox::list_sandboxes_handler).post(sandbox::create_sandbox_handler),
        )
        .route(
            "/api/sandboxes/:id",
            axum::routing::delete(sandbox::destroy_sandbox_handler),
        )
        .route("/api/diagnostics", get(doctor::diagnostics_handler))
        .route("/api/agents/status", get(agents::agents_status_handler))
        .route("/api/gpu/info", get(gpu::gpu_info_handler))
        .route(
            "/api/gpu/config",
            get(gpu::get_gpu_config_handler).post(gpu::set_gpu_config_handler),
        )
        .route("/api/gpu/hub", get(gpu::gpu_hub_handler))
        .route(
            "/api/assemble/runs",
            get(assemble::list_assemble_runs_handler).post(assemble::create_assemble_run_handler),
        )
        .route(
            "/api/assemble/runs/:id/stage",
            post(assemble::update_assemble_stage_handler),
        )
        .route(
            "/api/assemble/runs/:id/abort",
            post(assemble::abort_assemble_run_handler),
        )
        .route(
            "/api/bakeoff/runs",
            get(bakeoff::list_bakeoff_runs_handler).post(bakeoff::create_bakeoff_handler),
        )
        .route(
            "/api/bakeoff/runs/:id/compare",
            get(bakeoff::compare_bakeoff_handler),
        )
        .route(
            "/api/bakeoff/runs/:id/pick",
            post(bakeoff::pick_winner_handler),
        )
        .route(
            "/api/bakeoff/runs/:id/discard",
            post(bakeoff::discard_bakeoff_handler),
        )
        .route(
            "/api/checkpoints",
            get(checkpoints::list_checkpoints_handler).post(checkpoints::create_checkpoint_handler),
        )
        .route(
            "/api/checkpoints/:id/restore",
            post(checkpoints::restore_checkpoint_handler),
        )
        .route(
            "/api/checkpoints/:id",
            axum::routing::delete(checkpoints::delete_checkpoint_handler),
        )
        .route("/api/fleet/probe", get(fleet::probe_handler))
        .route("/api/fleet/exec", post(fleet::exec_handler))
        .route("/api/fleet/exec/:id", get(fleet::exec_status_handler))
        .route("/api/fleet/exec/:id/abort", post(fleet::exec_abort_handler))
        .route(
            "/api/fleet/runs",
            get(fleet::list_runs_handler).post(fleet::save_run_handler),
        )
        .route("/api/fleet/shards/plan", post(fleet::plan_shards_handler))
        .route("/api/fleet/report/parse", post(fleet::parse_report_handler))
        .route(
            "/api/fleet/artifacts/collect",
            post(fleet::collect_artifacts_handler),
        )
        .route(
            "/api/fleet/artifacts/list",
            get(fleet::list_artifacts_handler),
        )
        .route(
            "/api/fleet/artifacts/download",
            get(fleet::download_artifact_handler),
        )
        .route(
            "/api/fleet/metrics/aggregate",
            post(fleet::aggregate_metrics_handler),
        )
        .route(
            "/api/fleet/retention/prune",
            post(fleet::prune_retention_handler),
        )
        .route("/api/fleet/circuit", get(fleet::circuit_status_handler))
        .route(
            "/api/fleet/circuit/reset",
            post(fleet::circuit_reset_handler),
        )
        .route("/api/relay/status", get(desk::relay_status_handler))
        .route("/api/relay/toggle", post(desk::relay_toggle_handler))
        .route(
            "/api/apps/config",
            get(apps::get_config_handler).post(apps::set_config_handler),
        )
        .route("/api/apps/installed", get(apps::list_installed_handler))
        .route("/api/apps/windows", get(apps::list_windows_handler))
        .route("/api/apps/launch", post(apps::launch_app_handler))
        .route("/api/apps/control", post(apps::control_window_handler))
        .route(
            "/api/apps/windows/:id/snapshot",
            get(apps::snapshot_window_handler),
        )
        .route(
            "/api/apps/windows/:id/input",
            post(apps::input_window_handler),
        )
        .route(
            "/api/toolpacks",
            get(toolpacks::list_toolpacks_handler).post(toolpacks::save_toolpack_handler),
        )
        .route(
            "/api/vault",
            get(vault::list_vault_handler).post(vault::save_vault_handler),
        )
        .route("/api/vault/apply", post(vault::apply_vault_handler))
        .route(
            "/api/vault/:project",
            axum::routing::delete(vault::delete_vault_handler),
        )
        .route(
            "/api/worktrees",
            get(worktree::list_worktrees_handler)
                .post(worktree::create_worktree_handler)
                .delete(worktree::remove_worktree_handler),
        )
        .route("/api/git/diff", get(worktree::git_diff_handler))
        .route("/api/git/stage", post(worktree::git_stage_handler))
        .route(
            "/api/git/apply-hunk",
            post(worktree::git_apply_hunk_handler),
        )
        .route(
            "/api/git/patch-export",
            get(worktree::git_patch_export_handler),
        )
        .route(
            "/api/git/patch-apply",
            post(worktree::git_patch_apply_handler),
        )
        .route(
            "/api/snippets",
            get(snippets::list_snippets_handler).post(snippets::save_snippet_handler),
        )
        .route(
            "/api/snippets/:id",
            axum::routing::delete(snippets::delete_snippet_handler),
        )
        .route("/api/context/read", get(snippets::read_context_handler))
        .route(
            "/api/context/generate",
            post(snippets::generate_context_handler),
        )
        .route(
            "/api/cron",
            get(cron::list_cron_handler).post(cron::create_cron_handler),
        )
        .route("/api/cron/:id/run", post(cron::run_cron_handler))
        .route("/api/cron/:id/toggle", post(cron::toggle_cron_handler))
        .route(
            "/api/cron/:id",
            axum::routing::delete(cron::delete_cron_handler),
        )
        .route(
            "/api/memory/config",
            get(memory::get_config_handler).post(memory::set_config_handler),
        )
        .route(
            "/api/alerts/config",
            get(alerts::get_alert_config_handler).post(alerts::set_alert_config_handler),
        )
        .route(
            "/api/memory",
            get(memory::list_memory_handler).post(memory::save_memory_handler),
        )
        .route(
            "/api/memory/:id",
            axum::routing::delete(memory::delete_memory_handler),
        )
        .route("/api/memory/recall", post(memory::recall_memory_handler))
        .route("/api/memory/capture", post(memory::capture_pane_handler))
        .route("/api/ssh/hosts", get(desk::ssh_hosts_handler))
        .route(
            "/api/history",
            get(history::list_history_handler)
                .post(history::record_history_handler)
                .delete(history::clear_history_handler),
        )
        .route("/api/files/tree", get(files::list_file_tree_handler))
        .route("/api/files/create", post(files::create_file_handler))
        .route("/api/files/rename", post(files::rename_file_handler))
        .route("/api/files/delete", post(files::delete_file_handler))
        .route("/api/files/search", post(files::search_files_handler))
        .route("/api/files/replace", post(files::replace_files_handler))
        .route("/api/inspector/overview", get(inspector::overview_handler))
        .route("/api/inspector/kill", post(inspector::kill_process_handler))
        .route("/api/inspector/log-tail", get(inspector::log_tail_handler))
        .route("/api/launcher/discover", get(launcher::discover_handler))
        .route("/api/launcher/compose", post(launcher::compose_handler))
        .route("/api/git/status", get(worktree::git_status_handler))
        .route("/api/git/file-diff", get(worktree::git_file_diff_handler))
        .route("/api/git/branches", get(worktree::git_branches_handler))
        .route("/api/git/checkout", post(worktree::git_checkout_handler))
        .route("/api/git/sync", post(worktree::git_sync_handler))
        .route("/api/git/discard", post(worktree::git_discard_handler))
        .route("/api/git/compare", get(worktree::git_compare_handler))
        .route(
            "/api/git/draft-commit",
            post(worktree::git_draft_commit_handler),
        )
        .route("/api/git/commit", post(worktree::git_commit_handler))
        .route(
            "/api/files",
            get(files::download_file_handler)
                .post(files::upload_file_handler)
                .layer(axum::extract::DefaultBodyLimit::max(50 * 1024 * 1024)),
        )
        .route("/api/panes/status", get(panes_status_handler))
        .route(
            "/api/snapshots",
            get(snapshots_list_handler).post(snapshots_save_handler),
        )
        .route(
            "/api/storage/config",
            get(storage::get_config_handler).post(storage::set_config_handler),
        )
        .route(
            "/api/storage/hub",
            get(storage::get_hub_handler).post(storage::set_hub_handler),
        )
        .route("/api/storage/list", get(storage::list_handler))
        .route("/api/storage/mkdir", post(storage::mkdir_handler))
        .route(
            "/api/storage/upload",
            post(storage::upload_handler)
                .layer(axum::extract::DefaultBodyLimit::max(512 * 1024 * 1024)),
        )
        .route("/api/storage/download", get(storage::download_handler))
        .route(
            "/api/storage",
            axum::routing::delete(storage::delete_handler),
        )
        .route(
            "/webdav",
            axum::routing::any(storage::webdav_root_handler)
                .layer(axum::extract::DefaultBodyLimit::max(512 * 1024 * 1024)),
        )
        .route(
            "/webdav/*path",
            axum::routing::any(storage::webdav_path_handler)
                .layer(axum::extract::DefaultBodyLimit::max(512 * 1024 * 1024)),
        )
        .route(
            "/api/shares",
            get(share::list_shares_handler).post(share::create_share_handler),
        )
        .route(
            "/api/shares/:id",
            axum::routing::delete(share::revoke_share_handler),
        )
        .route("/api/share/info", get(share::share_info_handler))
        .route("/health", get(health_handler))
        .route("/shutdown", post(shutdown_handler))
        .fallback(move |uri: Uri| {
            let dist_opt = dist_dir.clone();
            async move {
                if let Some(ref d) = dist_opt {
                    let service = ServeDir::new(d);
                    use tower::ServiceExt;
                    let req = axum::http::Request::builder()
                        .uri(uri.clone())
                        .body(axum::body::Body::empty())
                        .unwrap();
                    let res = service.oneshot(req).await.unwrap();
                    if res.status() != StatusCode::NOT_FOUND {
                        return res.into_response();
                    }
                }
                serve_embedded(uri).await
            }
        })
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn serve_embedded(uri: Uri) -> Response {
    let raw_path = uri.path().trim_start_matches('/');
    let path = if raw_path.is_empty() {
        "index.html"
    } else {
        raw_path
    };

    if let Some(content) = EmbeddedAssets::get(path) {
        let mime = mime_guess::from_path(path).first_or_octet_stream();
        return ([(header::CONTENT_TYPE, mime.as_ref())], content.data).into_response();
    }

    // SPA fallback
    if let Some(content) = EmbeddedAssets::get("index.html") {
        let mime = mime_guess::from_path("index.html").first_or_octet_stream();
        return ([(header::CONTENT_TYPE, mime.as_ref())], content.data).into_response();
    }

    (StatusCode::NOT_FOUND, "Not Found").into_response()
}

#[derive(Debug, serde::Deserialize)]
struct WsQuery {
    token: Option<String>,
    st: Option<String>,
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    headers: HeaderMap,
    Query(query): Query<WsQuery>,
    State(state): State<AppState>,
) -> Response {
    let token_q = desk::TokenQuery {
        token: query.token.clone(),
    };
    if desk::is_authorized(&headers, Some(&token_q)) {
        return ws.on_upgrade(move |socket| {
            ws::handle_socket_with_scope(socket, state.pty_manager, None)
        });
    }
    if let Some(scope) = share::validate_share_token(query.st.as_deref().or(query.token.as_deref()))
    {
        return ws.on_upgrade(move |socket| {
            ws::handle_socket_with_scope(socket, state.pty_manager, Some(scope))
        });
    }
    desk::unauthorized_response()
}

async fn mcp_auth_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    body: Json<serde_json::Value>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    handoff::mcp_handler(state.pty_manager, body)
        .await
        .into_response()
}

async fn handoff_auth_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    path: AxumPath<String>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    handoff::get_handoff_http(path).await.into_response()
}

async fn panes_status_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let mgr = state.pty_manager.lock().await;
    Json(serde_json::json!({ "ok": true, "panes": mgr.list_sessions() })).into_response()
}

async fn snapshots_list_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    Json(serde_json::json!({ "ok": true, "snapshots": pty::load_snapshots() })).into_response()
}

async fn snapshots_save_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let mgr = state.pty_manager.lock().await;
    let snapshots = mgr.save_snapshots();
    Json(serde_json::json!({ "ok": true, "snapshots": snapshots })).into_response()
}

async fn health_handler() -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "app": "NioCM",
        "version": env!("CARGO_PKG_VERSION"),
        "hostname": desk::local_hostname(),
        "auth_required": desk::auth_required()
    }))
}

/// Graceful shutdown, used by the desktop app so every PTY session is reaped
/// before the daemon exits.
async fn shutdown_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    State(state): State<AppState>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    tokio::spawn(async move {
        // Give the response time to flush before killing the process.
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        tracing::info!("Shutdown requested. Reaping all PTY sessions...");
        let mut mgr = state.pty_manager.lock().await;
        mgr.kill_all();
        drop(mgr);
        sandbox::reap_all_sandboxes().await;
        std::process::exit(0);
    });
    Json(json!({ "status": "shutting_down" })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    fn test_app() -> Router {
        desk::set_auth_token(Some("niocm_router_test_token".to_string()));
        let state = AppState {
            pty_manager: Arc::new(Mutex::new(PtyManager::new())),
        };
        build_router(state, None)
    }

    #[tokio::test]
    async fn health_and_auth_matrix_on_live_router() {
        let app = test_app();

        // /health is intentionally unauthenticated for readiness probes
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        // Protected endpoints must reject missing or wrong bearer tokens
        for path in [
            "/api/history",
            "/api/files/tree",
            "/api/ssh/hosts",
            "/api/panes/status",
            "/api/snapshots",
            "/api/desk/pair",
            "/api/agents/status",
            "/api/gpu/info",
            "/api/gpu/config",
            "/api/gpu/hub",
            "/api/assemble/runs",
            "/api/bakeoff/runs",
            "/api/checkpoints",
            "/api/fleet/probe",
            "/api/fleet/runs",
            "/api/fleet/artifacts/list",
            "/api/fleet/circuit",
            "/api/relay/status",
            "/api/apps/config",
            "/api/git/status",
            "/api/git/branches",
            "/api/git/compare",
            "/api/git/patch-export?cwd=.",
            "/api/inspector/overview",
            "/api/launcher/discover",
        ] {
            let unauth = app
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(
                unauth.status(),
                StatusCode::UNAUTHORIZED,
                "expected 401 for unauthenticated GET {path}"
            );

            let authed = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(path)
                        .header("authorization", "Bearer niocm_router_test_token")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                authed.status(),
                StatusCode::OK,
                "expected 200 for authorized GET {path}"
            );
        }
    }
}
