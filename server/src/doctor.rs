use crate::{desk, storage};
use axum::{
    extract::Query,
    http::HeaderMap,
    response::{IntoResponse, Response},
    Json,
};
use portable_pty::{native_pty_system, PtySize};
use serde::Serialize;
use serde_json::json;
use std::{path::Path, process::Command};

#[derive(Clone, Debug, Serialize)]
pub struct DiagnosticCheck {
    pub name: &'static str,
    pub status: &'static str,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct DiagnosticsReport {
    pub ok: bool,
    pub version: &'static str,
    pub os: &'static str,
    pub arch: &'static str,
    pub checks: Vec<DiagnosticCheck>,
}

fn check_pty() -> DiagnosticCheck {
    let pty_system = native_pty_system();
    match pty_system.openpty(PtySize {
        rows: 24,
        cols: 80,
        pixel_width: 0,
        pixel_height: 0,
    }) {
        Ok(_pair) => DiagnosticCheck {
            name: "pty",
            status: "ok",
            detail: "PTY allocation succeeded".to_string(),
        },
        Err(e) => DiagnosticCheck {
            name: "pty",
            status: "error",
            detail: format!("Failed to allocate PTY: {e}"),
        },
    }
}

fn check_agents() -> DiagnosticCheck {
    let agents = desk::detect_available_agents();
    if agents.is_empty() {
        DiagnosticCheck {
            name: "agents",
            status: "warn",
            detail: "No AI CLI agents detected on PATH (shells still work)".to_string(),
        }
    } else {
        DiagnosticCheck {
            name: "agents",
            status: "ok",
            detail: format!("Detected: {}", agents.join(", ")),
        }
    }
}

fn check_git() -> DiagnosticCheck {
    match Command::new("git").arg("--version").output() {
        Ok(out) if out.status.success() => {
            let ver = String::from_utf8_lossy(&out.stdout).trim().to_string();
            DiagnosticCheck {
                name: "git",
                status: "ok",
                detail: if ver.is_empty() {
                    "git available".to_string()
                } else {
                    ver
                },
            }
        }
        _ => DiagnosticCheck {
            name: "git",
            status: "warn",
            detail: "git not found on PATH (Git Worktrees unavailable)".to_string(),
        },
    }
}

fn check_storage() -> DiagnosticCheck {
    let cfg = storage::get_config();
    if !cfg.enabled {
        return DiagnosticCheck {
            name: "storage",
            status: "ok",
            detail: "Disabled (enable in Storage modal when needed)".to_string(),
        };
    }
    let root = Path::new(&cfg.root_dir);
    if root.is_dir() {
        DiagnosticCheck {
            name: "storage",
            status: "ok",
            detail: format!("Active at {}", cfg.root_dir),
        }
    } else {
        DiagnosticCheck {
            name: "storage",
            status: "error",
            detail: format!("Configured root_dir does not exist: {}", cfg.root_dir),
        }
    }
}

fn check_auth(token_configured: bool) -> DiagnosticCheck {
    if token_configured {
        DiagnosticCheck {
            name: "auth",
            status: "ok",
            detail: "Token authentication enabled".to_string(),
        }
    } else {
        DiagnosticCheck {
            name: "auth",
            status: "warn",
            detail: "Open access (set --token or NIOCM_TOKEN for remote use)".to_string(),
        }
    }
}

fn check_tailscale() -> DiagnosticCheck {
    let (ws_url, peers) = desk::discover_tailscale(desk::server_port());
    if let Some(url) = ws_url {
        DiagnosticCheck {
            name: "tailscale",
            status: "ok",
            detail: format!("{url} ({} peer(s) visible)", peers.len()),
        }
    } else {
        DiagnosticCheck {
            name: "tailscale",
            status: "warn",
            detail: "Not detected on this host".to_string(),
        }
    }
}

fn check_docker() -> DiagnosticCheck {
    match Command::new("docker").arg("--version").output() {
        Ok(out) if out.status.success() => {
            let ver = String::from_utf8_lossy(&out.stdout).trim().to_string();
            DiagnosticCheck {
                name: "docker",
                status: "ok",
                detail: if ver.is_empty() {
                    "docker available".to_string()
                } else {
                    ver
                },
            }
        }
        _ => DiagnosticCheck {
            name: "docker",
            status: "warn",
            detail: "docker not found (Sandbox Desks unavailable)".to_string(),
        },
    }
}

pub fn run_diagnostics(token_override: Option<bool>) -> DiagnosticsReport {
    let token_configured = token_override.unwrap_or_else(desk::auth_required);
    let checks = vec![
        check_pty(),
        check_agents(),
        check_git(),
        check_docker(),
        check_storage(),
        check_auth(token_configured),
        check_tailscale(),
    ];
    let ok = !checks.iter().any(|c| c.status == "error");
    DiagnosticsReport {
        ok,
        version: env!("CARGO_PKG_VERSION"),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        checks,
    }
}

pub fn print_doctor_report(configured_token: Option<&str>) -> i32 {
    let has_token = configured_token.is_some_and(|t| !t.trim().is_empty())
        || std::env::var("NIOCM_TOKEN").is_ok_and(|t| !t.trim().is_empty());
    let report = run_diagnostics(Some(has_token));

    println!("┌────────────────────────────────────────────────────────┐");
    println!(
        "│  🩺 NioCM Doctor — v{} ({}/{})",
        report.version, report.os, report.arch
    );
    println!("└────────────────────────────────────────────────────────┘");
    for check in &report.checks {
        let icon = match check.status {
            "ok" => "✓",
            "warn" => "!",
            _ => "✗",
        };
        println!("  [{icon}] {:<10} {}", check.name, check.detail);
    }
    println!();
    if report.ok {
        println!("  Result: healthy");
        0
    } else {
        println!("  Result: unhealthy (fix [✗] checks above)");
        1
    }
}

pub async fn diagnostics_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    match tokio::task::spawn_blocking(|| run_diagnostics(None)).await {
        Ok(report) => Json(json!({ "ok": true, "report": report })).into_response(),
        Err(e) => Json(json!({ "ok": false, "error": format!("Diagnostics failed: {e}") }))
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_diagnostics_returns_expected_checks() {
        let report = run_diagnostics(Some(true));
        assert_eq!(report.version, env!("CARGO_PKG_VERSION"));
        let names: Vec<&str> = report.checks.iter().map(|c| c.name).collect();
        assert_eq!(
            names,
            vec![
                "pty",
                "agents",
                "git",
                "docker",
                "storage",
                "auth",
                "tailscale"
            ]
        );
        for check in &report.checks {
            assert!(matches!(check.status, "ok" | "warn" | "error"));
        }
        let auth = report.checks.iter().find(|c| c.name == "auth").unwrap();
        assert_eq!(auth.status, "ok");
    }
}
