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

fn cache_file(ctx: &Ctx<'_>) -> PathBuf {
    ctx.machine.join("accounts").join("probe.json")
}

/// `Some(reason)` when the login in `directory` (the default login when `None`) is signed in but refused.
pub fn refused(ctx: &Ctx<'_>, directory: Option<&Path>, now: f64) -> Option<String> {
    let key = directory.map_or_else(
        || "default".to_owned(),
        |d| d.to_string_lossy().into_owned(),
    );
    let file = cache_file(ctx);
    let mut cache: Map<String, Value> = std::fs::read(&file)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    if let Some(e) = cache.get(&key)
        && let Some(at) = e.get("at").and_then(Value::as_f64)
        && (0.0..KEEP_SECS).contains(&(now - at))
    {
        return e.get("why").and_then(Value::as_str).map(str::to_owned);
    }
    let dir = directory.map(|d| d.to_string_lossy().into_owned());
    let env: Vec<(&str, &str)> = dir
        .as_deref()
        .map(|d| ("CLAUDE_CONFIG_DIR", d))
        .into_iter()
        .collect();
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
        ],
        &env,
    );
    // A claude that is missing or too slow says nothing about the subscription: not kept, not refused.
    if code.is_none() || code == Some(TIMED_OUT) {
        return None;
    }
    let why = reason(code, &out);
    cache.insert(key, json!({"at": now, "why": why}));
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
