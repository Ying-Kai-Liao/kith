//! `kith kernel rename OLD NEW`: `kith rename` as a client of the core's `agents.rename` row (`kith-kernel`'s `rename` module).
//! Like `wake_cmd`, this is the one place that reaches the core, because the crate never does: each call is `core-call`'s own, in
//! this process (`core_front::core_call_within`). `kernel/bin/kith` routes `kith rename` here when the program lists `rename`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use kith_kernel::paths::process_env;
use kith_kernel::rename::run;
use kith_kernel::wake::{Call, Fail};
use serde_json::{Value, json};

use crate::core_front::{self, CallEnd};
use crate::store::{Outcome, RenameRec, Store};

/// The rename waits for the package facts of both folders (a disk read) before it takes the core lock.
const CALL_SECS: u64 = 30;

/// `agents.rename` reaches the owner socket through `core-call`'s own list (`core_front::CORE_CALL_METHODS`). A call whose
/// answer was lost is safe to make again: the same rename answers its own record.
fn call(method: &str, params: &Value) -> Result<Value, Fail> {
    match core_front::core_call_within(method, params, Duration::from_secs(CALL_SECS)) {
        CallEnd::Answered(mut v) if v.is_object() => {
            // A dry run says what the host would do too: its bots and tables, read from a copy of serve.db.
            if method == "agents.rename" && params["dryRun"] == true {
                // A run with no host (another Kith home) reads no serve.db, so the host's part is not previewed.
                match crate::service::reach_db() {
                    Ok(db) => add_host_preview(&mut v, params, &db),
                    Err(why) => no_host_preview(&mut v, why),
                }
            }
            Ok(v)
        }
        CallEnd::Answered(_) => Err(Fail::NoAnswer("the answer is not a JSON object".to_owned())),
        CallEnd::Refused(why) => Err(Fail::Refused(if why.is_empty() { "refused".to_owned() } else { why })),
        CallEnd::NoAnswer(why, code) => {
            Err(Fail::NoAnswer(if why.is_empty() { format!("core-call exited {code}") } else { why }))
        }
    }
}

/// `kith kernel rename OLD NEW [--json]`; returns the exit code.
pub fn main(args: &[String]) -> i32 {
    let (mut out, mut err) = (std::io::stdout().lock(), std::io::stderr().lock());
    let c: &Call = &call;
    run(args, &process_env, c, &mut out, &mut err)
}

fn no_host_preview(said: &mut Value, why: &str) {
    said["host"] = Value::Null;
    if let Some(lines) = said["lines"].as_array_mut() {
        lines.push(format!("host: not previewed: {why}").into());
    }
}

/// Adds what the host's follow (`Store::apply_agent_rename`) would change to a dry run's answer: `host` (bots moved and
/// merged, tables re-keyed, rows dropped) and the same in `lines`, so the plain and the `--json` output both show it.
/// Read-only: the real code runs on a copy of `db`, which is removed again. A host that has no database has nothing to do.
fn add_host_preview(said: &mut Value, params: &Value, db: &Path) {
    let line = |said: &mut Value, text: String| {
        if let Some(lines) = said["lines"].as_array_mut() {
            lines.push(text.into());
        }
    };
    let (old, new) = (params["old"].as_str().unwrap_or_default(), params["to"].as_str().unwrap_or_default());
    if !db.is_file() {
        said["host"] = Value::Null;
        line(said, "host: no database here, so no host bots to move".to_owned());
        return;
    }
    // Any seq above the host's cursor: the preview applies the record the real run will write.
    let rec = RenameRec {
        seq: i64::MAX,
        old: old.to_owned(),
        new: new.to_owned(),
        at: i64::MAX,
        hand_moved: said["handMoved"] == true,
    };
    // Beside serve.db, not in the shared temp folder: the copy holds token hashes and device keys.
    let dir = db.parent().map_or_else(|| PathBuf::from("rename-preview"), |d| d.join("rename-preview"));
    match Store::preview_agent_rename_at(db, &rec, None, &dir) {
        Ok(Outcome::Applied(a)) => {
            said["host"] = json!({
                "botsMoved": a.moved.iter().map(|(id, person)| json!({"bot": id, "person": person})).collect::<Vec<_>>(),
                "botsMerged": a.merged.iter().map(|(fresh, into, n)| json!({"bot": fresh, "into": into, "entries": n})).collect::<Vec<_>>(),
                "botsUnhidden": a.unhidden,
                "rowsRekeyed": a.rekeyed.iter().map(|(t, n)| json!({"table": t, "rows": n})).collect::<Vec<_>>(),
                "rowsDropped": a.dropped,
            });
            for l in a.lines(old, new) {
                line(said, l);
            }
            if a.moved.is_empty() && a.rekeyed.is_empty() {
                line(said, "host: nothing to change".to_owned());
            }
        }
        Ok(_) => line(said, "host: nothing to change".to_owned()),
        Err(error) => {
            said["host"] = Value::Null;
            line(said, format!("host: could not read {} ({error:#}); the host's part is not shown", db.display()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db_with_two_bots() -> (PathBuf, Store) {
        let dir = std::env::temp_dir().join(format!("kith-rename-cmd-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("serve.db");
        let s = Store::open(&path).unwrap();
        for (id, agent, person) in
            [("owner-old", "ask-kai", None), ("owner-new", "whos-kai", None), ("tommy-old", "ask-kai", Some("tommy"))]
        {
            let mut v = json!({"id": id, "name": agent, "backend": "claude", "cwd": "/x", "hqAgent": agent});
            if let Some(p) = person {
                v["person"] = p.into();
            }
            s.save_bot(&serde_json::from_value(v).unwrap()).unwrap();
        }
        (path, s)
    }

    #[test]
    fn a_dry_run_adds_the_hosts_part_and_writes_nothing() {
        let (db, store) = db_with_two_bots();
        let configs = |s: &Store| -> Vec<String> {
            s.bots().unwrap().into_iter().map(|b| serde_json::to_string(&b.config).unwrap()).collect()
        };
        let before = configs(&store);
        let mut said = json!({"old": "ask-kai", "new": "whos-kai", "handMoved": true, "lines": ["core line"]});
        add_host_preview(&mut said, &json!({"old": "ask-kai", "to": "whos-kai", "dryRun": true}), &db);
        assert_eq!(said["host"]["botsMoved"].as_array().unwrap().len(), 2);
        assert_eq!(said["host"]["botsMerged"], json!([{"bot": "owner-new", "into": "owner-old", "entries": 0}]));
        let lines: Vec<&str> = said["lines"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert_eq!(lines[0], "core line");
        assert!(lines.iter().any(|l| l.contains("owner-new") && l.contains("folds into owner-old")), "{lines:?}");
        assert_eq!(configs(&store), before, "the real database is untouched");
        assert_eq!(store.renames_seen(), 0);
    }

    #[test]
    fn a_dry_run_with_no_host_says_why_the_hosts_part_is_missing() {
        let mut said = json!({"lines": ["core line"]});
        no_host_preview(&mut said, "why");
        assert_eq!(said, json!({"host": null, "lines": ["core line", "host: not previewed: why"]}));
    }

    #[test]
    fn no_database_says_so() {
        let mut said = json!({"lines": []});
        add_host_preview(&mut said, &json!({"old": "a", "to": "b"}), Path::new("/no/such/serve.db"));
        assert!(said["host"].is_null());
        assert_eq!(said["lines"].as_array().unwrap().len(), 1);
    }
}
