use crate::{desk, files};
use axum::{
    body::Bytes,
    extract::{Path, Query},
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs,
    path::{Component, PathBuf},
    time::UNIX_EPOCH,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StorageConfig {
    pub enabled: bool,
    pub root_dir: String,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            root_dir: default_storage_root().to_string_lossy().to_string(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StorageHubRef {
    pub desk_id: String,
    pub desk_name: String,
    pub hub_url: String,
    #[serde(default)]
    pub hub_token: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct StorageEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified_ms: u128,
}

#[derive(Debug, Deserialize)]
pub struct StoragePathQuery {
    pub token: Option<String>,
    pub path: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct MkdirBody {
    pub path: String,
}

fn niodb_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".nio")
        .join("niodb")
}

pub fn default_storage_root() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".nio")
        .join("shared")
}

fn config_path() -> PathBuf {
    niodb_dir().join("storage_config.json")
}

fn hub_ref_path() -> PathBuf {
    niodb_dir().join("storage_hub.json")
}

pub fn get_config() -> StorageConfig {
    let Ok(raw) = fs::read_to_string(config_path()) else {
        return StorageConfig::default();
    };
    serde_json::from_str::<StorageConfig>(&raw).unwrap_or_default()
}

pub fn set_config(mut cfg: StorageConfig) -> StorageConfig {
    if cfg.root_dir.trim().is_empty() {
        cfg.root_dir = default_storage_root().to_string_lossy().to_string();
    }
    let dir = niodb_dir();
    let _ = fs::create_dir_all(&dir);
    if cfg.enabled {
        let _ = fs::create_dir_all(PathBuf::from(&cfg.root_dir));
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(&cfg) {
        let _ = fs::write(config_path(), bytes);
    }
    cfg
}

pub fn get_hub_ref() -> Option<StorageHubRef> {
    let raw = fs::read_to_string(hub_ref_path()).ok()?;
    serde_json::from_str::<StorageHubRef>(&raw).ok()
}

pub fn set_hub_ref(hub: StorageHubRef) -> StorageHubRef {
    let dir = niodb_dir();
    let _ = fs::create_dir_all(&dir);
    if let Ok(bytes) = serde_json::to_vec_pretty(&hub) {
        let _ = fs::write(hub_ref_path(), bytes);
    }
    hub
}

pub fn resolve_sandboxed(root: &std::path::Path, rel: &str) -> Result<PathBuf, String> {
    let cleaned = rel.trim().trim_start_matches(['/', '\\']);
    let mut out = root.to_path_buf();
    for comp in PathBuf::from(cleaned).components() {
        match comp {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err("Invalid storage path: traversal not allowed".to_string());
            }
        }
    }
    Ok(out)
}

fn ensure_enabled_root() -> Result<PathBuf, Box<Response>> {
    let cfg = get_config();
    if !cfg.enabled {
        return Err(Box::new(
            (
                StatusCode::FORBIDDEN,
                Json(json!({
                    "ok": false,
                    "error": "Shared Desk Storage is disabled on this Desk. Enable it in the Storage modal first."
                })),
            )
                .into_response(),
        ));
    }
    let root = PathBuf::from(&cfg.root_dir);
    let _ = fs::create_dir_all(&root);
    Ok(root)
}

pub fn list_dir_entries(rel_path: &str) -> Result<Vec<StorageEntry>, String> {
    let cfg = get_config();
    if !cfg.enabled {
        return Err("Shared Desk Storage is disabled on this Desk.".to_string());
    }
    let root = PathBuf::from(&cfg.root_dir);
    let _ = fs::create_dir_all(&root);
    let target = resolve_sandboxed(&root, rel_path)?;
    if !target.is_dir() {
        return Err(format!("Directory '{}' not found", rel_path));
    }
    let base_rel = rel_path.trim().trim_matches(['/', '\\']);
    let mut entries = Vec::new();
    let rd = fs::read_dir(&target).map_err(|e| format!("Failed to read dir: {e}"))?;
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let modified_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let rel = if base_rel.is_empty() {
            name.clone()
        } else {
            format!("{base_rel}/{name}")
        };
        entries.push(StorageEntry {
            name,
            path: rel,
            is_dir: meta.is_dir(),
            size: if meta.is_dir() { 0 } else { meta.len() },
            modified_ms,
        });
    }
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
    Ok(entries)
}

pub async fn get_config_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    Json(json!({
        "ok": true,
        "config": get_config(),
        "hub": get_hub_ref(),
    }))
    .into_response()
}

pub async fn set_config_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(body): Json<StorageConfig>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let cfg = set_config(body);
    Json(json!({ "ok": true, "config": cfg })).into_response()
}

pub async fn get_hub_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    Json(json!({ "ok": true, "hub": get_hub_ref() })).into_response()
}

pub async fn set_hub_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(body): Json<StorageHubRef>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let hub = set_hub_ref(body);
    Json(json!({ "ok": true, "hub": hub })).into_response()
}

pub async fn list_handler(headers: HeaderMap, Query(query): Query<StoragePathQuery>) -> Response {
    let token_query = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&token_query)) {
        return desk::unauthorized_response();
    }
    let rel = query.path.as_deref().unwrap_or("");
    match list_dir_entries(rel) {
        Ok(entries) => Json(json!({
            "ok": true,
            "path": rel,
            "config": get_config(),
            "entries": entries,
        }))
        .into_response(),
        Err(e) => Json(json!({ "ok": false, "error": e, "config": get_config() })).into_response(),
    }
}

pub async fn mkdir_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(body): Json<MkdirBody>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let root = match ensure_enabled_root() {
        Ok(r) => r,
        Err(resp) => return *resp,
    };
    match resolve_sandboxed(&root, &body.path).and_then(|p| {
        fs::create_dir_all(&p)
            .map(|_| p)
            .map_err(|e| format!("Failed to create folder: {e}"))
    }) {
        Ok(_) => Json(json!({ "ok": true, "path": body.path })).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

pub async fn upload_handler(
    headers: HeaderMap,
    Query(query): Query<StoragePathQuery>,
    body: Bytes,
) -> Response {
    let token_query = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&token_query)) {
        return desk::unauthorized_response();
    }
    let root = match ensure_enabled_root() {
        Ok(r) => r,
        Err(resp) => return *resp,
    };
    let rel = query.path.as_deref().unwrap_or("upload.bin");
    let target = match resolve_sandboxed(&root, rel) {
        Ok(p) => p,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response()
        }
    };
    if let Some(parent) = target.parent() {
        let _ = fs::create_dir_all(parent);
    }
    match fs::write(&target, &body) {
        Ok(()) => Json(json!({
            "ok": true,
            "path": rel,
            "full_path": target.to_string_lossy(),
            "size": body.len(),
        }))
        .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("Write error: {e}") })),
        )
            .into_response(),
    }
}

pub async fn download_handler(
    headers: HeaderMap,
    Query(query): Query<StoragePathQuery>,
) -> Response {
    let token_query = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&token_query)) {
        return desk::unauthorized_response();
    }
    let root = match ensure_enabled_root() {
        Ok(r) => r,
        Err(resp) => return *resp,
    };
    let rel = query.path.as_deref().unwrap_or("");
    let target = match resolve_sandboxed(&root, rel) {
        Ok(p) if p.is_file() => p,
        _ => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "ok": false, "error": "File not found" })),
            )
                .into_response()
        }
    };
    match fs::read(&target) {
        Ok(bytes) => {
            let name = target
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("download.bin");
            let mime = mime_guess::from_path(&target)
                .first_or_octet_stream()
                .to_string();
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, mime)
                .header(
                    header::CONTENT_DISPOSITION,
                    format!(
                        "attachment; filename=\"{}\"",
                        files::sanitize_filename(name)
                    ),
                )
                .body(axum::body::Body::from(bytes))
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("Read error: {e}") })),
        )
            .into_response(),
    }
}

pub async fn delete_handler(headers: HeaderMap, Query(query): Query<StoragePathQuery>) -> Response {
    let token_query = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&token_query)) {
        return desk::unauthorized_response();
    }
    let root = match ensure_enabled_root() {
        Ok(r) => r,
        Err(resp) => return *resp,
    };
    let rel = query.path.as_deref().unwrap_or("");
    if rel.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Cannot delete storage root" })),
        )
            .into_response();
    }
    let target = match resolve_sandboxed(&root, rel) {
        Ok(p) => p,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response()
        }
    };
    let res = if target.is_dir() {
        fs::remove_dir_all(&target)
    } else if target.is_file() {
        fs::remove_file(&target)
    } else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "Path not found" })),
        )
            .into_response();
    };
    match res {
        Ok(()) => Json(json!({ "ok": true, "path": rel })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("Delete error: {e}") })),
        )
            .into_response(),
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn propfind_xml(href_prefix: &str, rel: &str, target: &std::path::Path, depth_one: bool) -> String {
    let mut responses = String::new();
    let base_href = if rel.is_empty() {
        format!("{href_prefix}/")
    } else {
        format!("{href_prefix}/{}", rel.trim_matches('/'))
    };
    let is_dir = target.is_dir();
    let len = if is_dir {
        0
    } else {
        target.metadata().map(|m| m.len()).unwrap_or(0)
    };
    let res_type = if is_dir { "<D:collection/>" } else { "" };
    responses.push_str(&format!(
        "<D:response><D:href>{}</D:href><D:propstat><D:prop><D:resourcetype>{}</D:resourcetype><D:getcontentlength>{}</D:getcontentlength></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>",
        xml_escape(&base_href),
        res_type,
        len
    ));

    if is_dir && depth_one {
        if let Ok(rd) = fs::read_dir(target) {
            for entry in rd.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                let child_is_dir = meta.is_dir();
                let child_len = if child_is_dir { 0 } else { meta.len() };
                let child_href = if base_rel_empty(rel) {
                    format!(
                        "{href_prefix}/{name}{}",
                        if child_is_dir { "/" } else { "" }
                    )
                } else {
                    format!(
                        "{href_prefix}/{}/{name}{}",
                        rel.trim_matches('/'),
                        if child_is_dir { "/" } else { "" }
                    )
                };
                let child_rt = if child_is_dir { "<D:collection/>" } else { "" };
                responses.push_str(&format!(
                    "<D:response><D:href>{}</D:href><D:propstat><D:prop><D:resourcetype>{}</D:resourcetype><D:getcontentlength>{}</D:getcontentlength></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>",
                    xml_escape(&child_href),
                    child_rt,
                    child_len
                ));
            }
        }
    }

    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><D:multistatus xmlns:D=\"DAV:\">{responses}</D:multistatus>"
    )
}

fn base_rel_empty(rel: &str) -> bool {
    rel.trim().trim_matches('/').is_empty()
}

pub async fn webdav_root_handler(
    method: Method,
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    body: Bytes,
) -> Response {
    webdav_dispatch(method, headers, Some(query), "", body).await
}

pub async fn webdav_path_handler(
    method: Method,
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Path(rel): Path<String>,
    body: Bytes,
) -> Response {
    webdav_dispatch(method, headers, Some(query), &rel, body).await
}

async fn webdav_dispatch(
    method: Method,
    headers: HeaderMap,
    query: Option<desk::TokenQuery>,
    rel: &str,
    body: Bytes,
) -> Response {
    if !desk::is_authorized(&headers, query.as_ref()) {
        return desk::unauthorized_response();
    }
    if method == Method::OPTIONS {
        return Response::builder()
            .status(StatusCode::OK)
            .header("DAV", "1")
            .header("Allow", "OPTIONS, PROPFIND, GET, HEAD, PUT, DELETE, MKCOL")
            .body(axum::body::Body::empty())
            .unwrap_or_else(|_| StatusCode::OK.into_response());
    }

    let root = match ensure_enabled_root() {
        Ok(r) => r,
        Err(resp) => return *resp,
    };
    let target = match resolve_sandboxed(&root, rel) {
        Ok(p) => p,
        Err(_) => return StatusCode::BAD_REQUEST.into_response(),
    };

    match method.as_str() {
        "PROPFIND" => {
            if !target.exists() {
                return StatusCode::NOT_FOUND.into_response();
            }
            let depth_one = headers
                .get("depth")
                .and_then(|v| v.to_str().ok())
                .map(|d| d != "0")
                .unwrap_or(true);
            let xml = propfind_xml("/webdav", rel, &target, depth_one);
            Response::builder()
                .status(StatusCode::MULTI_STATUS)
                .header(header::CONTENT_TYPE, "application/xml; charset=utf-8")
                .body(axum::body::Body::from(xml))
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
        "GET" | "HEAD" => {
            if target.is_dir() {
                return StatusCode::OK.into_response();
            }
            if !target.is_file() {
                return StatusCode::NOT_FOUND.into_response();
            }
            if method == Method::HEAD {
                let len = target.metadata().map(|m| m.len()).unwrap_or(0);
                return Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_LENGTH, len.to_string())
                    .body(axum::body::Body::empty())
                    .unwrap_or_else(|_| StatusCode::OK.into_response());
            }
            match fs::read(&target) {
                Ok(bytes) => {
                    let mime = mime_guess::from_path(&target)
                        .first_or_octet_stream()
                        .to_string();
                    Response::builder()
                        .status(StatusCode::OK)
                        .header(header::CONTENT_TYPE, mime)
                        .body(axum::body::Body::from(bytes))
                        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
                }
                Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            }
        }
        "PUT" => {
            if let Some(parent) = target.parent() {
                let _ = fs::create_dir_all(parent);
            }
            match fs::write(&target, &body) {
                Ok(()) => StatusCode::CREATED.into_response(),
                Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            }
        }
        "MKCOL" => match fs::create_dir_all(&target) {
            Ok(()) => StatusCode::CREATED.into_response(),
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        },
        "DELETE" => {
            let res = if target.is_dir() {
                fs::remove_dir_all(&target)
            } else if target.is_file() {
                fs::remove_file(&target)
            } else {
                return StatusCode::NOT_FOUND.into_response();
            };
            match res {
                Ok(()) => StatusCode::NO_CONTENT.into_response(),
                Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            }
        }
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_sandboxed_blocks_parent_traversal() {
        let root = PathBuf::from("/tmp/nio-shared");
        assert!(resolve_sandboxed(&root, "../secret").is_err());
        assert!(resolve_sandboxed(&root, "builds/app.bin").is_ok());
    }
}
