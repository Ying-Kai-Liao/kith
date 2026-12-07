//! Whether a signed-in Claude login is also allowed to run: `claude auth status` only says the login exists, so a
//! subscription whose payment is past due still read as ready. One tiny real request tells; its answer is kept for a
//! few minutes (`accounts/probe.json`) so `kith account list`, the picker and every launch don't each make one.
//! Nothing of the answer is kept or shown but the short reason: no token or key is read here, and the request's own text
//! is never copied.

use super::{Ctx, TIMED_OUT, state};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// How long a definite answer (works, or refused) is kept.
const KEEP_SECS: f64 = 600.0;

/// How long a probe that timed out is not repeated: the login reads as ready meanwhile. Without it every status check
/// under load started another `claude`, which made the load worse.
const UNKNOWN_SECS: f64 = 90.0;

fn cache_file(ctx: &Ctx<'_>) -> PathBuf {
    ctx.machine.join("accounts").join("probe.json")
}

/// One lock file per login, so two logins never wait on each other.
pub(super) fn lock_file(ctx: &Ctx<'_>, key: &str) -> PathBuf {
    // FNV-1a: stable across processes and versions, unlike `DefaultHasher`.
    let hash = key.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    ctx.machine
        .join("accounts")
        .join(format!("probe-{hash:016x}.lock"))
}

/// Holds the login's probe lock until dropped. The lock belongs to the open file, so a process that dies lets go of it.
struct Held(#[allow(dead_code)] Option<std::fs::File>);

#[allow(unsafe_code)] // flock(2) on a descriptor this function owns
fn lock(ctx: &Ctx<'_>, key: &str) -> Held {
    let path = lock_file(ctx, key);
    let _ = std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")));
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .ok();
    #[cfg(unix)]
    if let Some(f) = &file {
        use std::os::fd::AsRawFd;
        // Blocks until the probe in flight (at most the status timeout) is done; a failure only costs a duplicate probe.
        unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) };
    }
    Held(file)
}

fn read_cache(file: &Path) -> Map<String, Value> {
    std::fs::read(file)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// The kept entry for `key` when it is still fresh.
fn fresh<'a>(cache: &'a Map<String, Value>, key: &str, now: f64) -> Option<&'a Value> {
    let e = cache.get(key)?;
    let at = e.get("at").and_then(Value::as_f64)?;
    let keep = if e.get("unknown") == Some(&Value::Bool(true)) {
        UNKNOWN_SECS
    } else {
        KEEP_SECS
    };
    (0.0..keep).contains(&(now - at)).then_some(e)
}

/// The refusal an entry holds; none for ready and for unknown.
fn why_of(entry: &Value) -> Option<String> {
    entry.get("why").and_then(Value::as_str).map(str::to_owned)
}

/// `Some(reason)` when the login in `directory` (the default login when `None`) is signed in but refused.
pub fn refused(ctx: &Ctx<'_>, directory: Option<&Path>, now: f64) -> Option<String> {
    let key = directory.map_or_else(
        || "default".to_owned(),
        |d| d.to_string_lossy().into_owned(),
    );
    let file = cache_file(ctx);
    if let Some(e) = fresh(&read_cache(&file), &key, now) {
        return why_of(e);
    }
    // One probe per login at a time: a caller that waited here finds the first one's answer and uses it.
    let _held = lock(ctx, &key);
    let mut cache = read_cache(&file);
    if let Some(e) = fresh(&cache, &key, now) {
        return why_of(e);
    }
    let dir = directory.map(|d| d.to_string_lossy().into_owned());
    let env: Vec<(&str, &str)> = dir
        .as_deref()
        .map(|d| ("CLAUDE_CONFIG_DIR", d))
        .into_iter()
        .collect();
    // Light on purpose: no MCP servers, settings, slash commands or tools, so the request is a few thousand tokens.
    // Not `--bare`: that ignores the claude.ai login and answers "Not logged in".
    let (code, out) = ctx.out.status(
        &[
            "claude",
            "-p",
            "ok",
            "--model",
            "haiku",
            "--output-format",
            "json",
            "--max-turns",
            "1",
            "--no-session-persistence",
            "--strict-mcp-config",
            "--setting-sources",
            "",
            "--disable-slash-commands",
            "--tools",
            "",
        ],
        &env,
    );
    // A claude that is not installed says nothing and is not kept.
    code?;
    // One that is too slow says nothing about the subscription: ready, and not asked again for a while.
    let unknown = code == Some(TIMED_OUT);
    let why = if unknown { None } else { reason(code, &out) };
    let mut entry = json!({"at": now, "why": why});
    if unknown {
        entry["unknown"] = Value::Bool(true);
    }
    cache.insert(key, entry);
    // best effort: a cache that can't be written only costs the next call another probe
    if let Ok(bytes) = serde_json::to_vec(&cache) {
        let _ = state::write_atomic(&file, &bytes, 0o600);
    }
    why
}

/// The short reason when the answer is a refusal: HTTP 403, or a billing or payment refusal.
fn reason(code: Option<i32>, out: &str) -> Option<String> {
    let text = match serde_json::from_str::<Value>(out) {
        Ok(Value::Object(d)) => {
            if d.get("is_error") != Some(&Value::Bool(true)) {
                return None;
            }
            d.get("result")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        }
        // a plain-text failure
        _ if code != Some(0) => out.to_owned(),
        _ => return None,
    }
    .to_lowercase();
    let forbidden = text.contains("403") || text.contains("forbidden");
    let detail = if text.contains("past due") || text.contains("payment") {
        Some("payment past due")
    } else if text.contains("billing") || text.contains("credit balance") {
        Some("billing problem")
    } else {
        None
    };
    match (forbidden, detail) {
        (true, Some(d)) => Some(format!("subscription refused (403): {d}")),
        (true, None) => Some("subscription refused (403)".to_owned()),
        (false, Some(d)) => Some(format!("subscription refused: {d}")),
        (false, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::reason;

    #[test]
    fn only_a_403_or_a_billing_refusal_reads_as_refused() {
        let err = |m: &str| format!(r#"{{"is_error":true,"result":"{m}"}}"#);
        assert_eq!(reason(Some(0), r#"{"is_error":false,"result":"ok"}"#), None);
        assert_eq!(
            reason(Some(1), &err("API Error: 403 payment past due")).as_deref(),
            Some("subscription refused (403): payment past due")
        );
        assert_eq!(
            reason(Some(1), &err("Your credit balance is too low")).as_deref(),
            Some("subscription refused: billing problem")
        );
        assert_eq!(
            reason(Some(1), "403 Forbidden").as_deref(),
            Some("subscription refused (403)")
        );
        // a network or overload failure is not a refusal
        assert_eq!(reason(Some(1), &err("API Error: 529 overloaded")), None);
    }
}
