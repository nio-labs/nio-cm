use crate::desk;
use axum::{
    extract::Query,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Deserialize)]
pub struct LauncherDiscoverQuery {
    pub token: Option<String>,
    pub cwd: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ComposeActionRequest {
    pub cwd: Option<String>,
    pub action: String,
    pub service: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ProjectScript {
    pub id: String,
    pub source: String,
    pub name: String,
    pub command: String,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ComposeService {
    pub name: String,
    pub state: String,
}

pub fn parse_package_json_scripts(raw: &str, use_pnpm: bool) -> Vec<ProjectScript> {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    let Some(obj) = val.get("scripts").and_then(|s| s.as_object()) else {
        return Vec::new();
    };
    let runner = if use_pnpm { "pnpm" } else { "npm run" };
    obj.iter()
        .map(|(k, _)| ProjectScript {
            id: format!("pkg:{k}"),
            source: "package.json".to_string(),
            name: k.clone(),
            command: format!("{runner} {k}"),
        })
        .collect()
}

pub fn parse_makefile_targets(raw: &str) -> Vec<ProjectScript> {
    let mut out = Vec::new();
    for line in raw.lines() {
        if line.starts_with('#')
            || line.starts_with('\t')
            || line.starts_with(' ')
            || line.starts_with('.')
        {
            continue;
        }
        if let Some((target, _)) = line.split_once(':') {
            let t = target.trim();
            if !t.is_empty() && !t.contains('=') && !t.contains('$') && !t.contains(' ') {
                out.push(ProjectScript {
                    id: format!("make:{t}"),
                    source: "Makefile".to_string(),
                    name: t.to_string(),
                    command: format!("make {t}"),
                });
            }
        }
    }
    out
}

pub fn parse_compose_services(raw: &str) -> Vec<ComposeService> {
    let mut out = Vec::new();
    let mut in_services = false;
    let mut service_indent: Option<usize> = None;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            in_services = trimmed == "services:";
            service_indent = None;
            continue;
        }
        if !in_services {
            continue;
        }
        if service_indent.is_none() {
            service_indent = Some(indent);
        }
        if Some(indent) == service_indent {
            if let Some(name) = trimmed.strip_suffix(':') {
                let clean = name.trim();
                if !clean.is_empty() {
                    out.push(ComposeService {
                        name: clean.to_string(),
                        state: "configured".to_string(),
                    });
                }
            }
        }
    }
    out
}

fn find_compose_file(dir: &Path) -> Option<String> {
    for candidate in [
        "docker-compose.yml",
        "docker-compose.yaml",
        "compose.yml",
        "compose.yaml",
    ] {
        if dir.join(candidate).is_file() {
            return Some(candidate.to_string());
        }
    }
    None
}

pub async fn discover_handler(
    headers: HeaderMap,
    Query(query): Query<LauncherDiscoverQuery>,
) -> Response {
    let tq = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&tq)) {
        return desk::unauthorized_response();
    }
    let cwd_raw = query.cwd.as_deref().unwrap_or(".").trim();
    let dir = PathBuf::from(if cwd_raw.is_empty() { "." } else { cwd_raw });
    if !dir.is_dir() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Working directory does not exist" })),
        )
            .into_response();
    }

    let result = tokio::task::spawn_blocking(move || {
        let mut scripts = Vec::new();
        let pkg_path = dir.join("package.json");
        if pkg_path.is_file() {
            if let Ok(raw) = fs::read_to_string(&pkg_path) {
                let use_pnpm = dir.join("pnpm-lock.yaml").is_file();
                scripts.extend(parse_package_json_scripts(&raw, use_pnpm));
            }
        }
        if dir.join("Cargo.toml").is_file() {
            for (name, cmd) in [
                ("cargo check", "cargo check"),
                ("cargo test", "cargo test"),
                ("cargo run", "cargo run"),
                ("cargo build --release", "cargo build --release"),
            ] {
                scripts.push(ProjectScript {
                    id: format!("cargo:{name}"),
                    source: "Cargo.toml".to_string(),
                    name: name.to_string(),
                    command: cmd.to_string(),
                });
            }
        }
        let make_path = dir.join("Makefile");
        if make_path.is_file() {
            if let Ok(raw) = fs::read_to_string(&make_path) {
                scripts.extend(parse_makefile_targets(&raw));
            }
        }

        let compose_file = find_compose_file(&dir);
        let mut services = Vec::new();
        if let Some(ref cf) = compose_file {
            if let Ok(raw) = fs::read_to_string(dir.join(cf)) {
                services = parse_compose_services(&raw);
            }
        }

        (scripts, compose_file, services)
    })
    .await
    .unwrap_or_default();

    Json(json!({
        "ok": true,
        "scripts": result.0,
        "compose_file": result.1,
        "services": result.2,
    }))
    .into_response()
}

pub async fn compose_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<ComposeActionRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let cwd_raw = req.cwd.as_deref().unwrap_or(".").trim();
    let dir = PathBuf::from(if cwd_raw.is_empty() { "." } else { cwd_raw });
    let mut args: Vec<String> = vec!["compose".to_string()];
    match req.action.trim() {
        "up" => {
            args.push("up".to_string());
            args.push("-d".to_string());
        }
        "down" => args.push("down".to_string()),
        "restart" => args.push("restart".to_string()),
        "logs" => {
            args.push("logs".to_string());
            args.push("--tail".to_string());
            args.push("80".to_string());
        }
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": "Unsupported compose action" })),
            )
                .into_response();
        }
    }
    if let Some(svc) = req
        .service
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push(svc.to_string());
    }

    match Command::new("docker")
        .args(&args)
        .current_dir(&dir)
        .output()
    {
        Ok(o) if o.status.success() => {
            let stdout = String::from_utf8_lossy(&o.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&o.stderr).trim().to_string();
            let combined = if stdout.is_empty() { stderr } else { stdout };
            Json(json!({ "ok": true, "output": combined })).into_response()
        }
        Ok(o) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": String::from_utf8_lossy(&o.stderr).trim() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("docker compose failed: {e}") })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_package_json_scripts_uses_pnpm_when_lock_present() {
        let raw = r#"{"name":"app","scripts":{"dev":"vite","test":"vitest"}}"#;
        let scripts = parse_package_json_scripts(raw, true);
        assert_eq!(scripts.len(), 2);
        assert!(scripts.iter().any(|s| s.command == "pnpm dev"));
    }

    #[test]
    fn parse_makefile_and_compose_services_extracts_entries() {
        let mk = ".PHONY: build\nbuild:\n\tcargo build\ntest:\n\tcargo test\n";
        let targets = parse_makefile_targets(mk);
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0].command, "make build");

        let yml =
            "version: '3'\nservices:\n  web:\n    image: node:20\n  db:\n    image: postgres:16\n";
        let svcs = parse_compose_services(yml);
        assert_eq!(svcs.len(), 2);
        assert_eq!(svcs[0].name, "web");
        assert_eq!(svcs[1].name, "db");
    }
}
