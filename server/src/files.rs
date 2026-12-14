use crate::desk;
use axum::{
    body::Bytes,
    extract::Query,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Deserialize)]
pub struct FileUploadQuery {
    pub token: Option<String>,
    pub name: Option<String>,
    pub cwd: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct FileDownloadQuery {
    pub token: Option<String>,
    pub path: String,
}

pub fn default_uploads_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".nio")
        .join("uploads")
}

pub fn sanitize_filename(raw: &str) -> String {
    let base = raw
        .trim()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("upload.bin")
        .trim();
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('.').trim();
    if trimmed.is_empty() {
        "upload.bin".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn resolve_target_dir(cwd: Option<&str>) -> PathBuf {
    if let Some(raw) = cwd.map(str::trim).filter(|s| !s.is_empty() && *s != "~") {
        let candidate = PathBuf::from(raw);
        if candidate.is_dir() {
            return candidate;
        }
    }
    default_uploads_dir()
}

pub fn save_uploaded_bytes(
    filename: &str,
    cwd: Option<&str>,
    bytes: &[u8],
) -> Result<(PathBuf, String, usize), String> {
    let safe_name = sanitize_filename(filename);
    let dir = resolve_target_dir(cwd);
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create upload dir: {e}"))?;
    let dest = dir.join(&safe_name);
    fs::write(&dest, bytes).map_err(|e| format!("Failed to write uploaded file: {e}"))?;
    Ok((dest, safe_name, bytes.len()))
}

pub async fn upload_file_handler(
    headers: HeaderMap,
    Query(query): Query<FileUploadQuery>,
    body: Bytes,
) -> Response {
    let token_query = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&token_query)) {
        return desk::unauthorized_response();
    }

    let filename = query
        .name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("upload.bin");

    match save_uploaded_bytes(filename, query.cwd.as_deref(), &body) {
        Ok((dest, safe_name, size)) => Json(json!({
            "ok": true,
            "name": safe_name,
            "path": dest.to_string_lossy(),
            "size": size,
        }))
        .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": error })),
        )
            .into_response(),
    }
}

pub async fn download_file_handler(
    headers: HeaderMap,
    Query(query): Query<FileDownloadQuery>,
) -> Response {
    let token_query = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&token_query)) {
        return desk::unauthorized_response();
    }

    let target = Path::new(query.path.trim());
    if !target.is_file() {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "File not found" })),
        )
            .into_response();
    }

    match fs::read(target) {
        Ok(bytes) => {
            let name = target
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("download.bin");
            let mime = mime_guess::from_path(target)
                .first_or_octet_stream()
                .to_string();
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, mime)
                .header(
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{}\"", sanitize_filename(name)),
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

#[derive(Debug, Deserialize)]
pub struct FileTreeQuery {
    pub token: Option<String>,
    pub cwd: Option<String>,
    pub q: Option<String>,
    pub limit: Option<usize>,
}

fn walk_tree(base: &Path, cur: &Path, depth: usize, q: &str, limit: usize, out: &mut Vec<String>) {
    if depth > 5 || out.len() >= limit {
        return;
    }
    let Ok(rd) = fs::read_dir(cur) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        if out.len() >= limit {
            break;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if matches!(
            name.as_str(),
            ".git" | "node_modules" | "target" | "dist" | ".venv" | "__pycache__"
        ) {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            walk_tree(base, &path, depth + 1, q, limit, out);
        } else if path.is_file() {
            if let Ok(rel) = path.strip_prefix(base) {
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                if q.is_empty() || rel_str.to_lowercase().contains(q) {
                    out.push(rel_str);
                }
            }
        }
    }
}

pub async fn list_file_tree_handler(
    headers: HeaderMap,
    Query(query): Query<FileTreeQuery>,
) -> Response {
    let token_q = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&token_q)) {
        return desk::unauthorized_response();
    }
    let cwd_raw = query.cwd.as_deref().unwrap_or(".").trim();
    let root = Path::new(if cwd_raw.is_empty() { "." } else { cwd_raw });
    if !root.is_dir() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Working directory does not exist" })),
        )
            .into_response();
    }
    let q = query.q.as_deref().unwrap_or("").trim().to_lowercase();
    let limit = query.limit.unwrap_or(400).clamp(1, 1000);
    let mut files = Vec::new();
    walk_tree(root, root, 0, &q, limit, &mut files);
    Json(json!({ "ok": true, "files": files })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_filename_strips_traversal() {
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename("C:\\temp\\my build.zip"), "my build.zip");
        assert_eq!(sanitize_filename("..."), "upload.bin");
    }
}
