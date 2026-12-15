use crate::desk;
use axum::{
    extract::Query,
    http::HeaderMap,
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs,
    net::{TcpStream, ToSocketAddrs},
    path::PathBuf,
    process::Command,
    sync::{LazyLock, Mutex},
    time::Duration,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GpuDeviceInfo {
    pub name: String,
    pub vendor: String,
    pub vram_total_mb: u64,
    pub vram_free_mb: u64,
    pub utilization_pct: Option<u8>,
    pub temperature_c: Option<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GpuTelemetry {
    pub available: bool,
    pub devices: Vec<GpuDeviceInfo>,
    pub backend: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GpuConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub is_hub: bool,
    #[serde(default = "default_hub_desk_id")]
    pub hub_desk_id: String,
    #[serde(default = "default_ollama_url")]
    pub ollama_url: String,
    #[serde(default)]
    pub openai_base_url: String,
}

fn default_hub_desk_id() -> String {
    "local".to_string()
}

fn default_ollama_url() -> String {
    "http://127.0.0.1:11434".to_string()
}

impl Default for GpuConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            is_hub: false,
            hub_desk_id: default_hub_desk_id(),
            ollama_url: default_ollama_url(),
            openai_base_url: String::new(),
        }
    }
}

static GPU_CONFIG_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

fn gpu_config_path() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".nio")
        .join("niodb")
        .join("gpu_config.json")
}

pub fn load_gpu_config() -> GpuConfig {
    let _g = GPU_CONFIG_LOCK.lock().ok();
    let Ok(raw) = fs::read_to_string(gpu_config_path()) else {
        return GpuConfig::default();
    };
    serde_json::from_str::<GpuConfig>(&raw).unwrap_or_default()
}

pub fn save_gpu_config(cfg: &GpuConfig) {
    let _g = GPU_CONFIG_LOCK.lock().ok();
    let path = gpu_config_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(cfg) {
        let _ = fs::write(path, bytes);
    }
}

pub fn parse_nvidia_smi_csv(raw: &str) -> Vec<GpuDeviceInfo> {
    raw.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                return None;
            }
            let parts: Vec<&str> = trimmed.split(',').map(str::trim).collect();
            if parts.len() < 3 {
                return None;
            }
            let name = parts[0].to_string();
            let vram_total_mb = parts[1].parse::<u64>().unwrap_or(0);
            let vram_free_mb = parts[2].parse::<u64>().unwrap_or(0);
            let utilization_pct = parts.get(3).and_then(|s| s.parse::<u8>().ok());
            let temperature_c = parts.get(4).and_then(|s| s.parse::<u8>().ok());
            Some(GpuDeviceInfo {
                name,
                vendor: "nvidia".to_string(),
                vram_total_mb,
                vram_free_mb,
                utilization_pct,
                temperature_c,
            })
        })
        .collect()
}

pub fn parse_rocm_smi_csv(raw: &str) -> Vec<GpuDeviceInfo> {
    let mut devices = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.to_ascii_lowercase().starts_with("device,") {
            continue;
        }
        let parts: Vec<&str> = trimmed.split(',').map(str::trim).collect();
        if parts.len() < 3 {
            continue;
        }
        let name = if parts[0].is_empty() {
            "AMD Radeon GPU".to_string()
        } else {
            parts[0].to_string()
        };
        let total_bytes = parts[1].parse::<u64>().unwrap_or(0);
        let used_bytes = parts[2].parse::<u64>().unwrap_or(0);
        let vram_total_mb = if total_bytes > 1_000_000 {
            total_bytes / (1024 * 1024)
        } else {
            total_bytes
        };
        let used_mb = if used_bytes > 1_000_000 {
            used_bytes / (1024 * 1024)
        } else {
            used_bytes
        };
        let vram_free_mb = vram_total_mb.saturating_sub(used_mb);
        let utilization_pct = parts.get(3).and_then(|s| s.parse::<u8>().ok());
        let temperature_c = parts.get(4).and_then(|s| s.parse::<u8>().ok());
        devices.push(GpuDeviceInfo {
            name,
            vendor: "amd".to_string(),
            vram_total_mb,
            vram_free_mb,
            utilization_pct,
            temperature_c,
        });
    }
    devices
}

pub fn check_endpoint_reachable(raw_url: &str) -> bool {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return false;
    }
    let (default_port, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (443u16, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (80u16, r)
    } else {
        (80u16, trimmed)
    };
    let host_port = rest.split('/').next().unwrap_or("").trim();
    if host_port.is_empty() {
        return false;
    }
    let addr_str = if host_port.contains(':') {
        host_port.to_string()
    } else {
        format!("{host_port}:{default_port}")
    };
    let Ok(addrs) = addr_str.to_socket_addrs() else {
        return false;
    };
    for addr in addrs {
        if TcpStream::connect_timeout(&addr, Duration::from_millis(800)).is_ok() {
            return true;
        }
    }
    false
}

pub fn probe_gpu_telemetry() -> GpuTelemetry {
    if let Ok(out) = Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,memory.total,memory.free,utilization.gpu,temperature.gpu",
            "--format=csv,noheader,nounits",
        ])
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            let devices = parse_nvidia_smi_csv(&text);
            if !devices.is_empty() {
                return GpuTelemetry {
                    available: true,
                    devices,
                    backend: "cuda".to_string(),
                };
            }
        }
    }

    if let Ok(out) = Command::new("rocm-smi")
        .args(["--showmeminfo", "vram", "--showuse", "--showtemp", "--csv"])
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            let devices = parse_rocm_smi_csv(&text);
            if !devices.is_empty() {
                return GpuTelemetry {
                    available: true,
                    devices,
                    backend: "rocm".to_string(),
                };
            }
        }
    }

    if cfg!(target_os = "macos") {
        if let Ok(out) = Command::new("system_profiler")
            .args(["SPDisplaysDataType"])
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                if let Some(line) = text.lines().find(|l| l.contains("Chipset Model:")) {
                    let name = line
                        .split(':')
                        .nth(1)
                        .map(str::trim)
                        .unwrap_or("Apple GPU")
                        .to_string();
                    let unified_mb = Command::new("sysctl")
                        .args(["-n", "hw.memsize"])
                        .output()
                        .ok()
                        .filter(|o| o.status.success())
                        .and_then(|o| {
                            String::from_utf8_lossy(&o.stdout)
                                .trim()
                                .parse::<u64>()
                                .ok()
                        })
                        .map(|bytes| bytes / (1024 * 1024))
                        .unwrap_or(0);
                    return GpuTelemetry {
                        available: true,
                        devices: vec![GpuDeviceInfo {
                            name,
                            vendor: "apple".to_string(),
                            vram_total_mb: unified_mb,
                            vram_free_mb: 0,
                            utilization_pct: None,
                            temperature_c: None,
                        }],
                        backend: "metal".to_string(),
                    };
                }
            }
        }
    }

    GpuTelemetry {
        available: false,
        devices: Vec::new(),
        backend: "none".to_string(),
    }
}

pub async fn gpu_info_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let telemetry = tokio::task::spawn_blocking(probe_gpu_telemetry)
        .await
        .unwrap_or(GpuTelemetry {
            available: false,
            devices: Vec::new(),
            backend: "none".to_string(),
        });
    Json(json!({ "ok": true, "gpu": telemetry })).into_response()
}

pub async fn get_gpu_config_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    Json(json!({ "ok": true, "config": load_gpu_config() })).into_response()
}

pub async fn set_gpu_config_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
    Json(cfg): Json<GpuConfig>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    save_gpu_config(&cfg);
    Json(json!({ "ok": true, "config": cfg })).into_response()
}

pub async fn gpu_hub_handler(
    headers: HeaderMap,
    Query(query): Query<desk::TokenQuery>,
) -> Response {
    if !desk::is_authorized(&headers, Some(&query)) {
        return desk::unauthorized_response();
    }
    let cfg = load_gpu_config();
    let cfg_clone = cfg.clone();
    let (telemetry, hub_reachable) = tokio::task::spawn_blocking(move || {
        let tel = probe_gpu_telemetry();
        let target_url = if !cfg_clone.openai_base_url.trim().is_empty() {
            cfg_clone.openai_base_url.trim()
        } else {
            cfg_clone.ollama_url.trim()
        };
        let reachable = cfg_clone.enabled && check_endpoint_reachable(target_url);
        (tel, reachable)
    })
    .await
    .unwrap_or((
        GpuTelemetry {
            available: false,
            devices: Vec::new(),
            backend: "none".to_string(),
        },
        false,
    ));
    Json(json!({
        "ok": true,
        "config": cfg,
        "gpu": telemetry,
        "hub_reachable": hub_reachable,
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nvidia_smi_csv_output() {
        let sample =
            "NVIDIA GeForce RTX 4090, 24564, 21000, 12, 48\nTesla T4, 15360, 14000, 5, 40\n";
        let devices = parse_nvidia_smi_csv(sample);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].name, "NVIDIA GeForce RTX 4090");
        assert_eq!(devices[0].vram_total_mb, 24564);
        assert_eq!(devices[0].vram_free_mb, 21000);
        assert_eq!(devices[0].utilization_pct, Some(12));
        assert_eq!(devices[0].temperature_c, Some(48));
        assert_eq!(devices[1].vendor, "nvidia");
    }

    #[test]
    fn parses_rocm_smi_csv_output() {
        let sample = "device,VRAM Total Memory (B),VRAM Total Used Memory (B),GPU use (%),Temperature (Sensor edge) (C)\ncard0, 17179869184, 2147483648, 25, 52\n";
        let devices = parse_rocm_smi_csv(sample);
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].vendor, "amd");
        assert_eq!(devices[0].vram_total_mb, 16384);
        assert_eq!(devices[0].vram_free_mb, 14336);
        assert_eq!(devices[0].utilization_pct, Some(25));
        assert_eq!(devices[0].temperature_c, Some(52));
    }
}
