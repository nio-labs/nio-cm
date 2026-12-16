use crate::{desk, share};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path as AxumPath, Query,
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::HashSet,
    fs,
    hash::{Hash, Hasher},
    path::{Path as StdPath, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, LazyLock, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

#[cfg(target_os = "windows")]
use std::io::{BufRead, BufReader, Write};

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
    pub ghost_display: bool,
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
            ghost_display: false,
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

#[allow(dead_code)]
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

fn spawn_validated_app(app: &InstalledAppEntry, ghost_display: bool) -> Result<(), String> {
    let _ = ghost_display;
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
        let mut cmd = Command::new(bin);
        cmd.args(rest).stdout(Stdio::null()).stderr(Stdio::null());
        if ghost_display {
            // Best-effort isolated Xvfb virtual display :99 so remote streams don't hijack host cursor
            let _ = Command::new("Xvfb")
                .args([":99", "-screen", "0", "1280x800x24"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            cmd.env("DISPLAY", ":99");
        }
        cmd.spawn()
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
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        let _ = (req.width, req.height);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Phase 2: /ws/app-stream Binary Frame Capture & Input Injection
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct AppStreamQuery {
    pub window_id: String,
    pub token: Option<String>,
    pub st: Option<String>,
}

#[allow(dead_code)]
pub fn map_windows_sendkeys(
    key: &str,
    ctrl_or_meta: bool,
    shift: bool,
    alt: bool,
) -> Option<String> {
    if key.is_empty() {
        return None;
    }
    let base = match key {
        "Enter" => "{ENTER}".to_string(),
        "Backspace" => "{BACKSPACE}".to_string(),
        "Tab" => "{TAB}".to_string(),
        "Escape" => "{ESC}".to_string(),
        "ArrowUp" => "{UP}".to_string(),
        "ArrowDown" => "{DOWN}".to_string(),
        "ArrowLeft" => "{LEFT}".to_string(),
        "ArrowRight" => "{RIGHT}".to_string(),
        k if k.len() == 1 => k
            .replace('+', "{+}")
            .replace('^', "{^}")
            .replace('%', "{%}"),
        _ => return None,
    };
    let mut prefix = String::new();
    if ctrl_or_meta {
        prefix.push('^');
    }
    if alt {
        prefix.push('%');
    }
    if shift && base.len() > 1 {
        prefix.push('+');
    }
    Some(format!("{prefix}{base}"))
}

fn frame_hash(bytes: &[u8]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

fn encode_binary_frame(width: u32, height: u32, jpeg: &[u8]) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(9 + jpeg.len());
    pkt.push(0x01);
    pkt.extend_from_slice(&width.to_be_bytes());
    pkt.extend_from_slice(&height.to_be_bytes());
    pkt.extend_from_slice(jpeg);
    pkt
}

#[cfg(target_os = "windows")]
struct WinCaptureWorker {
    stdin: std::process::ChildStdin,
    stdout: BufReader<std::process::ChildStdout>,
    child: std::process::Child,
}

#[cfg(target_os = "windows")]
impl WinCaptureWorker {
    fn spawn(hwnd_num: i64, quality: u8) -> Option<Self> {
        let script = format!(
            r#"
Add-Type -AssemblyName System.Drawing
$sig = @'
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
[DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
[DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
public struct RECT {{ public int Left; public int Top; public int Right; public int Bottom; }}
'@
$w32 = Add-Type -MemberDefinition $sig -Name NioCap -Namespace Nio -PassThru
$enc = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object {{ $_.MimeType -eq 'image/jpeg' }} | Select-Object -First 1
$ep = New-Object System.Drawing.Imaging.EncoderParameters(1)
$ep.Param[0] = New-Object System.Drawing.Imaging.EncoderParameter([System.Drawing.Imaging.Encoder]::Quality, [long]{quality})
$h = [IntPtr]{hwnd_num}
while ($true) {{
  $line = [Console]::In.ReadLine()
  if ($null -eq $line -or $line -eq 'QUIT') {{ break }}
  if (-not $w32::IsWindow($h)) {{ [Console]::Out.WriteLine('CLOSED'); [Console]::Out.Flush(); break }}
  $r = New-Object Nio.NioCap+RECT
  if (-not $w32::GetWindowRect($h, [ref]$r)) {{ [Console]::Out.WriteLine('ERR'); [Console]::Out.Flush(); continue }}
  $w = [Math]::Max(1, $r.Right - $r.Left)
  $ht = [Math]::Max(1, $r.Bottom - $r.Top)
  $bmp = New-Object System.Drawing.Bitmap($w, $ht)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $hdc = $g.GetHdc()
  $ok = $w32::PrintWindow($h, $hdc, 2)
  $g.ReleaseHdc($hdc)
  if (-not $ok) {{ $g.CopyFromScreen($r.Left, $r.Top, 0, 0, $bmp.Size) }}
  $ms = New-Object System.IO.MemoryStream
  $bmp.Save($ms, $enc, $ep)
  $b64 = [Convert]::ToBase64String($ms.ToArray())
  $g.Dispose(); $bmp.Dispose(); $ms.Dispose()
  [Console]::Out.WriteLine("$w|$ht|$b64")
  [Console]::Out.Flush()
}}
"#
        );
        let mut child = Command::new("powershell")
            .args(["-NoProfile", "-Command", &script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdin = child.stdin.take()?;
        let stdout = BufReader::new(child.stdout.take()?);
        Some(Self {
            stdin,
            stdout,
            child,
        })
    }

    fn capture(&mut self) -> Result<Option<(u32, u32, Vec<u8>)>, ()> {
        if self.stdin.write_all(b"CAP\n").is_err() || self.stdin.flush().is_err() {
            return Err(());
        }
        let mut line = String::new();
        if self.stdout.read_line(&mut line).unwrap_or(0) == 0 {
            return Err(());
        }
        let trimmed = line.trim();
        if trimmed == "CLOSED" {
            return Err(());
        }
        let parts: Vec<&str> = trimmed.splitn(3, '|').collect();
        if parts.len() != 3 {
            return Ok(None);
        }
        let w: u32 = parts[0].parse().unwrap_or(0);
        let h: u32 = parts[1].parse().unwrap_or(0);
        let bytes = B64.decode(parts[2]).map_err(|_| ())?;
        Ok(Some((w, h, bytes)))
    }
}

#[cfg(target_os = "windows")]
impl Drop for WinCaptureWorker {
    fn drop(&mut self) {
        let _ = self.stdin.write_all(b"QUIT\n");
        let _ = self.child.kill();
    }
}

fn inject_input_event(window_id: &str, msg: &serde_json::Value) {
    let kind = msg.get("type").and_then(|v| v.as_str()).unwrap_or("");
    #[cfg(target_os = "windows")]
    {
        let Ok(hwnd_num) = window_id.trim().parse::<i64>() else {
            return;
        };
        if kind == "mouse" {
            let nx = msg
                .get("x")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.5)
                .clamp(0.0, 1.0);
            let ny = msg
                .get("y")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.5)
                .clamp(0.0, 1.0);
            let action = msg.get("action").and_then(|v| v.as_str()).unwrap_or("move");
            let button = msg.get("button").and_then(|v| v.as_str()).unwrap_or("left");
            let delta_y = msg.get("deltaY").and_then(|v| v.as_i64()).unwrap_or(0);
            let flags = match (action, button) {
                ("down", "right") => 0x0008,
                ("up", "right") => 0x0010,
                ("down", _) => 0x0002,
                ("up", _) => 0x0004,
                ("wheel", _) => 0x0800,
                _ => 0,
            };
            let wheel_data = if action == "wheel" {
                if delta_y > 0 {
                    -120
                } else {
                    120
                }
            } else {
                0
            };
            let ps = format!(
                r#"$sig='[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r); [DllImport("user32.dll")] public static extern bool SetCursorPos(int X, int Y); [DllImport("user32.dll")] public static extern void mouse_event(int f, int dx, int dy, int d, int e); [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h); public struct RECT {{ public int Left; public int Top; public int Right; public int Bottom; }}'; $t=Add-Type -MemberDefinition $sig -Name W32In -Namespace Nio -PassThru; $r=New-Object Nio.W32In+RECT; if($t::GetWindowRect([IntPtr]{hwnd_num}, [ref]$r)) {{ $tx=[int]($r.Left + ({nx}*($r.Right-$r.Left))); $ty=[int]($r.Top + ({ny}*($r.Bottom-$r.Top))); if({flags} -ne 0){{ $t::SetForegroundWindow([IntPtr]{hwnd_num})|Out-Null }}; $t::SetCursorPos($tx,$ty)|Out-Null; if({flags} -ne 0){{ $t::mouse_event({flags},0,0,{wheel_data},0) }} }}"#
            );
            let _ = Command::new("powershell")
                .args(["-NoProfile", "-Command", &ps])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        } else if kind == "key" {
            let action = msg.get("action").and_then(|v| v.as_str()).unwrap_or("down");
            if action != "down" {
                return;
            }
            let key = msg.get("key").and_then(|v| v.as_str()).unwrap_or("");
            let ctrl_or_meta = msg.get("ctrl").and_then(|v| v.as_bool()).unwrap_or(false)
                || msg.get("meta").and_then(|v| v.as_bool()).unwrap_or(false);
            let shift = msg.get("shift").and_then(|v| v.as_bool()).unwrap_or(false);
            let alt = msg.get("alt").and_then(|v| v.as_bool()).unwrap_or(false);
            let Some(mapped) = map_windows_sendkeys(key, ctrl_or_meta, shift, alt) else {
                return;
            };
            let escaped = mapped.replace('\'', "''");
            let ps = format!(
                "Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.SendKeys]::SendWait('{escaped}')"
            );
            let _ = Command::new("powershell")
                .args(["-NoProfile", "-Command", &ps])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if kind == "key" && msg.get("action").and_then(|v| v.as_str()) == Some("down") {
            if let Some(key) = msg.get("key").and_then(|v| v.as_str()) {
                let _ = Command::new("xdotool")
                    .args(["key", "--window", window_id, key])
                    .spawn();
            }
        } else if kind == "mouse" {
            let _ = Command::new("xdotool")
                .args(["windowactivate", window_id])
                .spawn();
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (window_id, kind, msg);
    }
}

pub async fn ws_app_stream_handler(
    ws: WebSocketUpgrade,
    headers: HeaderMap,
    Query(query): Query<AppStreamQuery>,
) -> Response {
    let window_id = query.window_id.trim().to_string();
    if window_id.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "window_id is required" })),
        )
            .into_response();
    }
    let tq = desk::TokenQuery {
        token: query.token.clone(),
    };
    let mut cfg = load_config();
    let expected_share_sid = format!("app:{window_id}");
    if !desk::is_authorized(&headers, Some(&tq)) {
        match share::validate_share_token(query.st.as_deref()) {
            Some(scope) if scope.session_id == expected_share_sid => {
                if scope.read_only {
                    cfg.allow_input = false;
                }
            }
            _ => return desk::unauthorized_response(),
        }
    }
    if !cfg.enabled {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "ok": false, "error": "App streaming is disabled on this Desk" })),
        )
            .into_response();
    }

    ws.on_upgrade(move |socket| handle_app_stream_socket(socket, window_id, cfg))
}

fn capture_single_snapshot(window_id: &str, quality: u8) -> Result<(u32, u32, Vec<u8>), String> {
    #[cfg(target_os = "windows")]
    {
        let hwnd = window_id
            .trim()
            .parse::<i64>()
            .map_err(|_| "Invalid Windows HWND".to_string())?;
        let mut worker = WinCaptureWorker::spawn(hwnd, quality)
            .ok_or_else(|| "Failed to spawn Windows capture worker".to_string())?;
        match worker.capture() {
            Ok(Some(res)) => Ok(res),
            Ok(None) => Err("Empty capture frame".to_string()),
            Err(()) => Err("Target window is closed or unreachable".to_string()),
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = quality;
        let tmp = std::env::temp_dir().join(format!("niocm_snap_{}.jpg", std::process::id()));
        let ok = Command::new("screencapture")
            .args(["-l", window_id, "-t", "jpg", "-x", &tmp.to_string_lossy()])
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            let bytes = fs::read(&tmp).unwrap_or_default();
            let _ = fs::remove_file(&tmp);
            if !bytes.is_empty() {
                return Ok((1280, 800, bytes));
            }
        }
        Err("Failed to capture macOS window".to_string())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = quality;
        let out = Command::new("import")
            .args(["-window", window_id, "jpg:-"])
            .output()
            .map_err(|e| format!("Capture command failed: {e}"))?;
        if out.status.success() && !out.stdout.is_empty() {
            Ok((1280, 800, out.stdout))
        } else {
            Err("Failed to capture Linux window".to_string())
        }
    }
}

pub async fn snapshot_window_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    AxumPath(window_id): AxumPath<String>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let cfg = load_config();
    if !cfg.enabled {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "ok": false, "error": "App streaming is disabled on this Desk" })),
        )
            .into_response();
    }
    let wid = window_id.trim().to_string();
    let quality = cfg.jpeg_quality;
    match tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let (w, h, bytes) = capture_single_snapshot(&wid, quality)?;
        let dir = home_dir()
            .join(".nio")
            .join("storage")
            .join("app_snapshots");
        let _ = fs::create_dir_all(&dir);
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let file = dir.join(format!("{}_{}.jpg", sanitize_id(&wid), ts));
        let _ = fs::write(&file, &bytes);
        Ok(json!({
            "ok": true,
            "window_id": wid,
            "width": w,
            "height": h,
            "mime": "image/jpeg",
            "path": file.to_string_lossy(),
            "data_base64": B64.encode(&bytes),
        }))
    })
    .await
    {
        Ok(Ok(val)) => Json(val).into_response(),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": "Snapshot failed" })),
        )
            .into_response(),
    }
}

pub async fn input_window_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    AxumPath(window_id): AxumPath<String>,
    Json(payload): Json<serde_json::Value>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let cfg = load_config();
    if !cfg.enabled || !cfg.allow_input {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "ok": false, "error": "Remote window input is disabled on this Desk" })),
        )
            .into_response();
    }
    let wid = window_id.trim().to_string();
    let _ = tokio::task::spawn_blocking(move || inject_input_event(&wid, &payload)).await;
    Json(json!({ "ok": true })).into_response()
}

async fn handle_app_stream_socket(socket: WebSocket, window_id: String, cfg: AppStreamConfig) {
    let (mut ws_tx, mut ws_rx) = socket.split();
    let meta = json!({
        "type": "meta",
        "window_id": window_id,
        "allow_input": cfg.allow_input,
        "fps": cfg.max_fps,
    });
    if ws_tx.send(Message::Text(meta.to_string())).await.is_err() {
        return;
    }

    // Latest-frame slot (never queues stale frames behind slow clients)
    let (frame_tx, mut frame_rx) = tokio::sync::watch::channel::<Option<Vec<u8>>>(None);
    let stop_flag = Arc::new(AtomicBool::new(false));
    let wake_flag = Arc::new(AtomicBool::new(true));
    let closed_flag = Arc::new(AtomicBool::new(false));
    let slow_flag = Arc::new(AtomicBool::new(false));

    let cap_stop = stop_flag.clone();
    let cap_wake = wake_flag.clone();
    let cap_closed = closed_flag.clone();
    let cap_slow = slow_flag.clone();
    let cap_wid = window_id.clone();
    let fps = cfg.max_fps.clamp(1, 30) as u64;
    let quality = cfg.jpeg_quality;

    thread::spawn(move || {
        let interval = Duration::from_millis(1000 / fps);
        let mut last_hash = 0u64;
        let mut last_change = Instant::now();

        #[cfg(target_os = "windows")]
        let mut worker = cap_wid
            .parse::<i64>()
            .ok()
            .and_then(|h| WinCaptureWorker::spawn(h, quality));

        #[cfg(not(target_os = "windows"))]
        let _ = quality;

        while !cap_stop.load(Ordering::Relaxed) {
            let captured: Result<Option<(u32, u32, Vec<u8>)>, ()> = {
                #[cfg(target_os = "windows")]
                {
                    if let Some(ref mut w) = worker {
                        w.capture()
                    } else {
                        Err(())
                    }
                }
                #[cfg(target_os = "macos")]
                {
                    let tmp =
                        std::env::temp_dir().join(format!("niocm_cap_{}.jpg", std::process::id()));
                    let ok = Command::new("screencapture")
                        .args(["-l", &cap_wid, "-t", "jpg", "-x", &tmp.to_string_lossy()])
                        .status()
                        .is_ok_and(|s| s.success());
                    if ok {
                        let bytes = fs::read(&tmp).unwrap_or_default();
                        let _ = fs::remove_file(&tmp);
                        if bytes.is_empty() {
                            Ok(None)
                        } else {
                            Ok(Some((1280, 800, bytes)))
                        }
                    } else {
                        Ok(None)
                    }
                }
                #[cfg(all(unix, not(target_os = "macos")))]
                {
                    let out = Command::new("import")
                        .args(["-window", &cap_wid, "jpg:-"])
                        .output();
                    if let Ok(o) = out {
                        if o.status.success() && !o.stdout.is_empty() {
                            Ok(Some((1280, 800, o.stdout)))
                        } else {
                            Ok(None)
                        }
                    } else {
                        Ok(None)
                    }
                }
            };

            match captured {
                Err(()) => {
                    cap_closed.store(true, Ordering::Relaxed);
                    break;
                }
                Ok(Some((w, h, jpeg))) => {
                    let hval = frame_hash(&jpeg);
                    if hval != last_hash || cap_wake.swap(false, Ordering::Relaxed) {
                        last_hash = hval;
                        last_change = Instant::now();
                        let _ = frame_tx.send(Some(encode_binary_frame(w, h, &jpeg)));
                    }
                }
                Ok(None) => {}
            }

            // Idle-freeze: drop to ~1fps if unchanged for > 1.2s; halve FPS under slow WS backpressure
            let sleep_dur = if last_change.elapsed() > Duration::from_millis(1200) {
                Duration::from_millis(800)
            } else if cap_slow.load(Ordering::Relaxed) {
                interval.saturating_mul(2)
            } else {
                interval
            };
            thread::sleep(sleep_dur);
        }
    });

    loop {
        tokio::select! {
            changed = frame_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                let frame = frame_rx.borrow_and_update().clone();
                if let Some(bytes) = frame {
                    let t0 = Instant::now();
                    if ws_tx.send(Message::Binary(bytes)).await.is_err() {
                        break;
                    }
                    slow_flag.store(t0.elapsed() > Duration::from_millis(90), Ordering::Relaxed);
                }
                if closed_flag.load(Ordering::Relaxed) {
                    let _ = ws_tx.send(Message::Text(json!({ "type": "window_closed" }).to_string())).await;
                    break;
                }
            }
            incoming = ws_rx.next() => {
                match incoming {
                    Some(Ok(Message::Text(txt))) => {
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&txt) {
                            wake_flag.store(true, Ordering::Relaxed);
                            let msg_type = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
                            if cfg.allow_input {
                                if msg_type == "resize_viewport" {
                                    let w = val.get("width").and_then(|v| v.as_u64()).map(|n| n as u32);
                                    let h = val.get("height").and_then(|v| v.as_u64()).map(|n| n as u32);
                                    let req = ControlWindowRequest {
                                        window_id: window_id.clone(),
                                        action: "resize".to_string(),
                                        width: w,
                                        height: h,
                                    };
                                    tokio::task::spawn_blocking(move || { let _ = control_window_sync(&req); });
                                } else if msg_type == "mouse" || msg_type == "key" {
                                    let wid = window_id.clone();
                                    tokio::task::spawn_blocking(move || inject_input_event(&wid, &val));
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    _ => {}
                }
            }
        }
    }

    stop_flag.store(true, Ordering::Relaxed);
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
            spawn_validated_app(&app, cfg.ghost_display)
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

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

    #[test]
    fn binary_frame_encodes_header_and_payload() {
        let pkt = encode_binary_frame(1280, 720, b"jpgdata");
        assert_eq!(pkt[0], 0x01);
        assert_eq!(u32::from_be_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]), 1280);
        assert_eq!(u32::from_be_bytes([pkt[5], pkt[6], pkt[7], pkt[8]]), 720);
        assert_eq!(&pkt[9..], b"jpgdata");
    }

    #[test]
    fn cross_os_shortcut_maps_meta_to_ctrl() {
        assert_eq!(
            map_windows_sendkeys("c", true, false, false).as_deref(),
            Some("^c")
        );
        assert_eq!(
            map_windows_sendkeys("Enter", false, false, true).as_deref(),
            Some("%{ENTER}")
        );
    }
}
