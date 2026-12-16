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
    let root_buf = if cwd_raw == "~" {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
    } else {
        PathBuf::from(if cwd_raw.is_empty() { "." } else { cwd_raw })
    };
    let root = root_buf.as_path();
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
    pub whole_word: Option<bool>,
    pub include_glob: Option<String>,
    pub exclude_glob: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct FileReplaceRequest {
    pub cwd: Option<String>,
    pub query: String,
    pub replace_with: String,
    pub case_sensitive: Option<bool>,
    pub whole_word: Option<bool>,
    pub include_glob: Option<String>,
    pub exclude_glob: Option<String>,
    pub dry_run: Option<bool>,
}

#[derive(Clone, Debug, Serialize)]
pub struct FileReplaceSummary {
    pub path: String,
    pub replacements: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct FileSearchMatch {
    pub path: String,
    pub line: usize,
    pub column: usize,
    pub text: String,
}

fn glob_match(pattern: &str, text: &str) -> bool {
    let p_chars: Vec<char> = pattern.trim().to_lowercase().chars().collect();
    let t_chars: Vec<char> = text.to_lowercase().chars().collect();
    let (m, n) = (p_chars.len(), t_chars.len());
    let mut dp = vec![vec![false; n + 1]; m + 1];
    dp[0][0] = true;
    for i in 1..=m {
        if p_chars[i - 1] == '*' {
            dp[i][0] = dp[i - 1][0];
        }
    }
    for i in 1..=m {
        for j in 1..=n {
            if p_chars[i - 1] == '*' {
                dp[i][j] = dp[i - 1][j] || dp[i][j - 1];
            } else if p_chars[i - 1] == '?' || p_chars[i - 1] == t_chars[j - 1] {
                dp[i][j] = dp[i - 1][j - 1];
            }
        }
    }
    dp[m][n]
}

fn passes_globs(rel: &str, include_glob: Option<&str>, exclude_glob: Option<&str>) -> bool {
    let norm = rel.replace('\\', "/");
    if let Some(inc) = include_glob {
        let patterns: Vec<&str> = inc
            .split([',', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if !patterns.is_empty()
            && !patterns.iter().any(|p| {
                glob_match(p, &norm)
                    || Path::new(&norm)
                        .file_name()
                        .and_then(|f| f.to_str())
                        .map(|f| glob_match(p, f))
                        .unwrap_or(false)
            })
        {
            return false;
        }
    }
    if let Some(exc) = exclude_glob {
        let patterns: Vec<&str> = exc
            .split([',', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if patterns.iter().any(|p| {
            glob_match(p, &norm)
                || Path::new(&norm)
                    .file_name()
                    .and_then(|f| f.to_str())
                    .map(|f| glob_match(p, f))
                    .unwrap_or(false)
        }) {
            return false;
        }
    }
    true
}

fn is_word_boundary_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn find_match_positions(
    line: &str,
    query: &str,
    case_sensitive: bool,
    whole_word: bool,
) -> Vec<(usize, usize)> {
    if query.is_empty() {
        return Vec::new();
    }
    let hay = if case_sensitive {
        line.to_string()
    } else {
        line.to_lowercase()
    };
    let needle = if case_sensitive {
        query.to_string()
    } else {
        query.to_lowercase()
    };
    if hay.len() != line.len() {
        // Fallback when Unicode lowercasing shifts byte offsets
        return line
            .to_lowercase()
            .match_indices(&needle)
            .map(|(i, m)| (i, i + m.len()))
            .collect();
    }
    let mut out = Vec::new();
    let bytes = hay.as_bytes();
    let mut start = 0;
    while let Some(pos) = hay[start..].find(&needle) {
        let abs = start + pos;
        let end = abs + needle.len();
        let word_ok = if whole_word {
            let left_ok = abs == 0 || !is_word_boundary_char(bytes[abs - 1]);
            let right_ok = end >= bytes.len() || !is_word_boundary_char(bytes[end]);
            left_ok && right_ok
        } else {
            true
        };
        if word_ok {
            out.push((abs, end));
        }
        start = abs + needle.len().max(1);
    }
    out
}

#[allow(dead_code)]
pub fn search_files_sync(
    root: &Path,
    query: &str,
    case_sensitive: bool,
    limit: usize,
) -> Vec<FileSearchMatch> {
    search_files_filtered_sync(root, query, case_sensitive, false, None, None, limit)
}

pub fn search_files_filtered_sync(
    root: &Path,
    query: &str,
    case_sensitive: bool,
    whole_word: bool,
    include_glob: Option<&str>,
    exclude_glob: Option<&str>,
    limit: usize,
) -> Vec<FileSearchMatch> {
    let q = query.trim();
    if q.is_empty() || !root.is_dir() {
        return Vec::new();
    }
    let mut candidates = Vec::new();
    walk_tree(root, root, 0, "", 2500, &mut candidates);

    let mut matches = Vec::new();
    for rel in candidates {
        if matches.len() >= limit {
            break;
        }
        if !passes_globs(&rel, include_glob, exclude_glob) {
            continue;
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
            let hits = find_match_positions(line_str, q, case_sensitive, whole_word);
            if let Some((col, _)) = hits.first() {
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

pub struct ReplaceFilesOptions<'a> {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub include_glob: Option<&'a str>,
    pub exclude_glob: Option<&'a str>,
    pub dry_run: bool,
}

pub fn replace_files_sync(
    root: &Path,
    query: &str,
    replace_with: &str,
    opts: ReplaceFilesOptions<'_>,
) -> Vec<FileReplaceSummary> {
    let q = query.trim();
    if q.is_empty() || !root.is_dir() {
        return Vec::new();
    }
    let mut candidates = Vec::new();
    walk_tree(root, root, 0, "", 2500, &mut candidates);
    let mut summaries = Vec::new();
    for rel in candidates {
        if !passes_globs(&rel, opts.include_glob, opts.exclude_glob) {
            continue;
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
        let Ok(content) = String::from_utf8(bytes) else {
            continue;
        };
        let mut count = 0usize;
        let mut out = String::with_capacity(content.len());
        let mut cursor = 0usize;
        let hay = if opts.case_sensitive {
            content.clone()
        } else {
            content.to_lowercase()
        };
        let needle = if opts.case_sensitive {
            q.to_string()
        } else {
            q.to_lowercase()
        };
        if hay.len() != content.len() {
            continue;
        }
        let bytes_ref = hay.as_bytes();
        while let Some(pos) = hay[cursor..].find(&needle) {
            let abs = cursor + pos;
            let end = abs + needle.len();
            let word_ok = if opts.whole_word {
                let left_ok = abs == 0 || !is_word_boundary_char(bytes_ref[abs - 1]);
                let right_ok = end >= bytes_ref.len() || !is_word_boundary_char(bytes_ref[end]);
                left_ok && right_ok
            } else {
                true
            };
            if word_ok {
                out.push_str(&content[cursor..abs]);
                out.push_str(replace_with);
                count += 1;
            } else {
                out.push_str(&content[cursor..end]);
            }
            cursor = end;
        }
        if count > 0 {
            out.push_str(&content[cursor..]);
            if !opts.dry_run {
                let _ = fs::write(&full, out);
            }
            summaries.push(FileReplaceSummary {
                path: rel,
                replacements: count,
            });
        }
    }
    summaries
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
    let ww = req.whole_word.unwrap_or(false);
    let inc = req.include_glob;
    let exc = req.exclude_glob;
    let limit = req.limit.unwrap_or(150).clamp(1, 500);
    let matches = tokio::task::spawn_blocking(move || {
        search_files_filtered_sync(&root, &q, cs, ww, inc.as_deref(), exc.as_deref(), limit)
    })
    .await
    .unwrap_or_default();
    Json(json!({ "ok": true, "matches": matches })).into_response()
}

pub async fn replace_files_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<FileReplaceRequest>,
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
    let rw = req.replace_with;
    let cs = req.case_sensitive.unwrap_or(false);
    let ww = req.whole_word.unwrap_or(false);
    let inc = req.include_glob;
    let exc = req.exclude_glob;
    let dry = req.dry_run.unwrap_or(false);
    let files = tokio::task::spawn_blocking(move || {
        replace_files_sync(
            &root,
            &q,
            &rw,
            ReplaceFilesOptions {
                case_sensitive: cs,
                whole_word: ww,
                include_glob: inc.as_deref(),
                exclude_glob: exc.as_deref(),
                dry_run: dry,
            },
        )
    })
    .await
    .unwrap_or_default();
    let total_replacements: usize = files.iter().map(|f| f.replacements).sum();
    Json(json!({
        "ok": true,
        "dry_run": dry,
        "files_changed": files.len(),
        "total_replacements": total_replacements,
        "files": files
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
pub struct FileCreateRequest {
    pub cwd: Option<String>,
    pub path: String,
    pub is_dir: Option<bool>,
    pub content: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct FileRenameRequest {
    pub cwd: Option<String>,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Deserialize)]
pub struct FileDeleteRequest {
    pub cwd: Option<String>,
    pub path: String,
}

pub fn resolve_safe_rel_path(cwd: &Path, rel: &str) -> Result<PathBuf, &'static str> {
    let trimmed = rel.trim().trim_start_matches(['/', '\\']);
    if trimmed.is_empty() {
        return Err("Path cannot be empty");
    }
    let rel_path = Path::new(trimmed);
    if rel_path.is_absolute() {
        return Err("Absolute paths are not allowed");
    }
    for comp in rel_path.components() {
        if matches!(
            comp,
            std::path::Component::ParentDir | std::path::Component::Prefix(_)
        ) {
            return Err("Parent traversal is not allowed");
        }
    }
    Ok(cwd.join(rel_path))
}

pub async fn create_file_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<FileCreateRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let cwd_raw = req.cwd.as_deref().unwrap_or(".").trim();
    let root = PathBuf::from(if cwd_raw.is_empty() { "." } else { cwd_raw });
    let target = match resolve_safe_rel_path(&root, &req.path) {
        Ok(p) => p,
        Err(msg) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": msg })),
            )
                .into_response()
        }
    };
    if target.exists() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Target already exists" })),
        )
            .into_response();
    }
    if req.is_dir.unwrap_or(false) {
        if let Err(e) = fs::create_dir_all(&target) {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": format!("Failed to create folder: {e}") })),
            )
                .into_response();
        }
    } else {
        if let Some(parent) = target.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Err(e) = fs::write(&target, req.content.unwrap_or_default()) {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": format!("Failed to create file: {e}") })),
            )
                .into_response();
        }
    }
    Json(json!({ "ok": true })).into_response()
}

pub async fn rename_file_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<FileRenameRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let cwd_raw = req.cwd.as_deref().unwrap_or(".").trim();
    let root = PathBuf::from(if cwd_raw.is_empty() { "." } else { cwd_raw });
    let from = match resolve_safe_rel_path(&root, &req.from) {
        Ok(p) => p,
        Err(msg) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": msg })),
            )
                .into_response()
        }
    };
    let to = match resolve_safe_rel_path(&root, &req.to) {
        Ok(p) => p,
        Err(msg) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": msg })),
            )
                .into_response()
        }
    };
    if !from.exists() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Source path does not exist" })),
        )
            .into_response();
    }
    if let Some(parent) = to.parent() {
        let _ = fs::create_dir_all(parent);
    }
    match fs::rename(&from, &to) {
        Ok(_) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": format!("Rename failed: {e}") })),
        )
            .into_response(),
    }
}

pub async fn delete_file_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<FileDeleteRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let cwd_raw = req.cwd.as_deref().unwrap_or(".").trim();
    let root = PathBuf::from(if cwd_raw.is_empty() { "." } else { cwd_raw });
    let target = match resolve_safe_rel_path(&root, &req.path) {
        Ok(p) => p,
        Err(msg) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": msg })),
            )
                .into_response()
        }
    };
    if !target.exists() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Path does not exist" })),
        )
            .into_response();
    }
    let res = if target.is_dir() {
        fs::remove_dir_all(&target)
    } else {
        fs::remove_file(&target)
    };
    match res {
        Ok(_) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": format!("Delete failed: {e}") })),
        )
            .into_response(),
    }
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

        let replaced = replace_files_sync(
            &tmp,
            "Hello NioCM",
            "Hi NioCM",
            ReplaceFilesOptions {
                case_sensitive: true,
                whole_word: true,
                include_glob: Some("*.ts"),
                exclude_glob: None,
                dry_run: false,
            },
        );
        assert_eq!(replaced.len(), 1);
        assert_eq!(replaced[0].replacements, 1);
        let updated = fs::read_to_string(tmp.join("src/app.ts")).unwrap();
        assert!(updated.contains("Hi NioCM"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn resolve_safe_rel_path_blocks_traversal() {
        let base = Path::new("/tmp/workspace");
        assert!(resolve_safe_rel_path(base, "../secret").is_err());
        assert!(resolve_safe_rel_path(base, "src/main.rs").is_ok());
    }
}
