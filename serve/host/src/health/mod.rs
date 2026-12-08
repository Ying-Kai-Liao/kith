//! `hostHealth`: this computer's cpu load, memory pressure and swap, and free space per mounted volume, for the
//! owner's app. What resource-manager's watch measures, read here without calling its scripts. Each platform has a
//! reader (`mac`, `linux`); where a number can't be read the field is null, never a failure. The run gate's own
//! reading, the count of Claude processes, which volumes hold Kith and one `state` word (`state.rs`) ride along. The
//! answer is cached for a few seconds, so an app polling it costs the host one read per window.

use crate::agent::gate::Gate;
use anyhow::Result;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod mac;
mod procs;
mod state;
#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(target_os = "macos")]
use mac as sys;

/// Neither macOS nor Linux (Windows): nothing is read yet, so every number is null and no volume is listed.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod sys {
    pub fn cpu_percent() -> Option<f64> {
        None
    }
    pub fn memory() -> super::Memory {
        super::Memory::default()
    }
    pub fn disks() -> Vec<super::Disk> {
        Vec::new()
    }
}

const CACHE_FOR: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Memory {
    pressure: Option<&'static str>,
    used: Option<u64>,
    total: Option<u64>,
    swap_used: Option<u64>,
    swap_total: Option<u64>,
}

struct Disk {
    mount: String,
    name: String,
    total: u64,
    free: u64,
}

static CACHE: Mutex<Option<(Instant, Value)>> = Mutex::new(None);

/// The answer to `hostHealth`. The read blocks (a short cpu sample, system calls), so it runs off the async runtime.
pub async fn answer(gate: Arc<Gate>) -> Result<Value> {
    if let Some((at, v)) = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
        && at.elapsed() < CACHE_FOR
    {
        return Ok(v.clone());
    }
    let v = tokio::task::spawn_blocking(move || collect(Some(&gate))).await?;
    *CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((Instant::now(), v.clone()));
    Ok(v)
}

/// The 1-minute load average.
#[cfg(unix)]
fn load1() -> Option<f64> {
    let mut avg = [0.0_f64; 1];
    // SAFETY: room for the one sample asked for.
    (unsafe { libc::getloadavg(avg.as_mut_ptr(), 1) } == 1).then_some(avg[0])
}

#[cfg(not(unix))]
fn load1() -> Option<f64> {
    None
}

/// What of Kith lives on each volume (parallel to `mounts`): "machine" for this computer's own state folder and
/// "agents" for the agents folder, each on the volume that holds it once symlinks are resolved.
fn kith_tags(mounts: &[&str]) -> Vec<Vec<&'static str>> {
    let mut tags = vec![Vec::new(); mounts.len()];
    let home = crate::service::home();
    let folders = crate::kernel::folders(&home);
    for (what, dir) in [("machine", &folders.machine), ("agents", &folders.agents)] {
        if let Some(i) = state::volume_of(Path::new(dir), mounts) {
            tags[i].push(what);
        }
    }
    tags
}

/// The gate's `status()` as the contract's `HostGate`, and whether it is holding runs back.
fn gate_view(gate: &Gate) -> (Value, bool) {
    let g = gate.status();
    let (waiting, blocked) = (g["waiting"].as_u64().unwrap_or(0), g["blocked"].clone());
    let view = json!({
        "running": g["running"],
        "waiting": waiting,
        "blocked": blocked,
        "maxRunning": g["maxRunning"],
        "freePercent": g["memory"]["freePercent"],
        "swapUsedGb": g["memory"]["swapUsedGb"],
    });
    (view, !blocked.is_null() && waiting > 0)
}

fn collect(gate: Option<&Gate>) -> Value {
    let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0));
    let cores = std::thread::available_parallelism().map_or(0, std::num::NonZero::get);
    let load1 = load1().map(|l| (l * 100.0).round() / 100.0);
    let cpu = sys::cpu_percent().map(|p| {
        let mut cpu = json!({"percent": (p * 10.0).round() / 10.0, "cores": cores});
        if let Some(l) = load1 {
            cpu["load1"] = json!(l);
        }
        cpu
    });
    let m = sys::memory();
    let (gate, holding) = gate.map_or((Value::Null, false), gate_view);
    let found = sys::disks();
    let tags = kith_tags(&found.iter().map(|d| d.mount.as_str()).collect::<Vec<_>>());
    let kith_disks: Vec<(u64, u64)> =
        found.iter().zip(&tags).filter(|(_, t)| !t.is_empty()).map(|(d, _)| (d.total, d.free)).collect();
    let state = state::state(&state::Readings { load1, cores, pressure: m.pressure, holding, kith_disks: &kith_disks });
    let disks: Vec<Value> = found
        .iter()
        .zip(tags)
        .map(|(d, t)| {
            let mut v = json!({"mount": d.mount, "name": d.name, "totalBytes": d.total, "freeBytes": d.free});
            if !t.is_empty() {
                v["kith"] = json!(t);
            }
            v
        })
        .collect();
    json!({
        "at": at,
        "cpu": cpu,
        "memory": {
            "pressure": m.pressure,
            "usedBytes": m.used,
            "totalBytes": m.total,
            "swapUsedBytes": m.swap_used,
            "swapTotalBytes": m.swap_total,
        },
        "disks": disks,
        "gate": gate,
        "claudeProcesses": procs::claude_count(),
        "state": state,
        "holding": holding,
    })
}

/// The share of `busy` in `total` ticks, as a percentage; None when no time passed.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn busy_percent(busy: u64, total: u64) -> Option<f64> {
    #[allow(clippy::cast_precision_loss, reason = "tick counts of one sample window are far below 2^52")]
    (total > 0).then(|| (busy as f64 / total as f64 * 100.0).clamp(0.0, 100.0))
}

#[cfg(test)]
mod tests {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn busy_share_of_a_window() {
        assert_eq!(super::busy_percent(25, 100), Some(25.0));
        assert_eq!(super::busy_percent(0, 0), None);
        assert_eq!(super::busy_percent(200, 100), Some(100.0));
    }

    #[test]
    fn the_answer_has_every_key_of_the_contract() {
        let v = super::collect(None);
        for k in ["at", "cpu", "memory", "disks", "gate", "claudeProcesses", "state", "holding"] {
            assert!(v.get(k).is_some(), "{k}");
        }
        for k in ["pressure", "usedBytes", "totalBytes", "swapUsedBytes", "swapTotalBytes"] {
            assert!(v["memory"].get(k).is_some(), "{k}");
        }
        assert!(v["disks"].is_array());
        assert!(["ok", "busy", "lowDisk"].contains(&v["state"].as_str().unwrap()));
        assert_eq!(v["holding"], false);
    }
}
