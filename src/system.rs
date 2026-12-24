//! Hardware monitoring: /proc/stat, /proc/meminfo, /sys/class/hwmon, network counters, NVML GPU.

use std::fs;
use std::path::Path;
use std::sync::mpsc::Sender;
use std::time::Duration;

use crate::model::{AppEvent, GpuSnapshot, SystemSnapshot};

struct CpuTimes {
    total: u64,
    idle: u64,
}

fn read_cpu_times() -> Option<CpuTimes> {
    let stat = fs::read_to_string("/proc/stat").ok()?;
    let line = stat.lines().find(|l| l.starts_with("cpu "))?;
    let nums: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|s| s.parse::<u64>().ok())
        .collect();
    if nums.len() < 4 {
        return None;
    }
    let idle = nums[3] + nums.get(4).copied().unwrap_or(0);
    let total: u64 = nums.iter().take(8).sum();
    Some(CpuTimes { total, idle })
}

fn read_meminfo() -> (f32, f32, f32) {
    let Ok(text) = fs::read_to_string("/proc/meminfo") else {
        return (0.0, 0.0, 0.0);
    };
    let mut total_kb = 0u64;
    let mut avail_kb = 0u64;
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let Some(key) = it.next() else { continue };
        let val: u64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        match key {
            "MemTotal:" => total_kb = val,
            "MemAvailable:" => avail_kb = val,
            _ => {}
        }
    }
    if total_kb == 0 {
        return (0.0, 0.0, 0.0);
    }
    let used_kb = total_kb.saturating_sub(avail_kb);
    (
        used_kb as f32 / total_kb as f32 * 100.0,
        used_kb as f32 / 1_048_576.0,
        total_kb as f32 / 1_048_576.0,
    )
}

fn read_temp() -> Option<f32> {
    let dir = fs::read_dir("/sys/class/hwmon").ok()?;
    let mut best: Option<(u8, f32)> = None;
    for entry in dir.flatten() {
        let path = entry.path();
        let name = fs::read_to_string(path.join("name")).unwrap_or_default();
        let name = name.trim().to_ascii_lowercase();
        let priority = match name.as_str() {
            "k10temp" | "zenpower" | "coretemp" | "cpu_thermal" | "cpu-thermal" => 3,
            "acpitz" => 2,
            _ => 1,
        };
        let mut found: Option<f32> = None;
        for i in 1..=4 {
            if let Ok(raw) = fs::read_to_string(path.join(format!("temp{i}_input"))) {
                if let Ok(milli) = raw.trim().parse::<f32>() {
                    let c = milli / 1000.0;
                    if (5.0..=125.0).contains(&c) {
                        found = Some(c);
                        break;
                    }
                }
            }
        }
        if let Some(c) = found {
            if best.map(|(p, _)| priority > p).unwrap_or(true) {
                best = Some((priority, c));
            }
        }
    }
    best.map(|(_, c)| c)
}

fn read_net_bytes() -> (u64, u64) {
    let Ok(text) = fs::read_to_string("/proc/net/dev") else {
        return (0, 0);
    };
    let mut rx = 0u64;
    let mut tx = 0u64;
    for line in text.lines().skip(2) {
        let Some((iface, data)) = line.split_once(':') else { continue };
        if iface.trim() == "lo" {
            continue;
        }
        let fields: Vec<&str> = data.split_whitespace().collect();
        if fields.len() >= 9 {
            rx += fields[0].parse::<u64>().unwrap_or(0);
            tx += fields[8].parse::<u64>().unwrap_or(0);
        }
    }
    (rx, tx)
}

fn read_load_avg() -> f32 {
    fs::read_to_string("/proc/loadavg")
        .ok()
        .and_then(|s| s.split_whitespace().next().and_then(|v| v.parse().ok()))
        .unwrap_or(0.0)
}

fn read_uptime() -> u64 {
    fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next().and_then(|v| v.parse::<f64>().ok()))
        .unwrap_or(0.0) as u64
}

pub fn spawn_system(tx: Sender<AppEvent>, poll_ms: u64, handle: &tokio::runtime::Handle) {
    let period = Duration::from_millis(poll_ms.clamp(250, 10_000));
    handle.spawn(async move {
        let mut prev_cpu = read_cpu_times();
        let (mut prev_rx, mut prev_tx) = read_net_bytes();
        let mut prev_net_at = std::time::Instant::now();
        loop {
            tokio::time::sleep(period).await;
            let now_cpu = read_cpu_times();
            let cpu_percent = match (&prev_cpu, &now_cpu) {
                (Some(a), Some(b)) if b.total > a.total => {
                    let dt = (b.total - a.total) as f32;
                    let di = b.idle.saturating_sub(a.idle) as f32;
                    ((dt - di) / dt * 100.0).clamp(0.0, 100.0)
                }
                _ => 0.0,
            };
            prev_cpu = now_cpu;

            let (mem_percent, mem_used_gb, mem_total_gb) = read_meminfo();
            let (rx, txb) = read_net_bytes();
            let now = std::time::Instant::now();
            let elapsed = now.duration_since(prev_net_at).as_secs_f64().max(0.05);
            let rx_bps = rx.saturating_sub(prev_rx) as f64 / elapsed;
            let tx_bps = txb.saturating_sub(prev_tx) as f64 / elapsed;
            prev_rx = rx;
            prev_tx = txb;
            prev_net_at = now;

            let snapshot = SystemSnapshot {
                cpu_percent,
                mem_percent,
                mem_used_gb,
                mem_total_gb,
                temp_c: read_temp(),
                net_rx_bps: rx_bps,
                net_tx_bps: tx_bps,
                load_avg: read_load_avg(),
                uptime_secs: read_uptime(),
            };
            if tx.send(AppEvent::System(snapshot)).is_err() {
                break;
            }
        }
    });
}

/// NVML lives on a dedicated OS thread because the wrapper borrows the library handle.
pub fn spawn_gpu(tx: Sender<AppEvent>) {
    let _ = std::thread::Builder::new()
        .name("xunland-nvml".into())
        .spawn(move || {
            use nvml_wrapper::Nvml;
            use nvml_wrapper::enum_wrappers::device::TemperatureSensor;

            let nvml = match Nvml::init() {
                Ok(n) => n,
                Err(e) => {
                    tracing::debug!("NVML unavailable: {e}");
                    let _ = tx.send(AppEvent::Gpu(None));
                    return;
                }
            };
            let Ok(count) = nvml.device_count() else {
                let _ = tx.send(AppEvent::Gpu(None));
                return;
            };
            if count == 0 {
                let _ = tx.send(AppEvent::Gpu(None));
                return;
            }
            loop {
                let snapshot = nvml.device_by_index(0).ok().map(|dev| {
                    let name = dev.name().unwrap_or_else(|_| "NVIDIA GPU".into());
                    let util = dev.utilization_rates().unwrap_or(nvml_wrapper::struct_wrappers::device::Utilization { gpu: 0, memory: 0 });
                    let temp = dev.temperature(TemperatureSensor::Gpu).unwrap_or(0);
                    let pstate = dev
                        .performance_state()
                        .map(|p| format!("{p:?}").trim_start_matches("P").to_string())
                        .unwrap_or_else(|_| "P?".into());
                    let mem = dev.memory_info().ok();
                    GpuSnapshot {
                        name,
                        util: util.gpu,
                        mem_util: util.memory,
                        temp,
                        pstate,
                        mem_used_mb: mem.as_ref().map(|m| m.used / 1_048_576).unwrap_or(0),
                        mem_total_mb: mem.as_ref().map(|m| m.total / 1_048_576).unwrap_or(0),
                    }
                });
                let stop = tx.send(AppEvent::Gpu(snapshot)).is_err();
                if stop {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1500));
            }
        });
}

/// Find a PNG icon for an application name/desktop id in the common icon theme locations.
/// Returns `None` when only SVG/unknown icons exist (the UI then draws a letter tile).
pub fn find_app_icon(app_hint: &str) -> Option<std::path::PathBuf> {
    let hint = app_hint.trim().trim_end_matches(".desktop");
    if hint.is_empty() {
        return None;
    }
    let mut names: Vec<String> = vec![hint.to_string(), hint.to_ascii_lowercase()];
    let base = hint.rsplit('.').next().unwrap_or(hint);
    if base != hint {
        names.push(base.to_string());
        names.push(base.to_ascii_lowercase());
    }
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let mut roots: Vec<std::path::PathBuf> = vec![
        std::path::PathBuf::from("/usr/share/icons"),
        std::path::PathBuf::from("/usr/local/share/icons"),
    ];
    if let Some(h) = home {
        roots.push(h.join(".local/share/icons"));
        roots.push(h.join(".icons"));
    }
    let sizes = ["64x64", "48x48", "128x128", "256x256", "32x32", "96x96", "72x72", "scalable"];
    for root in roots {
        for theme in ["hicolor", "breeze", "Papirus", "Adwaita", "Arc"] {
            for size in sizes {
                for name in &names {
                    for ext in ["png", "svg"] {
                        let p = root.join(theme).join(size).join("apps").join(format!("{name}.{ext}"));
                        if p.extension().and_then(|e| e.to_str()) == Some("png") && Path::new(&p).is_file() {
                            return Some(p);
                        }
                    }
                }
            }
        }
        for name in &names {
            let direct = root.join(format!("{name}.png"));
            if direct.is_file() {
                return Some(direct);
            }
        }
    }
    None
}
