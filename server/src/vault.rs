use crate::desk;
use axum::{
    extract::{Path, Query},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::BTreeMap, fs, path::PathBuf};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct EnvVaultStore {
    pub projects: BTreeMap<String, BTreeMap<String, String>>,
}

#[derive(Debug, Deserialize)]
pub struct SaveVaultRequest {
    pub project: String,
    pub entries: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
pub struct ApplyVaultRequest {
    pub project: String,
    pub cwd: String,
}

fn vault_path() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".nio")
        .join("niodb")
        .join("env_vault.json")
}

pub fn load_vault() -> EnvVaultStore {
    let Ok(raw) = fs::read_to_string(vault_path()) else {
        return EnvVaultStore::default();
    };
    serde_json::from_str::<EnvVaultStore>(&raw).unwrap_or_default()
}

pub fn save_vault(store: &EnvVaultStore) {
    let path = vault_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(store) {
        let _ = fs::write(path, bytes);
    }
}

/// Redacts common API keys, bearer tokens, and KEY=VALUE secret assignments.
pub fn mask_secrets(input: &str) -> String {
    const PREFIXES: &[&str] = &[
        "sk-ant-", "sk-proj-", "sk-", "ghp_", "gho_", "ghu_", "glpat-", "niocm_", "shr_tok_",
        "AIza", "xoxb-", "xoxp-",
    ];

    let mut out_lines = Vec::new();
    for line in input.lines() {
        let mut words = Vec::new();
        for token in line.split(' ') {
            if let Some(eq_idx) = token.find('=') {
                let key = token[..eq_idx].to_uppercase();
                let val = &token[eq_idx + 1..];
                if !val.is_empty()
                    && (key.contains("SECRET")
                        || key.contains("TOKEN")
                        || key.contains("PASSWORD")
                        || key.contains("API_KEY")
                        || key.ends_with("_KEY"))
                {
                    words.push(format!("{}=[REDACTED]", &token[..eq_idx]));
                    continue;
                }
            }
            if PREFIXES.iter().any(|p| token.starts_with(p)) && token.len() > 10 {
                words.push("[REDACTED]".to_string());
            } else {
                words.push(token.to_string());
            }
        }
        out_lines.push(words.join(" "));
    }
    out_lines.join("\n")
}

pub async fn list_vault_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let store = load_vault();
    Json(json!({ "ok": true, "projects": store.projects })).into_response()
}

pub async fn save_vault_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<SaveVaultRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let project = req.project.trim().to_string();
    if project.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Project name is required" })),
        )
            .into_response();
    }
    let mut store = load_vault();
    store.projects.insert(project.clone(), req.entries);
    save_vault(&store);
    Json(json!({ "ok": true, "project": project })).into_response()
}

pub async fn apply_vault_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<ApplyVaultRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let store = load_vault();
    let Some(entries) = store.projects.get(req.project.trim()) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "Vault project not found" })),
        )
            .into_response();
    };
    let cwd = desk::expand_tilde_path(&req.cwd);
    if !cwd.is_dir() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Target cwd directory does not exist" })),
        )
            .into_response();
    }
    let env_content = entries
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let dest = cwd.join(".env");
    match fs::write(&dest, env_content) {
        Ok(()) => Json(json!({
            "ok": true,
            "path": dest.to_string_lossy(),
            "count": entries.len(),
        }))
        .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("Failed to write .env: {e}") })),
        )
            .into_response(),
    }
}

pub async fn delete_vault_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Path(project): Path<String>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let mut store = load_vault();
    let removed = store.projects.remove(project.trim()).is_some();
    save_vault(&store);
    Json(json!({ "ok": removed, "project": project })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_secrets_redacts_tokens_and_env_pairs() {
        let raw = "OPENAI_API_KEY=sk-1234567890abcdef token=niocm_abcdef123456";
        let masked = mask_secrets(raw);
        assert!(!masked.contains("sk-1234567890abcdef"));
        assert!(!masked.contains("niocm_abcdef123456"));
        assert!(masked.contains("[REDACTED]"));
    }
}
