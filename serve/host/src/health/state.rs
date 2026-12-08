//! What the readings add up to: one state word for the computer, and which volumes Kith lives on. Pure functions
//! over numbers and paths, so the rules are tested without reading a machine.

use std::path::{Path, PathBuf};

/// A volume with Kith on it is low when its free space is under this share of its total ...
const LOW_DISK_FREE_SHARE: f64 = 0.10;
/// ... or under this many bytes (20 GB). The external volume the agents live on has filled up twice.
const LOW_DISK_FREE_BYTES: u64 = 20 * 1_000_000_000;
/// Busy when the 1-minute load average is this many times the core count: already queued work on every core.
const BUSY_LOAD_PER_CORE: f64 = 1.5;

/// The numbers the state is judged from; each is None where unread.
pub struct Readings<'a> {
    pub load1: Option<f64>,
    pub cores: usize,
    pub pressure: Option<&'a str>,
    pub holding: bool,
    /// (total, free) of each volume that has Kith on it.
    pub kith_disks: &'a [(u64, u64)],
}

/// `lowDisk` wins over `busy`; nothing read is `ok`.
pub fn state(r: &Readings) -> &'static str {
    #[allow(clippy::cast_precision_loss, reason = "byte counts are far below 2^52")]
    let low = r.kith_disks.iter().any(|&(total, free)| {
        total > 0 && (free < LOW_DISK_FREE_BYTES || (free as f64) < total as f64 * LOW_DISK_FREE_SHARE)
    });
    if low {
        return "lowDisk";
    }
    #[allow(clippy::cast_precision_loss, reason = "a core count is far below 2^52")]
    let loaded = r.cores > 0 && r.load1.is_some_and(|l| l / r.cores as f64 >= BUSY_LOAD_PER_CORE);
    if loaded || matches!(r.pressure, Some("warn" | "critical")) || r.holding {
        return "busy";
    }
    "ok"
}

/// The index of the volume `path` lives on: the mount that is its longest prefix once the path is canonical. On
/// macOS the person's folders are firmlinked into the Data volume, so a path no mount holds is tried again under
/// `/System/Volumes/Data`, except under `/Volumes` (an unplugged external volume is on no disk, not on the Data one)
/// and `/System/Volumes` (already a mount path).
pub fn volume_of(path: &Path, mounts: &[&str]) -> Option<usize> {
    let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let find = |p: &Path| {
        mounts
            .iter()
            .enumerate()
            .filter(|(_, m)| p.starts_with(m))
            .max_by_key(|(_, m)| Path::new(m).components().count())
            .map(|(i, _)| i)
    };
    find(&real).or_else(|| {
        if real.starts_with("/Volumes") || real.starts_with("/System/Volumes") {
            return None;
        }
        let under: PathBuf = Path::new("/System/Volumes/Data").join(real.strip_prefix("/").ok()?);
        find(&under)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;

    fn calm() -> Readings<'static> {
        Readings { load1: Some(1.0), cores: 8, pressure: Some("normal"), holding: false, kith_disks: &[] }
    }

    #[test]
    fn a_quiet_machine_is_ok_and_nothing_read_is_ok() {
        assert_eq!(state(&calm()), "ok");
        let none = Readings { load1: None, cores: 0, pressure: None, holding: false, kith_disks: &[] };
        assert_eq!(state(&none), "ok");
    }

    #[test]
    fn load_per_core_decides_busy() {
        assert_eq!(state(&Readings { load1: Some(11.9), ..calm() }), "ok");
        assert_eq!(state(&Readings { load1: Some(12.0), ..calm() }), "busy");
        assert_eq!(state(&Readings { load1: Some(104.0), ..calm() }), "busy");
    }

    #[test]
    fn pressure_and_a_held_gate_make_busy() {
        assert_eq!(state(&Readings { pressure: Some("warn"), ..calm() }), "busy");
        assert_eq!(state(&Readings { pressure: Some("critical"), ..calm() }), "busy");
        assert_eq!(state(&Readings { holding: true, ..calm() }), "busy");
    }

    #[test]
    fn a_nearly_full_kith_volume_is_low_disk_and_beats_busy() {
        let full = [(1000 * GB, 15 * GB)];
        assert_eq!(state(&Readings { kith_disks: &full, ..calm() }), "lowDisk");
        // Plenty in bytes but under a tenth of a small volume.
        let small = [(100 * GB, 9 * GB)];
        assert_eq!(state(&Readings { kith_disks: &small, ..calm() }), "lowDisk");
        let fine = [(1000 * GB, 300 * GB)];
        assert_eq!(state(&Readings { kith_disks: &fine, ..calm() }), "ok");
        assert_eq!(state(&Readings { load1: Some(50.0), holding: true, kith_disks: &full, ..calm() }), "lowDisk");
    }

    #[test]
    fn the_longest_mount_prefix_is_the_volume() {
        let mounts = ["/System/Volumes/Data", "/Volumes/Macos 1TB", "/Volumes/Macos"];
        assert_eq!(volume_of(Path::new("/Volumes/Macos 1TB/kith/agents"), &mounts), Some(1));
        assert_eq!(volume_of(Path::new("/Volumes/Macos/x"), &mounts), Some(2));
        // A sibling that merely shares a name prefix is not on the volume.
        assert_eq!(volume_of(Path::new("/Volumes/Macos 2TB/x"), &mounts), None);
        // An unplugged external volume is on no mount, not on the Data volume.
        assert_eq!(volume_of(Path::new("/Volumes/Unplugged/x"), &mounts), None);
        // Firmlinked folders of the Data volume.
        assert_eq!(volume_of(Path::new("/Users/a/.kith/m"), &mounts), Some(0));
    }
}
