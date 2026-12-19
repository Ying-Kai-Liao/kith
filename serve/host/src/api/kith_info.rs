//! What a kith bot is, for its detail page: the agent's `--info-json` passed through, a read of one file of its
//! memory folder, and a search of that memory. The contract is in `serve/docs/bot-info.md` (beside `place-folders.md`,
//! which `folders.rs` points to).
//! The reads are open to a paired phone (none is in `LOCAL_ONLY`); `kithSetPermission` writes through to hq, like `updateBot`
//! it needs the Control scope. Not Kith's own bot memory (`memory`).

use super::str_arg;
use crate::agent::hq;
use crate::hub::Hub;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::io::Read as _;
use std::ops::ControlFlow;
use std::path::{Component, Path};
use std::sync::Arc;

/// The most of a memory file one call returns.
const FILE_CAP: u64 = 512 * 1024;
const SEARCH_DEFAULT: u64 = 20;
const SEARCH_MAX: u64 = 50;

pub(super) async fn call(hub: &Arc<Hub>, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    Ok(ControlFlow::Break(match method {
        "kithInfo" => match bot_agent(hub, str_arg(&b, "botId")?)? {
            Agent::None => json!({"info": null, "fetchedAt": now_ms()}),
            Agent::Gone(name) => json!({
                "info": null, "fetchedAt": now_ms(),
                "error": format!("{name} is no longer one of kith's agents"),
            }),
            Agent::Kith(name) => {
                let got = hq::info(&name, b["refresh"] == true).await;
                match got.info {
                    Ok(mut info) => {
                        crate::followups::annotate(&hub.store, &name, &mut info, now_ms_i64());
                        forget_builtin_schedules_error(hub, str_arg(&b, "botId")?, &mut info);
                        json!({"info": info, "fetchedAt": got.fetched_at})
                    }
                    Err(e) => json!({"info": null, "error": e, "fetchedAt": got.fetched_at}),
                }
            }
        },
        // Write-through for the one setting hq keeps per Mac: the app's choice goes to hq (`kith <agent> set
        // permission`), and the answer is hq's info read back, so every device shows what the next turn will use.
        "kithSetPermission" => {
            let name = kith_only(bot_agent(hub, str_arg(&b, "botId")?)?)?;
            let mode = b["mode"].as_str().ok_or_else(|| anyhow!("mode is required"))?;
            let got = hq::set_permission(&name, mode).await?;
            match got.info {
                Ok(info) => json!({"info": info, "fetchedAt": got.fetched_at}),
                Err(e) => json!({"info": null, "error": e, "fetchedAt": got.fetched_at}),
            }
        }
        // The model a voice call runs on (`kith <agent> set call-model`): sonnet, haiku, opus, `own` (the agent's own
        // model) or `default` (back to kith's default); hq's info read back, as with the permission mode.
        "kithSetCallModel" => {
            let name = kith_only(bot_agent(hub, str_arg(&b, "botId")?)?)?;
            let model = b["model"].as_str().map(str::trim).ok_or_else(|| anyhow!("model is required"))?;
            if model.is_empty() || model.starts_with('-') || model.contains(char::is_whitespace) {
                bail!("model must be a model name, own or default");
            }
            let got = hq::set_call_model(&name, model).await?;
            match got.info {
                Ok(info) => json!({"info": info, "fetchedAt": got.fetched_at}),
                Err(e) => json!({"info": null, "error": e, "fetchedAt": got.fetched_at}),
            }
        }
        // The agent's own model, effort or harness (`kith <agent> set model|effort|harness`, with `--model` for a
        // harness change): written to agent.md by the CLI, the app never writes it. `default` forgets the value.
        // Owner only (not on the member or bot lists); hq's info read back, as with the permission mode.
        "kithSetSetting" => {
            let name = kith_only(bot_agent(hub, str_arg(&b, "botId")?)?)?;
            let Some(setting @ ("model" | "effort" | "harness")) = b["setting"].as_str() else {
                bail!("setting must be model, effort or harness");
            };
            let word = |v: &Value, what: &str| -> Result<String> {
                match v.as_str().map(str::trim).filter(|w| !w.is_empty()) {
                    Some(w) if !w.starts_with('-') && !w.contains(char::is_whitespace) => Ok(w.to_owned()),
                    _ => bail!("{what} must be a name or default"),
                }
            };
            let value = word(&b["value"], setting)?;
            let model =
                if setting == "harness" && !b["model"].is_null() { Some(word(&b["model"], "model")?) } else { None };
            let extra: Vec<&str> = model.iter().flat_map(|m| ["--model", m.as_str()]).collect();
            let got = hq::set_setting(&name, setting, &value, &extra).await?;
            match got.info {
                Ok(info) => json!({"info": info, "fetchedAt": got.fetched_at}),
                Err(e) => json!({"info": null, "error": e, "fetchedAt": got.fetched_at}),
            }
        }
        // The engines table as the CLI prints it (`kith engines --json`), passed through: the app's quick-chat picker
        // and the engine sheet read installed / acp from it. Owner only (not on the member or bot lists). A kith
        // that can't run, or an old one, answers with its own error text.
        "kithEngines" => hq::json_cmd(&["engines", "--json"]).await?,
        // The Schedule card's buttons for a kith job: kith-sched does it, as the job's person (`hq::schedule`). Owner
        // only, like every method a member's contract doesn't list. hq's info read back, so the card shows the job now.
        "kithSchedule" => {
            let name = kith_only(bot_agent(hub, str_arg(&b, "botId")?)?)?;
            let id = str_arg(&b, "id")?;
            let op = match b["op"].as_str() {
                Some(op @ ("pause" | "resume" | "run")) => op,
                Some("remove") => "rm",
                _ => bail!("op must be pause, resume, run or remove"),
            };
            let got = hq::schedule(&name, id, op).await?;
            // A removed follow-up ends its host row too, as the owner's doing (the job was dropped first).
            if op == "rm" {
                // The sweep holds the follow-ups lock across calls to the core: take it off the async workers.
                let (hub, agent, job) = (hub.clone(), name.clone(), id.to_owned());
                let _ = tokio::task::spawn_blocking(move || {
                    crate::followups::cancelled_by_owner(&hub.store, &agent, &job, now_ms_i64());
                    let _ = hub.store.routine_mark_delete(&agent, &job);
                })
                .await;
            }
            let mut got = annotated(hub, &name, got);
            if let Ok(info) = &mut got.info {
                forget_builtin_schedules_error(hub, str_arg(&b, "botId")?, info);
            }
            match got.info {
                Ok(info) => json!({"info": info, "fetchedAt": got.fetched_at}),
                Err(e) => json!({"info": null, "error": e, "fetchedAt": got.fetched_at}),
            }
        }
        // Every kith agent's schedules in one answer, for the You > Routines page: the per-agent `kithInfo` reads
        // (cached, single-flight) fanned out, each job tagged with its agent and bot. Owner only. The built-in
        // scratch agent is skipped (no jobs, no error): kith-sched doesn't know it, so its read always errors. An agent is read
        // once, through the owner's own bot: an invited person's chat with it is skipped (see `owner_targets`).
        "kithSchedules" => all_schedules(hub, b["refresh"] == true).await?,
        "kithMemoryFile" => {
            let name = kith_only(bot_agent(hub, str_arg(&b, "botId")?)?)?;
            let path = str_arg(&b, "path")?.to_owned();
            let info = hq::info(&name, false).await.info;
            let info = info.map_err(|e| anyhow!("can't tell where {name}'s memory is: {e}"))?;
            let dir = info["memory"]["dir"].as_str().ok_or_else(|| anyhow!("{name} has no memory folder"))?;
            let dir = dir.to_owned();
            tokio::task::spawn_blocking(move || read_memory_file(Path::new(&dir), &path)).await??
        }
        "kithMemorySearch" => {
            let name = kith_only(bot_agent(hub, str_arg(&b, "botId")?)?)?;
            let query = b["query"].as_str().unwrap_or_default().trim();
            if query.is_empty() {
                return Ok(ControlFlow::Break(json!({"hits": []})));
            }
            let limit = b["limit"].as_u64().unwrap_or(SEARCH_DEFAULT).clamp(1, SEARCH_MAX) as usize;
            match hq::memory_search(&name, query, limit).await {
                Ok(hits) => {
                    // Learned-skill and shared-file hits keep absolute paths: only the ones inside the memory
                    // folder can be opened with `kithMemoryFile`.
                    let dir = hq::info(&name, false)
                        .await
                        .info
                        .ok()
                        .and_then(|i| i["memory"]["dir"].as_str().map(str::to_owned));
                    let hits = tokio::task::spawn_blocking(move || mark_openable(hits, dir.as_deref())).await?;
                    json!({"hits": hits})
                }
                Err(e) => json!({"hits": [], "error": format!("{e:#}")}),
            }
        }
        _ => return Ok(ControlFlow::Continue(b)),
    }))
}

/// `got` with the host's follow-ups joined to its `info` (what `kithInfo` shows), for the answers that read the info back.
pub(super) fn annotated(hub: &Hub, agent: &str, mut got: hq::InfoRun) -> hq::InfoRun {
    if let Ok(info) = &mut got.info {
        crate::followups::annotate(&hub.store, agent, info, now_ms_i64());
    }
    got
}

pub(super) enum Agent {
    /// A bot that is not a kith agent (or a group).
    None,
    /// A kith bot whose agent kith no longer lists.
    Gone(String),
    Kith(String),
}

pub(super) fn bot_agent(hub: &Hub, id: &str) -> Result<Agent> {
    let row = hub.store.bot(id)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("no such bot"))?;
    let cfg = row.config;
    let Some(name) = cfg.hq_agent.clone().map(String::from).filter(|_| !cfg.is_group()) else {
        return Ok(Agent::None);
    };
    let gone = hub.store.kv_get(&crate::hub::hq::gone_key(id)).is_some();
    Ok(if gone { Agent::Gone(name) } else { Agent::Kith(name) })
}

pub(super) fn kith_only(agent: Agent) -> Result<String> {
    match agent {
        Agent::Kith(name) => Ok(name),
        Agent::None => bail!("this bot isn't a kith agent"),
        Agent::Gone(name) => bail!("{name} is no longer one of kith's agents"),
    }
}

pub(super) async fn all_schedules(hub: &Hub, fresh: bool) -> Result<Value> {
    let targets = owner_targets(hub.store.bots()?, |row| match bot_agent(hub, &row.config.id) {
        Ok(Agent::Kith(name)) => Some(name),
        _ => None,
    });
    let reads = futures::future::join_all(targets.into_iter().map(|(bot_id, name)| async move {
        let got = hq::info(&name, fresh).await;
        (bot_id, name, got.info, got.fetched_at)
    }))
    .await;
    // The host's follow-up rows join the jobs they set; the ones that ended today are listed beside, with their agent.
    let mut ended = Vec::new();
    let reads: Vec<Read> = reads
        .into_iter()
        .map(|(bot_id, name, info, at)| {
            let info = info.map(|mut info| {
                crate::followups::annotate(&hub.store, &name, &mut info, now_ms_i64());
                for mut f in info["followUpsEnded"].as_array().cloned().unwrap_or_default() {
                    f["agent"] = json!(name);
                    f["botId"] = json!(bot_id);
                    ended.push(f);
                }
                info
            });
            (bot_id, name, info, at)
        })
        .collect();
    let mut merged = merge_schedules(reads);
    merged["followUpsEnded"] = json!(ended);
    Ok(merged)
}

/// One read per agent, from the owner's own bot. An invited person's chat with an agent (`config.person` set, made by
/// `people::start_chat`) is another copy of the same agent: reading it too listed every routine once per copy, under a
/// bot id the owner's app doesn't hold. Rows from before `person` existed have none and mean the owner. If an agent
/// somehow has two owner bots, the oldest wins (`created_at`, then id), so the pick is the same on every call. An agent
/// whose owner bot is gone is skipped, not read through a person chat: this page lists the owner's agents.
fn owner_targets(
    mut rows: Vec<crate::store::BotRow>,
    name_of: impl Fn(&crate::store::BotRow) -> Option<String>,
) -> Vec<(String, String)> {
    rows.retain(|r| r.is_hq_live() && has_routines(r) && r.config.person.is_none());
    rows.sort_by(|a, b| (a.config.created_at, &a.config.id).cmp(&(b.config.created_at, &b.config.id)));
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for row in &rows {
        if let Some(name) = name_of(row)
            && seen.insert(name.clone())
        {
            out.push((row.config.id.clone(), name));
        }
    }
    out
}

/// A built-in bot's info without the schedules error kith-sched gives it (see `has_routines`): it has no routines, and
/// the apps show that error as "couldn't read the routines". A real agent's error stays.
fn forget_builtin_schedules_error(hub: &Hub, bot_id: &str, info: &mut Value) {
    if hub.store.bot(bot_id).ok().flatten().is_some_and(|r| !has_routines(&r)) {
        drop_schedules_error(info);
    }
}

fn drop_schedules_error(info: &mut Value) {
    if let Some(errors) = info["errors"].as_object_mut() {
        errors.remove("schedules");
        if errors.is_empty()
            && let Some(o) = info.as_object_mut()
        {
            o.remove("errors");
        }
    }
    info["schedules"] = json!([]);
}

/// Whether a bot's agent can have routines. The built-in scratch agent keeps nothing and kith-sched doesn't list it
/// (`kith scratch --info-json` answers `errors.schedules: "no agent 'scratch'"`), so it gets no entry and no error.
/// The kernel's `builtin` flag decides, not the name: a kept chat is an ordinary agent (builtin false) and is listed.
fn has_routines(row: &crate::store::BotRow) -> bool {
    !row.config.builtin
}

type Read = (String, String, Result<Value, String>, u64);

/// The `kithSchedules` answer from what each agent's info read gave: jobs sorted by agent, then id.
fn merge_schedules(reads: Vec<Read>) -> Value {
    let mut jobs: Vec<(String, String, Value)> = Vec::new();
    let mut errors = serde_json::Map::new();
    let mut oldest: Option<u64> = None;
    for (bot_id, name, info, at) in reads {
        oldest = Some(oldest.map_or(at, |o| o.min(at)));
        let info = match info {
            Ok(info) => info,
            Err(e) => {
                errors.insert(bot_id, json!(e));
                continue;
            }
        };
        if let Some(e) = info["errors"]["schedules"].as_str() {
            errors.insert(bot_id.clone(), json!(e));
        }
        for mut job in info["schedules"].as_array().cloned().unwrap_or_default() {
            let Some(obj) = job.as_object_mut() else { continue };
            obj.insert("agent".into(), json!(name));
            obj.insert("botId".into(), json!(bot_id));
            let id = obj.get("id").and_then(Value::as_str).unwrap_or_default().to_owned();
            jobs.push((name.clone(), id, job));
        }
    }
    jobs.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    let jobs: Vec<Value> = jobs.into_iter().map(|j| j.2).collect();
    json!({"schedules": jobs, "errors": errors, "fetchedAt": oldest.unwrap_or_else(now_ms)})
}

fn now_ms_i64() -> i64 {
    crate::store::now_ms()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Adds `"openable"` to each hit: whether `kithMemoryFile` would accept its path.
fn mark_openable(hits: Vec<Value>, dir: Option<&str>) -> Vec<Value> {
    hits.into_iter()
        .map(|mut hit| {
            let ok = dir.zip(hit["path"].as_str()).is_some_and(|(d, p)| resolve_memory_file(Path::new(d), p).is_ok());
            hit["openable"] = ok.into();
            hit
        })
        .collect()
}

/// `path` (relative) inside `dir`, as a regular file. Both sides are resolved first, so a symlink that leaves the
/// folder is refused like `..` is.
fn resolve_memory_file(dir: &Path, path: &str) -> Result<(std::path::PathBuf, std::fs::Metadata)> {
    let rel = Path::new(path);
    if path.is_empty()
        || rel.is_absolute()
        || rel.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        bail!("`{path}` isn't a path inside the memory folder");
    }
    let root = dir.canonicalize().map_err(|_| anyhow!("the memory folder isn't readable here"))?;
    let file = root.join(rel).canonicalize().map_err(|_| anyhow!("`{path}` isn't in the memory folder"))?;
    if !file.starts_with(&root) {
        bail!("`{path}` is outside the memory folder");
    }
    let meta = std::fs::metadata(&file)?;
    if !meta.is_file() {
        bail!("`{path}` isn't a file");
    }
    Ok((file, meta))
}

/// `path` (relative) inside `dir`, as text, at most [`FILE_CAP`] bytes.
fn read_memory_file(dir: &Path, path: &str) -> Result<Value> {
    let (file, _) = resolve_memory_file(dir, path)?;
    // The checks above can go stale before the open (a FIFO or a link swapped in): never block on a pipe, never
    // follow a link, and trust only the open handle's own metadata.
    // (Windows opens a link itself rather than what it points to, then refuses a reparse point on the open handle.)
    let handle = {
        let mut opts = std::fs::OpenOptions::new();
        opts.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            opts.custom_flags(crate::hqmem::FILE_FLAG_OPEN_REPARSE_POINT);
        }
        opts.open(&file)
    }
    .map_err(|_| anyhow!("`{path}` can't be opened"))?;
    let meta = handle.metadata()?;
    #[cfg(windows)]
    if crate::hqmem::is_reparse_point(&meta) {
        bail!("`{path}` is a link or a cloud or placeholder file (reparse point); kith won't open it");
    }
    if !meta.is_file() {
        bail!("`{path}` isn't a file");
    }
    let mut bytes = Vec::new();
    handle.take(FILE_CAP).read_to_end(&mut bytes)?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    Ok(json!({
        "path": path, "text": String::from_utf8_lossy(&bytes), "bytes": meta.len(),
        "modified": modified, "truncated": meta.len() > FILE_CAP,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(bot: &str, agent: &str, info: Result<Value, &str>, at: u64) -> Read {
        (bot.into(), agent.into(), info.map_err(str::to_owned), at)
    }

    fn row(id: &str, person: Option<&str>, created_at: i64, deleted: bool) -> crate::store::BotRow {
        let config = serde_json::from_value(json!({
            "id": id, "name": id, "backend": "claude", "cwd": "/", "person": person, "createdAt": created_at,
        }))
        .unwrap();
        crate::store::BotRow { config, rev: 0, deleted, session_id: None, read_rev: 0 }
    }

    #[test]
    fn an_agent_is_read_once_through_its_owner_bot() {
        let rows = vec![
            row("chat-a", Some("jasmine"), 1, false),
            row("owner", None, 5, false),
            row("chat-b", Some("bot-7a"), 2, false),
            row("owner-newer", None, 9, false),
            row("only-chats", Some("sam"), 3, false),
            row("gone-owner", None, 4, true),
        ];
        let got =
            owner_targets(rows, |r| Some(if r.config.id == "only-chats" { "guest-only" } else { "personal" }.into()));
        assert_eq!(
            got,
            [("owner".to_owned(), "personal".to_owned())],
            "person chats and the newer owner bot are skipped"
        );
    }

    #[test]
    fn schedules_are_tagged_sorted_and_failures_land_in_errors() {
        let got = merge_schedules(vec![
            read(
                "b2",
                "personal",
                Ok(json!({"schedules": [{"id": "z", "paused": true}, {"id": "a", "last_run": null}]})),
                50,
            ),
            read("b1", "architect", Ok(json!({"schedules": [{"id": "daily", "last_status": "running"}]})), 70),
            read("b3", "devops", Err("kith is unwell"), 60),
            read("b4", "marketing", Ok(json!({"schedules": [], "errors": {"schedules": "jobs.json unreadable"}})), 90),
            read("b5", "product-lead", Ok(json!({"version": 1})), 80),
        ]);
        let ids: Vec<_> = got["schedules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|j| (j["agent"].as_str().unwrap(), j["id"].as_str().unwrap(), j["botId"].as_str().unwrap()))
            .collect();
        assert_eq!(ids, [("architect", "daily", "b1"), ("personal", "a", "b2"), ("personal", "z", "b2")]);
        assert_eq!(got["schedules"][0]["last_status"], "running", "fields pass through");
        assert_eq!(got["errors"], json!({"b3": "kith is unwell", "b4": "jobs.json unreadable"}));
        assert_eq!(got["fetchedAt"], 50, "the oldest read");
    }

    #[test]
    fn a_builtin_bots_info_loses_the_schedules_error_and_keeps_other_errors() {
        let mut info = json!({"errors": {"schedules": "no agent 'scratch'", "memory": "x"}});
        drop_schedules_error(&mut info);
        assert_eq!(info, json!({"errors": {"memory": "x"}, "schedules": []}));
        let mut only = json!({"errors": {"schedules": "no agent"}});
        drop_schedules_error(&mut only);
        assert_eq!(only, json!({"schedules": []}));
    }

    #[test]
    fn nothing_to_read_still_has_the_shape() {
        let got = merge_schedules(vec![]);
        assert_eq!(got["schedules"], json!([]));
        assert_eq!(got["errors"], json!({}));
        assert!(got["fetchedAt"].as_u64().unwrap() > 0);
    }
}
