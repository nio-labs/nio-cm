use crate::desk;
use axum::{
    extract::Query,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::process::Command;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ListeningPort {
    pub port: u16,
    pub address: String,
    pub pid: Option<u32>,
    pub process: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub cpu_pct: f32,
    pub mem_mb: f32,
}

#[derive(Debug, Deserialize)]
pub struct KillProcessRequest {
    pub pid: u32,
}

#[derive(Debug, Deserialize)]
pub struct LogTailQuery {
    pub token: Option<String>,
    pub cwd: Option<String>,
    pub path: String,
    pub lines: Option<usize>,
}

pub fn parse_netstat_listening(raw: &str) -> Vec<ListeningPort> {
    let mut by_port: BTreeMap<u16, ListeningPort> = BTreeMap::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if !trimmed.contains("LISTENING") && !trimmed.contains("LISTEN") {
            continue;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols.len() < 4 {
            continue;
        }
        let local_addr = cols[1];
        let Some(port_str) = local_addr.rsplit(':').next() else {
            continue;
        };
        let Ok(port) = port_str.parse::<u16>() else {
            continue;
        };
        let pid = cols.last().and_then(|s| s.parse::<u32>().ok());
        by_port.entry(port).or_insert_with(|| ListeningPort {
            port,
            address: local_addr.to_string(),
            pid,
            process: String::new(),
        });
    }
    by_port.into_values().collect()
}

#[allow(dead_code)]
pub fn parse_tasklist_csv(raw: &str) -> Vec<ProcessInfo> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('"') {
            continue;
        }
        let parts: Vec<&str> = trimmed.split("\",\"").collect();
        if parts.len() < 5 {
            continue;
        }
        let name = parts[0].trim_matches('"').to_string();
        let Ok(pid) = parts[1].trim_matches('"').parse::<u32>() else {
            continue;
        };
        let mem_raw = parts[4]
            .trim_matches('"')
            .replace(" K", "")
            .replace(',', "");
        let mem_kb = mem_raw.trim().parse::<f32>().unwrap_or(0.0);
        out.push(ProcessInfo {
            pid,
            name,
            cpu_pct: 0.0,
            mem_mb: (mem_kb / 1024.0 * 10.0).round() / 10.0,
        });
    }
    out.sort_by(|a, b| b.mem_mb.total_cmp(&a.mem_mb));
    out.truncate(35);
    out
}

#[allow(dead_code)]
pub fn parse_ps_output(raw: &str) -> Vec<ProcessInfo> {
    let mut out = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || (idx == 0 && trimmed.starts_with("PID")) {
            continue;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols.len() < 4 {
            continue;
        }
        let Ok(pid) = cols[0].parse::<u32>() else {
            continue;
        };
        let cpu_pct = cols[1].parse::<f32>().unwrap_or(0.0);
        let mem_pct = cols[2].parse::<f32>().unwrap_or(0.0);
        let name = cols[3..].join(" ");
        out.push(ProcessInfo {
            pid,
            name,
            cpu_pct,
            mem_mb: (mem_pct * 10.0).round() / 10.0,
        });
    }
    out.truncate(35);
    out
}

fn collect_processes() -> Vec<ProcessInfo> {
    #[cfg(target_os = "windows")]
    {
        if let Ok(o) = Command::new("tasklist")
            .args(["/FO", "CSV", "/NH"])
            .output()
        {
            if o.status.success() {
                return parse_tasklist_csv(&String::from_utf8_lossy(&o.stdout));
            }
        }
        Vec::new()
    }
    #[cfg(not(target_os = "windows"))]
    {
        let args = if cfg!(target_os = "macos") {
            ["-eo", "pid,pcpu,pmem,comm", "-r"]
        } else {
            ["-eo", "pid,pcpu,pmem,comm", "--sort=-%cpu"]
        };
        if let Ok(o) = Command::new("ps").args(args).output() {
            if o.status.success() {
                return parse_ps_output(&String::from_utf8_lossy(&o.stdout));
            }
        }
        Vec::new()
    }
}

fn collect_listening_ports(procs: &[ProcessInfo]) -> Vec<ListeningPort> {
    let mut ports: Vec<ListeningPort> = {
        #[cfg(target_os = "windows")]
        {
            Command::new("netstat")
                .args(["-ano", "-p", "TCP"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| parse_netstat_listening(&String::from_utf8_lossy(&o.stdout)))
                .unwrap_or_default()
        }
        #[cfg(target_os = "linux")]
        {
            Command::new("ss")
                .args(["-lnt"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| parse_netstat_listening(&String::from_utf8_lossy(&o.stdout)))
                .unwrap_or_default()
        }
        #[cfg(target_os = "macos")]
        {
            Command::new("lsof")
                .args(["-iTCP", "-sTCP:LISTEN", "-n", "-P"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| {
                    let mut by_port: BTreeMap<u16, ListeningPort> = BTreeMap::new();
                    for line in String::from_utf8_lossy(&o.stdout).lines().skip(1) {
                        let cols: Vec<&str> = line.split_whitespace().collect();
                        if cols.len() < 9 {
                            continue;
                        }
                        let name = cols[0].to_string();
                        let pid = cols[1].parse::<u32>().ok();
                        let addr = cols[8];
                        if let Some(port) =
                            addr.rsplit(':').next().and_then(|p| p.parse::<u16>().ok())
                        {
                            by_port.entry(port).or_insert(ListeningPort {
                                port,
                                address: addr.to_string(),
                                pid,
                                process: name,
                            });
                        }
                    }
                    by_port.into_values().collect::<Vec<ListeningPort>>()
                })
                .unwrap_or_default()
        }
    };

    for p in &mut ports {
        if p.process.is_empty() {
            if let Some(pid) = p.pid {
                if let Some(found) = procs.iter().find(|pr| pr.pid == pid) {
                    p.process = found.name.clone();
                }
            }
        }
    }
    ports
}

pub async fn overview_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let (processes, ports) = tokio::task::spawn_blocking(|| {
        let procs = collect_processes();
        let ports = collect_listening_ports(&procs);
        (procs, ports)
    })
    .await
    .unwrap_or_default();

    Json(json!({
        "ok": true,
        "processes": processes,
        "ports": ports,
    }))
    .into_response()
}

pub async fn kill_process_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(req): Json<KillProcessRequest>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    if req.pid <= 4 || req.pid == std::process::id() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Refusing to terminate protected or self PID" })),
        )
            .into_response();
    }
    #[cfg(target_os = "windows")]
    let out = Command::new("taskkill")
        .args(["/PID", &req.pid.to_string(), "/F"])
        .output();
    #[cfg(not(target_os = "windows"))]
    let out = Command::new("kill")
        .args(["-TERM", &req.pid.to_string()])
        .output();

    match out {
        Ok(o) if o.status.success() => Json(json!({ "ok": true })).into_response(),
        Ok(o) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": String::from_utf8_lossy(&o.stderr).trim() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("kill failed: {e}") })),
        )
            .into_response(),
    }
}

pub async fn log_tail_handler(headers: HeaderMap, Query(query): Query<LogTailQuery>) -> Response {
    if !desk::is_authorized(
        &headers,
        Some(&desk::TokenQuery {
            token: query.token.clone(),
        }),
    ) {
        return desk::unauthorized_response();
    }
    let rel = query.path.trim();
    if rel.is_empty() || rel.contains("..") {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Invalid log path" })),
        )
            .into_response();
    }
    let cwd = query.cwd.as_deref().unwrap_or(".").trim();
    let base = PathBuf::from(if cwd.is_empty() { "." } else { cwd });
    let target = if PathBuf::from(rel).is_absolute() {
        PathBuf::from(rel)
    } else {
        base.join(rel)
    };
    let line_limit = query.lines.unwrap_or(80).clamp(10, 500);

    let res = tokio::task::spawn_blocking(move || -> Result<Vec<String>, String> {
        let mut f = File::open(&target).map_err(|e| format!("Cannot open log: {e}"))?;
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let tail_bytes = 64 * 1024u64;
        if len > tail_bytes {
            let _ = f.seek(SeekFrom::Start(len - tail_bytes));
        }
        let mut buf = Vec::new();
        f.read_to_end(&mut buf)
            .map_err(|e| format!("Read error: {e}"))?;
        let text = String::from_utf8_lossy(&buf);
        let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
        if lines.len() > line_limit {
            lines = lines.split_off(lines.len() - line_limit);
        }
        Ok(lines)
    })
    .await
    .unwrap_or_else(|e| Err(format!("Task error: {e}")));

    match res {
        Ok(lines) => Json(json!({ "ok": true, "lines": lines })).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_netstat_listening_extracts_ports_and_pids() {
        let raw = "  TCP    0.0.0.0:1422           0.0.0.0:0              LISTENING       4512\n  TCP    127.0.0.1:4173         0.0.0.0:0              LISTENING       8820\n";
        let ports = parse_netstat_listening(raw);
        assert_eq!(ports.len(), 2);
        assert_eq!(ports[0].port, 1422);
        assert_eq!(ports[0].pid, Some(4512));
        assert_eq!(ports[1].port, 4173);
    }

    #[test]
    fn parse_tasklist_csv_parses_memory_and_sorts() {
        let raw = "\"node.exe\",\"1234\",\"Console\",\"1\",\"102,400 K\"\n\"niocm.exe\",\"5678\",\"Console\",\"1\",\"20,480 K\"\n";
        let procs = parse_tasklist_csv(raw);
        assert_eq!(procs.len(), 2);
        assert_eq!(procs[0].name, "node.exe");
        assert_eq!(procs[0].mem_mb, 100.0);
    }

    #[test]
    fn parse_ps_output_parses_cpu_and_command() {
        let raw = "  PID %CPU %MEM COMMAND\n  420 12.5  1.4 node server.js\n";
        let procs = parse_ps_output(raw);
        assert_eq!(procs.len(), 1);
        assert_eq!(procs[0].pid, 420);
        assert_eq!(procs[0].name, "node server.js");
    }
}
