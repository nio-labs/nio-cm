use crate::desk;
use axum::{
    body::Bytes,
    extract::Query,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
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

#[derive(Debug, Deserialize)]
pub struct FileSearchRequest {
    pub cwd: Option<String>,
    pub query: String,
    pub case_sensitive: Option<bool>,
    pub limit: Option<usize>,
}

#[derive(Clone, Debug, Serialize)]
pub struct FileSearchMatch {
    pub path: String,
    pub line: usize,
    pub column: usize,
    pub text: String,
}

pub fn search_files_sync(
    root: &Path,
    query: &str,
    case_sensitive: bool,
    limit: usize,
) -> Vec<FileSearchMatch> {
    let q = query.trim();
    if q.is_empty() || !root.is_dir() {
        return Vec::new();
    }
    let needle = if case_sensitive {
        q.to_string()
    } else {
        q.to_lowercase()
    };
    let mut candidates = Vec::new();
    walk_tree(root, root, 0, "", 2000, &mut candidates);

    let mut matches = Vec::new();
    for rel in candidates {
        if matches.len() >= limit {
            break;
        }
        let full = root.join(&rel);
        let Ok(meta) = fs::metadata(&full) else {
            continue;
        };
        if meta.len() > 512 * 1024 {
            continue;
        }
        let Ok(bytes) = fs::read(&full) else {
            continue;
        };
        if bytes.contains(&0) {
            continue;
        }
        let content = String::from_utf8_lossy(&bytes);
        for (idx, line_str) in content.lines().enumerate() {
            let col_opt = if case_sensitive {
                line_str.find(&needle)
            } else {
                line_str.to_lowercase().find(&needle)
            };
            if let Some(col) = col_opt {
                matches.push(FileSearchMatch {
                    path: rel.clone(),
                    line: idx + 1,
                    column: col + 1,
                    text: line_str.trim().chars().take(240).collect(),
                });
                if matches.len() >= limit {
                    break;
                }
            }
        }
    }
    matches
}

pub async fn search_files_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<FileSearchRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let cwd_raw = req.cwd.as_deref().unwrap_or(".").trim();
    let root = PathBuf::from(if cwd_raw.is_empty() { "." } else { cwd_raw });
    if !root.is_dir() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Working directory does not exist" })),
        )
            .into_response();
    }
    let q = req.query;
    let cs = req.case_sensitive.unwrap_or(false);
    let limit = req.limit.unwrap_or(150).clamp(1, 500);
    let matches = tokio::task::spawn_blocking(move || search_files_sync(&root, &q, cs, limit))
        .await
        .unwrap_or_default();
    Json(json!({ "ok": true, "matches": matches })).into_response()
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

    #[test]
    fn search_files_sync_finds_line_and_skips_ignored_dirs() {
        let tmp = std::env::temp_dir().join(format!("niocm_search_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("src")).unwrap();
        fs::create_dir_all(tmp.join("node_modules")).unwrap();
        fs::write(tmp.join("src/app.ts"), "const greeting = 'Hello NioCM';\n").unwrap();
        fs::write(tmp.join("node_modules/ignored.js"), "Hello NioCM\n").unwrap();

        let hits = search_files_sync(&tmp, "hello niocm", false, 20);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, "src/app.ts");
        assert_eq!(hits[0].line, 1);

        let _ = fs::remove_dir_all(&tmp);
    }
}
