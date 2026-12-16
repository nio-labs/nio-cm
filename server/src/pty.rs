use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;

pub const RING_CAP: usize = 256 * 1024;
const FEED_CAP: usize = 256;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PtySession {
    pub id: String,
    pub pid: u32,
}

#[derive(Debug, Clone, Default)]
pub struct PtySpawnOptions {
    pub shell: Option<String>,
    pub args: Option<Vec<String>>,
    pub cwd: Option<String>,
    pub cols: u32,
    pub rows: u32,
    pub env: Option<HashMap<String, String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachInfo {
    pub pid: u32,
    pub from: u64,
    pub end: u64,
    pub truncated: bool,
}

#[derive(Debug)]
pub enum SubMsg {
    Out { from: u64, data: Vec<u8> },
    Exit { code: Option<i32> },
}

enum Ctrl {
    Subscribe { tx: mpsc::Sender<SubMsg>, from: u64 },
    Unsubscribe,
}

enum Out {
    Data(Vec<u8>),
    Eof(Option<i32>),
}

pub struct SessionState {
    pub exited: bool,
    pub exit_code: Option<i32>,
    pub total: u64,
    pub detached_at: Option<std::time::Instant>,
    pub last_output_ms: u128,
    pub has_bell: bool,
    ring: VecDeque<u8>,
    ring_start: u64,
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

impl SessionState {
    fn new() -> Self {
        Self {
            exited: false,
            exit_code: None,
            total: 0,
            detached_at: None,
            last_output_ms: now_ms(),
            has_bell: false,
            ring: VecDeque::new(),
            ring_start: 0,
        }
    }

    fn push(&mut self, bytes: &[u8]) {
        if bytes.contains(&0x07) {
            self.has_bell = true;
        }
        self.last_output_ms = now_ms();
        self.ring.extend(bytes.iter().copied());
        while self.ring.len() > RING_CAP {
            self.ring.pop_front();
            self.ring_start += 1;
        }
        self.total += bytes.len() as u64;
    }

    pub fn ring_start(&self) -> u64 {
        self.ring_start
    }

    fn replay_from(&self, from: u64) -> (u64, Vec<u8>) {
        let start = self.ring_start.max(from);
        let skip = (start - self.ring_start) as usize;
        let raw: Vec<u8> = self.ring.iter().skip(skip).copied().collect();
        // Strip terminal capability/cursor queries from historical replay so xterm.js
        // does not emit phantom CPR (`\x1b[row;colR`) replies into the shell prompt.
        let text = String::from_utf8_lossy(&raw)
            .replace("\x1b[6n", "")
            .replace("\x1b[?6n", "")
            .replace("\x1b[0c", "")
            .replace("\x1b[c", "")
            .replace("\x1b[>c", "");
        (start, text.into_bytes())
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct PtySessionInfo {
    pub session_id: String,
    pub pid: u32,
    pub shell: String,
    pub cwd: String,
    pub exited: bool,
    pub exit_code: Option<i32>,
    pub status: String,
    pub last_output_ms: u128,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PaneSnapshot {
    pub session_id: String,
    pub shell: String,
    pub cwd: String,
    pub scrollback_tail: String,
    pub saved_at_ms: u128,
}

fn snapshots_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)?;
    Some(home.join(".nio").join("niodb").join("pane_snapshots.json"))
}

pub fn load_snapshots() -> Vec<PaneSnapshot> {
    let Some(path) = snapshots_path() else {
        return Vec::new();
    };
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Vec<PaneSnapshot>>(&raw).ok())
        .unwrap_or_default()
}

fn take_snapshot_for_session(session_id: &str) -> Option<PaneSnapshot> {
    let path = snapshots_path()?;
    let mut all = load_snapshots();
    let idx = all.iter().position(|s| s.session_id == session_id)?;
    let found = all.remove(idx);
    if let Ok(bytes) = serde_json::to_vec_pretty(&all) {
        let _ = std::fs::write(path, bytes);
    }
    Some(found)
}

struct Session {
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    child: Arc<Mutex<Box<dyn Child + Send + Sync>>>,
    pid: u32,
    shell: String,
    cwd: String,
    #[allow(dead_code)]
    feed: mpsc::Sender<Out>,
    ctrl: mpsc::UnboundedSender<Ctrl>,
    state: Arc<Mutex<SessionState>>,
    #[allow(dead_code)]
    task: tokio::task::JoinHandle<()>,
}

pub struct PtyManager {
    sessions: HashMap<String, Session>,
}

impl PtyManager {
    pub fn new() -> Self {
        Self {
            sessions: HashMap::new(),
        }
    }

    pub fn spawn(
        &mut self,
        session_id: String,
        shell: Option<String>,
        args: Option<Vec<String>>,
        cwd: Option<String>,
        cols: u32,
        rows: u32,
    ) -> Result<PtySession, String> {
        self.spawn_with_env(
            session_id,
            PtySpawnOptions {
                shell,
                args,
                cwd,
                cols,
                rows,
                env: None,
            },
        )
    }

    pub fn spawn_with_env(
        &mut self,
        session_id: String,
        opts: PtySpawnOptions,
    ) -> Result<PtySession, String> {
        let PtySpawnOptions {
            shell,
            args,
            cwd,
            cols,
            rows,
            env,
        } = opts;
        if let Some(existing) = self.sessions.get(&session_id) {
            let is_exited = existing.state.lock().map(|st| st.exited).unwrap_or(true);
            if !is_exited {
                return Ok(PtySession {
                    id: session_id,
                    pid: existing.pid,
                });
            }
        }

        let mut shell_path = shell.unwrap_or_else(|| {
            if cfg!(target_os = "windows") {
                "powershell.exe".to_string()
            } else {
                for candidate in &["/bin/zsh", "/bin/bash", "/bin/sh"] {
                    if std::path::Path::new(candidate).exists() {
                        return candidate.to_string();
                    }
                }
                "/bin/sh".to_string()
            }
        });

        if shell_path == "nio" {
            if let Some(resolved) = crate::nio_setup::find_nio_binary() {
                shell_path = resolved.to_string_lossy().to_string();
            }
        }

        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut extra_prefix_args: Vec<String> = Vec::new();
        #[cfg(windows)]
        if !shell_path.eq_ignore_ascii_case("powershell.exe")
            && !shell_path.eq_ignore_ascii_case("cmd.exe")
            && !shell_path.ends_with(".exe")
        {
            if let Ok(out) = std::process::Command::new("where.exe")
                .arg(&shell_path)
                .output()
            {
                if out.status.success() {
                    let first = String::from_utf8_lossy(&out.stdout)
                        .lines()
                        .map(str::trim)
                        .find(|l| !l.is_empty())
                        .map(str::to_string);
                    if let Some(found) = first {
                        let lower = found.to_ascii_lowercase();
                        if lower.ends_with(".cmd")
                            || lower.ends_with(".bat")
                            || lower.ends_with("\\agy.exe")
                            || lower.ends_with("/agy.exe")
                        {
                            extra_prefix_args = vec!["/C".to_string(), found];
                            shell_path = "cmd.exe".to_string();
                        } else {
                            shell_path = found;
                        }
                    }
                }
            }
        }

        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: rows.max(1) as u16,
                cols: cols.max(1) as u16,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("Failed to open pty: {}", e))?;

        let mut cmd = CommandBuilder::new(&shell_path);
        cmd.env("TERM_PROGRAM", "niocm");
        cmd.env("NIOCM_SHELL_INTEGRATION", "1");
        if shell_path.ends_with("/bash") || shell_path == "bash" {
            let hook = r#"__niocm_ec=$?; printf '\e]133;D;%s\a\e]7;file://%s%s\a\e]133;A\a' "$__niocm_ec" "${HOSTNAME:-localhost}" "$PWD""#;
            let prompt_cmd = match std::env::var("PROMPT_COMMAND") {
                Ok(existing) if !existing.trim().is_empty() => format!("{existing}; {hook}"),
                _ => hook.to_string(),
            };
            cmd.env("PROMPT_COMMAND", prompt_cmd);
        }
        for prefix_arg in extra_prefix_args {
            cmd.arg(prefix_arg);
        }

        if let Some(arg_list) = args.as_ref().filter(|a| !a.is_empty()) {
            for arg in arg_list {
                cmd.arg(arg);
            }
        } else if cfg!(windows) && shell_path.to_ascii_lowercase().ends_with("bash.exe") {
            cmd.arg("-l");
            cmd.env("CHERE_INVOKING", "1");
        }

        if let Some(dir) = cwd.as_deref() {
            let expanded_dir = if dir.starts_with('~') {
                let home_env = if cfg!(windows) {
                    std::env::var("USERPROFILE")
                } else {
                    std::env::var("HOME")
                };
                if let Ok(home) = home_env {
                    dir.replacen('~', &home, 1)
                } else {
                    dir.to_string()
                }
            } else {
                dir.to_string()
            };

            if std::path::Path::new(&expanded_dir).is_dir() {
                cmd.cwd(expanded_dir);
            }
        }

        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "NioCM");
        cmd.env("NIOCM_MCP_URL", crate::handoff::mcp_url());
        cmd.env("NIOCM_SESSION_ID", &session_id);
        if let Some(extra_env) = env {
            for (k, v) in extra_env {
                let key = k.trim();
                if !key.is_empty() {
                    cmd.env(key, v);
                }
            }
        }
        let is_real_shell = ["bash", "zsh", "sh", "fish"]
            .iter()
            .any(|s| shell_path.ends_with(s));
        if !cfg!(windows) && is_real_shell {
            cmd.env("SHELL", &shell_path);
        }
        cmd.env("SHLVL", "1");

        let child = pair.slave.spawn_command(cmd).map_err(|e| {
            format!(
                "Failed to spawn command '{}' (cwd: {:?}): {}",
                shell_path, cwd, e
            )
        })?;
        let pid = child.process_id().unwrap_or(0);
        let child = Arc::new(Mutex::new(child));

        let writer = pair
            .master
            .take_writer()
            .map_err(|e| format!("Failed to get pty writer: {}", e))?;
        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("Failed to get pty reader: {}", e))?;

        let state = Arc::new(Mutex::new(SessionState::new()));
        if let Some(snap) = take_snapshot_for_session(&session_id) {
            if !snap.scrollback_tail.trim().is_empty() {
                let banner = format!(
                    "\r\n\x1b[2m--- Restored scrollback snapshot ({}) ---\x1b[0m\r\n{}\r\n\x1b[2m--- Live session ---\x1b[0m\r\n",
                    snap.cwd,
                    snap.scrollback_tail.replace('\n', "\r\n")
                );
                if let Ok(mut st) = state.lock() {
                    st.push(banner.as_bytes());
                }
            }
        }
        let (feed_tx, mut feed_rx) = mpsc::channel::<Out>(FEED_CAP);
        let (ctrl_tx, mut ctrl_rx) = mpsc::unbounded_channel::<Ctrl>();

        {
            let feed = feed_tx.clone();
            let child_ref = child.clone();
            std::thread::spawn(move || {
                let mut reader = reader;
                let mut buf = [0u8; 32768];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            if feed.blocking_send(Out::Data(buf[..n].to_vec())).is_err() {
                                return;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let code = {
                    let mut c = child_ref.lock().unwrap_or_else(|e| e.into_inner());
                    c.wait().ok().and_then(|s| s.exit_code().try_into().ok())
                };
                let _ = feed.blocking_send(Out::Eof(code));
            });
        }

        let task = {
            let state = state.clone();
            tokio::spawn(async move {
                let mut sub: Option<mpsc::Sender<SubMsg>> = None;
                loop {
                    tokio::select! {
                        biased;
                        c = ctrl_rx.recv() => match c {
                            Some(Ctrl::Subscribe { tx, from }) => {
                                let (start, bytes) = {
                                    let st = state.lock().unwrap_or_else(|e| e.into_inner());
                                    st.replay_from(from)
                                };
                                if !bytes.is_empty()
                                    && tx.send(SubMsg::Out { from: start, data: bytes })
                                        .await
                                        .is_err()
                                {
                                    continue;
                                }
                                state.lock().unwrap_or_else(|e| e.into_inner()).detached_at = None;
                                sub = Some(tx);
                            }
                            Some(Ctrl::Unsubscribe) => {
                                sub = None;
                                state.lock().unwrap_or_else(|e| e.into_inner()).detached_at = Some(std::time::Instant::now());
                            }
                            None => break,
                        },
                        o = feed_rx.recv() => match o {
                            Some(Out::Data(bytes)) => {
                                let from = {
                                    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                                    st.push(&bytes);
                                    st.total - bytes.len() as u64
                                };
                                if let Some(tx) = &sub {
                                    if tx.send(SubMsg::Out { from, data: bytes })
                                        .await
                                        .is_err()
                                    {
                                        sub = None;
                                    }
                                }
                            }
                            Some(Out::Eof(code)) => {
                                {
                                    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                                    st.exited = true;
                                    st.exit_code = code;
                                    st.detached_at = None;
                                }
                                if let Some(tx) = sub.take() {
                                    let _ = tx.send(SubMsg::Exit { code }).await;
                                }
                            }
                            None => break,
                        },
                    }
                }
                let exited = state.lock().unwrap_or_else(|e| e.into_inner()).exited;
                if !exited {
                    if let Some(tx) = sub {
                        let _ = tx.send(SubMsg::Exit { code: None }).await;
                    }
                }
            })
        };

        self.sessions.insert(
            session_id.clone(),
            Session {
                writer,
                master: pair.master,
                child,
                pid,
                shell: shell_path,
                cwd: cwd.unwrap_or_else(|| "~".to_string()),
                feed: feed_tx,
                ctrl: ctrl_tx,
                state,
                task,
            },
        );

        Ok(PtySession {
            id: session_id,
            pid,
        })
    }

    pub fn write(&mut self, session_id: &str, data: &str) -> Result<(), String> {
        if let Some(session) = self.sessions.get_mut(session_id) {
            if let Ok(mut st) = session.state.lock() {
                st.has_bell = false;
            }
            session
                .writer
                .write_all(data.as_bytes())
                .and_then(|_| session.writer.flush())
                .map_err(|e| format!("Write error: {}", e))?;
            Ok(())
        } else {
            Err(format!("Session {} not found", session_id))
        }
    }

    pub fn resize(&mut self, session_id: &str, cols: u32, rows: u32) -> Result<(), String> {
        if let Some(session) = self.sessions.get_mut(session_id) {
            session
                .master
                .resize(PtySize {
                    rows: rows.max(1) as u16,
                    cols: cols.max(1) as u16,
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .map_err(|e| format!("Resize error: {}", e))?;
            Ok(())
        } else {
            Err(format!("Session {} not found", session_id))
        }
    }

    pub fn attach(
        &self,
        session_id: &str,
        tx: mpsc::Sender<SubMsg>,
        from: u64,
    ) -> Result<AttachInfo, String> {
        let session = self
            .sessions
            .get(session_id)
            .ok_or_else(|| format!("Session {} not found", session_id))?;
        let (pid, from_actual, end, truncated) = {
            let st = session.state.lock().unwrap_or_else(|e| e.into_inner());
            let from_actual = st.ring_start().max(from);
            (session.pid, from_actual, st.total, from < st.ring_start())
        };
        session
            .ctrl
            .send(Ctrl::Subscribe {
                tx,
                from: from_actual,
            })
            .map_err(|_| "Stream task gone".to_string())?;
        Ok(AttachInfo {
            pid,
            from: from_actual,
            end,
            truncated,
        })
    }

    pub fn list_sessions(&self) -> Vec<PtySessionInfo> {
        let now = now_ms();
        let mut items: Vec<PtySessionInfo> = self
            .sessions
            .iter()
            .map(|(id, s)| {
                let (exited, exit_code, last_output_ms, has_bell) = s
                    .state
                    .lock()
                    .map(|st| (st.exited, st.exit_code, st.last_output_ms, st.has_bell))
                    .unwrap_or((false, None, 0, false));
                let status = if exited {
                    "exited".to_string()
                } else if has_bell {
                    "needs_input".to_string()
                } else if now.saturating_sub(last_output_ms) < 2500 {
                    "running".to_string()
                } else {
                    "idle".to_string()
                };
                PtySessionInfo {
                    session_id: id.clone(),
                    pid: s.pid,
                    shell: s.shell.clone(),
                    cwd: s.cwd.clone(),
                    exited,
                    exit_code,
                    status,
                    last_output_ms,
                }
            })
            .collect();
        items.sort_by(|a, b| a.session_id.cmp(&b.session_id));
        items
    }

    pub fn save_snapshots(&self) -> Vec<PaneSnapshot> {
        let now = now_ms();
        let mut snapshots = Vec::new();
        for (id, s) in &self.sessions {
            let tail = self.read_tail(id, 40).unwrap_or_default();
            snapshots.push(PaneSnapshot {
                session_id: id.clone(),
                shell: s.shell.clone(),
                cwd: s.cwd.clone(),
                scrollback_tail: tail,
                saved_at_ms: now,
            });
        }
        if let Some(path) = snapshots_path() {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(bytes) = serde_json::to_vec_pretty(&snapshots) {
                let _ = std::fs::write(path, bytes);
            }
        }
        snapshots
    }

    pub fn read_tail(&self, session_id: &str, lines: usize) -> Result<String, String> {
        let session = self
            .sessions
            .get(session_id)
            .ok_or_else(|| format!("Session {} not found", session_id))?;
        let (_, bytes) = {
            let st = session.state.lock().unwrap_or_else(|e| e.into_inner());
            st.replay_from(0)
        };
        let text = String::from_utf8_lossy(&bytes);
        let max_lines = lines.clamp(1, 500);
        let all: Vec<&str> = text.lines().collect();
        let start = all.len().saturating_sub(max_lines);
        Ok(all[start..].join("\n"))
    }

    pub fn kill(&mut self, session_id: &str) -> Result<(), String> {
        if let Some(session) = self.sessions.remove(session_id) {
            let _ = session.ctrl.send(Ctrl::Unsubscribe);
            let mut child = session.child.lock().unwrap_or_else(|e| e.into_inner());
            let _ = child.kill();
            Ok(())
        } else {
            Err(format!("Session {} not found", session_id))
        }
    }

    pub fn kill_all(&mut self) {
        let _ = self.save_snapshots();
        for (_, session) in self.sessions.drain() {
            let _ = session.ctrl.send(Ctrl::Unsubscribe);
            let mut child = session.child.lock().unwrap_or_else(|e| e.into_inner());
            let _ = child.kill();
        }
    }

    #[allow(dead_code)]
    pub fn session_count(&self) -> usize {
        self.sessions.len()
    }
}
