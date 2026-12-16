use crate::desk;
use axum::{
    extract::Query,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::HashSet,
    fs,
    path::{Path as StdPath, PathBuf},
    process::{Command, Stdio},
    sync::{LazyLock, Mutex},
    thread,
    time::Duration,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppStreamConfig {
    pub enabled: bool,
    pub allow_launch: bool,
    pub allow_input: bool,
    #[serde(default = "default_max_fps")]
    pub max_fps: u8,
    #[serde(default = "default_jpeg_quality")]
    pub jpeg_quality: u8,
    #[serde(default)]
    pub allowed_apps: Vec<String>,
}

fn default_max_fps() -> u8 {
    15
}

fn default_jpeg_quality() -> u8 {
    75
}

impl Default for AppStreamConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            allow_launch: false,
            allow_input: true,
            max_fps: default_max_fps(),
            jpeg_quality: default_jpeg_quality(),
            allowed_apps: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstalledAppEntry {
    pub id: String,
    pub name: String,
    pub exec_path: String,
    pub os: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OpenWindowEntry {
    pub window_id: String,
    pub title: String,
    pub process: String,
    pub pid: u32,
}

#[derive(Debug, Deserialize)]
pub struct InstalledAppsQuery {
    pub token: Option<String>,
    pub q: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct LaunchAppRequest {
    pub app_id: String,
}

#[derive(Debug, Deserialize)]
pub struct ControlWindowRequest {
    pub window_id: String,
    pub action: String, // "focus" | "resize" | "minimize" | "close"
    pub width: Option<u32>,
    pub height: Option<u32>,
}

static CONFIG_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn config_path() -> PathBuf {
    home_dir()
        .join(".nio")
        .join("niodb")
        .join("app_stream_config.json")
}

pub fn load_config() -> AppStreamConfig {
    let Ok(raw) = fs::read_to_string(config_path()) else {
        return AppStreamConfig::default();
    };
    serde_json::from_str::<AppStreamConfig>(&raw).unwrap_or_default()
}

pub fn save_config(cfg: &AppStreamConfig) {
    let path = config_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(cfg) {
        let _ = fs::write(path, bytes);
    }
}

pub fn is_app_allowed(cfg: &AppStreamConfig, name_or_proc: &str) -> bool {
    if cfg.allowed_apps.is_empty() {
        return true;
    }
    let hay = name_or_proc.to_lowercase();
    cfg.allowed_apps.iter().any(|rule| {
        let r = rule.trim().to_lowercase();
        !r.is_empty() && (r == "*" || hay.contains(&r))
    })
}

fn sanitize_id(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

pub fn parse_desktop_entry(raw: &str, path: &StdPath) -> Option<InstalledAppEntry> {
    let mut in_entry = false;
    let mut name = String::new();
    let mut exec = String::new();
    let mut no_display = false;
    let mut app_type = String::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_entry = trimmed == "[Desktop Entry]";
            continue;
        }
        if !in_entry || trimmed.starts_with('#') || trimmed.is_empty() {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            match k.trim() {
                "Name" if name.is_empty() => name = v.trim().to_string(),
                "Exec" if exec.is_empty() => exec = v.trim().to_string(),
                "NoDisplay" => no_display = v.trim().eq_ignore_ascii_case("true"),
                "Type" => app_type = v.trim().to_string(),
                _ => {}
            }
        }
    }

    if no_display || name.is_empty() || exec.is_empty() {
        return None;
    }
    if !app_type.is_empty() && !app_type.eq_ignore_ascii_case("Application") {
        return None;
    }
    let clean_exec = exec
        .split_whitespace()
        .filter(|tok| !tok.starts_with('%'))
        .collect::<Vec<_>>()
        .join(" ");

    Some(InstalledAppEntry {
        id: sanitize_id(&format!("linux-{}", name.to_lowercase())),
        name,
        exec_path: clean_exec,
        os: format!("linux:{}", path.file_name()?.to_string_lossy()),
    })
}

fn gather_lnk_files(dir: &StdPath, depth: usize, out: &mut Vec<InstalledAppEntry>) {
    if depth > 3 || out.len() >= 250 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            gather_lnk_files(&p, depth + 1, out);
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        {
            if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                let lower = stem.to_lowercase();
                if lower.contains("uninstall") || lower.contains("readme") {
                    continue;
                }
                out.push(InstalledAppEntry {
                    id: sanitize_id(&format!("win-{}", lower)),
                    name: stem.to_string(),
                    exec_path: p.to_string_lossy().to_string(),
                    os: "windows".to_string(),
                });
            }
        }
    }
}

pub fn discover_installed_apps() -> Vec<InstalledAppEntry> {
    let mut apps = Vec::new();
    let mut seen = HashSet::new();

    #[cfg(target_os = "windows")]
    {
        for env_key in ["ProgramData", "APPDATA"] {
            if let Some(base) = std::env::var_os(env_key) {
                let start_menu = PathBuf::from(base)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Start Menu")
                    .join("Programs");
                gather_lnk_files(&start_menu, 0, &mut apps);
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        let roots = [
            PathBuf::from("/Applications"),
            PathBuf::from("/System/Applications"),
            home_dir().join("Applications"),
        ];
        for root in roots {
            if let Ok(rd) = fs::read_dir(&root) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|e| e.to_str()) == Some("app") {
                        if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                            apps.push(InstalledAppEntry {
                                id: sanitize_id(&format!("mac-{}", stem.to_lowercase())),
                                name: stem.to_string(),
                                exec_path: p.to_string_lossy().to_string(),
                                os: "macos".to_string(),
                            });
                        }
                    }
                }
            }
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let roots = [
            PathBuf::from("/usr/share/applications"),
            home_dir().join(".local").join("share").join("applications"),
        ];
        for root in roots {
            if let Ok(rd) = fs::read_dir(&root) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|e| e.to_str()) == Some("desktop") {
                        if let Ok(raw) = fs::read_to_string(&p) {
                            if let Some(app) = parse_desktop_entry(&raw, &p) {
                                apps.push(app);
                            }
                        }
                    }
                }
            }
        }
    }

    // Keep unused helper compiled across non-Windows targets cleanly
    let _ = gather_lnk_files as fn(&StdPath, usize, &mut Vec<InstalledAppEntry>);

    apps.retain(|a| seen.insert(a.id.clone()));
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

pub fn list_open_windows() -> Vec<OpenWindowEntry> {
    #[cfg(target_os = "windows")]
    {
        let ps = "Get-Process | Where-Object { $_.MainWindowHandle -ne 0 -and $_.MainWindowTitle -ne '' } | ForEach-Object { \"$($_.MainWindowHandle)|$($_.Id)|$($_.ProcessName)|$($_.MainWindowTitle)\" }";
        if let Ok(out) = Command::new("powershell")
            .args(["-NoProfile", "-Command", ps])
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            return text
                .lines()
                .filter_map(|line| {
                    let parts: Vec<&str> = line.splitn(4, '|').collect();
                    if parts.len() == 4 {
                        Some(OpenWindowEntry {
                            window_id: parts[0].trim().to_string(),
                            pid: parts[1].trim().parse().unwrap_or(0),
                            process: parts[2].trim().to_string(),
                            title: parts[3].trim().to_string(),
                        })
                    } else {
                        None
                    }
                })
                .collect();
        }
    }

    #[cfg(target_os = "macos")]
    {
        let script = r#"tell application "System Events" to get {name, unix id} of every process whose visible is true"#;
        if let Ok(out) = Command::new("osascript").args(["-e", script]).output() {
            let text = String::from_utf8_lossy(&out.stdout);
            return text
                .split(',')
                .enumerate()
                .filter_map(|(i, s)| {
                    let t = s.trim();
                    if t.is_empty() || t.chars().all(|c| c.is_ascii_digit()) {
                        return None;
                    }
                    Some(OpenWindowEntry {
                        window_id: format!("mac-{i}-{t}"),
                        title: t.to_string(),
                        process: t.to_string(),
                        pid: 0,
                    })
                })
                .collect();
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Ok(out) = Command::new("wmctrl").args(["-lp"]).output() {
            let text = String::from_utf8_lossy(&out.stdout);
            return text
                .lines()
                .filter_map(|line| {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if parts.len() >= 5 {
                        Some(OpenWindowEntry {
                            window_id: parts[0].to_string(),
                            pid: parts[2].parse().unwrap_or(0),
                            process: parts[3].to_string(),
                            title: parts[4..].join(" "),
                        })
                    } else {
                        None
                    }
                })
                .collect();
        }
    }

    Vec::new()
}

fn spawn_validated_app(app: &InstalledAppEntry) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        Command::new("cmd")
            .args(["/C", "start", "", &app.exec_path])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to launch {}: {e}", app.name))?;
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .args(["-a", &app.exec_path])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to launch {}: {e}", app.name))?;
        return Ok(());
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut parts = app.exec_path.split_whitespace();
        let Some(bin) = parts.next() else {
            return Err("Empty Exec command".to_string());
        };
        let rest: Vec<&str> = parts.collect();
        Command::new(bin)
            .args(rest)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to launch {}: {e}", app.name))?;
        Ok(())
    }
}

fn control_window_sync(req: &ControlWindowRequest) -> Result<(), String> {
    let action = req.action.trim().to_lowercase();
    if !matches!(action.as_str(), "focus" | "resize" | "minimize" | "close") {
        return Err("Unsupported window action".to_string());
    }
    let wid = req.window_id.trim();
    if wid.is_empty() {
        return Err("window_id is required".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        let hwnd_num: i64 = wid
            .parse()
            .map_err(|_| "Invalid Windows HWND".to_string())?;
        let ps = match action.as_str() {
            "focus" => format!(
                "$sig='[DllImport(\"user32.dll\")] public static extern bool SetForegroundWindow(IntPtr h);'; $t=Add-Type -MemberDefinition $sig -Name W32 -Namespace Nio -PassThru; $t::SetForegroundWindow([IntPtr]{hwnd_num}) | Out-Null"
            ),
            "minimize" => format!(
                "$sig='[DllImport(\"user32.dll\")] public static extern bool ShowWindow(IntPtr h, int c);'; $t=Add-Type -MemberDefinition $sig -Name W32Min -Namespace Nio -PassThru; $t::ShowWindow([IntPtr]{hwnd_num}, 6) | Out-Null"
            ),
            "resize" => {
                let w = req.width.unwrap_or(1280).clamp(320, 3840);
                let h = req.height.unwrap_or(800).clamp(240, 2160);
                format!(
                    "$sig='[DllImport(\"user32.dll\")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int ht, bool r);'; $t=Add-Type -MemberDefinition $sig -Name W32Res -Namespace Nio -PassThru; $t::MoveWindow([IntPtr]{hwnd_num}, 0, 0, {w}, {h}, $true) | Out-Null"
                )
            }
            "close" => format!(
                "$p = Get-Process | Where-Object {{ $_.MainWindowHandle -eq {hwnd_num} }} | Select-Object -First 1; if ($p) {{ $p.CloseMainWindow() | Out-Null }}"
            ),
            _ => unreachable!(),
        };
        Command::new("powershell")
            .args(["-NoProfile", "-Command", &ps])
            .status()
            .map_err(|e| format!("Window control failed: {e}"))?;
        return Ok(());
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let status = match action.as_str() {
            "focus" => Command::new("wmctrl").args(["-ia", wid]).status(),
            "minimize" => Command::new("xdotool")
                .args(["windowminimize", wid])
                .status(),
            "resize" => {
                let w = req.width.unwrap_or(1280).clamp(320, 3840);
                let h = req.height.unwrap_or(800).clamp(240, 2160);
                Command::new("wmctrl")
                    .args(["-ir", wid, "-e", &format!("0,-1,-1,{w},{h}")])
                    .status()
            }
            "close" => Command::new("wmctrl").args(["-ic", wid]).status(),
            _ => unreachable!(),
        };
        status.map_err(|e| format!("Window control failed: {e}"))?;
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        let _ = (req.width, req.height);
        Ok(())
    }
}

pub async fn get_config_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let _g = CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let cfg = load_config();
    Json(json!({ "ok": true, "config": cfg })).into_response()
}

pub async fn set_config_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(mut cfg): Json<AppStreamConfig>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    cfg.max_fps = cfg.max_fps.clamp(1, 60);
    cfg.jpeg_quality = cfg.jpeg_quality.clamp(30, 95);
    cfg.allowed_apps = cfg
        .allowed_apps
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let _g = CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    save_config(&cfg);
    Json(json!({ "ok": true, "config": cfg })).into_response()
}

pub async fn list_installed_handler(
    headers: HeaderMap,
    Query(query): Query<InstalledAppsQuery>,
) -> Response {
    let tq = desk::TokenQuery {
        token: query.token.clone(),
    };
    if !desk::is_authorized(&headers, Some(&tq)) {
        return desk::unauthorized_response();
    }
    let cfg = load_config();
    if !cfg.enabled || !cfg.allow_launch {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({
                "ok": false,
                "error": "App launching is disabled on this Desk (enable Share Desk Apps & Allow Launch in Settings)"
            })),
        )
            .into_response();
    }
    let needle = query.q.unwrap_or_default().trim().to_lowercase();
    let apps = tokio::task::spawn_blocking(move || {
        discover_installed_apps()
            .into_iter()
            .filter(|a| is_app_allowed(&cfg, &a.name))
            .filter(|a| needle.is_empty() || a.name.to_lowercase().contains(&needle))
            .take(100)
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();

    Json(json!({ "ok": true, "apps": apps })).into_response()
}

pub async fn list_windows_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let cfg = load_config();
    if !cfg.enabled {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({
                "ok": false,
                "error": "App streaming is disabled on this Desk (enable Share Desk Apps in Settings)"
            })),
        )
            .into_response();
    }
    let allow_input = cfg.allow_input;
    let windows = tokio::task::spawn_blocking(move || {
        list_open_windows()
            .into_iter()
            .filter(|w| is_app_allowed(&cfg, &w.process) || is_app_allowed(&cfg, &w.title))
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();

    Json(json!({ "ok": true, "windows": windows, "allow_input": allow_input })).into_response()
}

pub async fn launch_app_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<LaunchAppRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let cfg = load_config();
    if !cfg.enabled || !cfg.allow_launch {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({
                "ok": false,
                "error": "App launching is disabled on this Desk"
            })),
        )
            .into_response();
    }
    let app_id = req.app_id.trim().to_string();
    let res =
        tokio::task::spawn_blocking(move || -> Result<serde_json::Value, (StatusCode, String)> {
            let installed = discover_installed_apps();
            let Some(app) = installed.into_iter().find(|a| a.id == app_id) else {
                return Err((StatusCode::NOT_FOUND, "Unknown app_id".to_string()));
            };
            if !is_app_allowed(&cfg, &app.name) {
                return Err((
                    StatusCode::FORBIDDEN,
                    "App blocked by Desk allowlist".to_string(),
                ));
            }

            let before: HashSet<String> = list_open_windows()
                .into_iter()
                .map(|w| w.window_id)
                .collect();
            spawn_validated_app(&app).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

            // Poll up to ~3s for splash-screen / multi-process window emergence
            let needle = app.name.to_lowercase();
            let mut matched: Option<OpenWindowEntry> = None;
            for _ in 0..8 {
                thread::sleep(Duration::from_millis(350));
                let now_wins = list_open_windows();
                if let Some(w) = now_wins
                    .iter()
                    .find(|w| !before.contains(&w.window_id))
                    .or_else(|| {
                        now_wins.iter().find(|w| {
                            w.title.to_lowercase().contains(&needle)
                                || w.process.to_lowercase().contains(&needle)
                        })
                    })
                {
                    matched = Some(w.clone());
                    break;
                }
            }

            Ok(json!({ "ok": true, "app": app, "window": matched }))
        })
        .await;

    match res {
        Ok(Ok(val)) => Json(val).into_response(),
        Ok(Err((code, msg))) => (code, Json(json!({ "ok": false, "error": msg }))).into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": "Launch task failed" })),
        )
            .into_response(),
    }
}

pub async fn control_window_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<ControlWindowRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let cfg = load_config();
    if !cfg.enabled || !cfg.allow_input {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({
                "ok": false,
                "error": "Remote window control is disabled on this Desk"
            })),
        )
            .into_response();
    }
    match tokio::task::spawn_blocking(move || control_window_sync(&req)).await {
        Ok(Ok(())) => Json(json!({ "ok": true })).into_response(),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": "Control task failed" })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_disabled_and_safe() {
        let cfg = AppStreamConfig::default();
        assert!(!cfg.enabled);
        assert!(!cfg.allow_launch);
        assert!(cfg.allow_input);
        assert_eq!(cfg.max_fps, 15);
    }

    #[test]
    fn allowed_apps_filter_enforces_allowlist_case_insensitively() {
        let mut cfg = AppStreamConfig::default();
        assert!(is_app_allowed(&cfg, "Xcode"));
        cfg.allowed_apps = vec!["code".to_string(), "chrome".to_string()];
        assert!(is_app_allowed(&cfg, "Visual Studio Code"));
        assert!(is_app_allowed(&cfg, "Google Chrome"));
        assert!(!is_app_allowed(&cfg, "Terminal"));
    }

    #[test]
    fn parse_desktop_entry_extracts_name_and_skips_nodisplay() {
        let valid = "[Desktop Entry]\nType=Application\nName=Firefox\nExec=firefox %u\n";
        let parsed = parse_desktop_entry(valid, StdPath::new("/usr/share/applications/ff.desktop"));
        assert_eq!(parsed.as_ref().unwrap().name, "Firefox");
        assert_eq!(parsed.as_ref().unwrap().exec_path, "firefox");

        let hidden =
            "[Desktop Entry]\nType=Application\nName=Helper\nExec=helper\nNoDisplay=true\n";
        assert!(parse_desktop_entry(hidden, StdPath::new("h.desktop")).is_none());
    }
}
