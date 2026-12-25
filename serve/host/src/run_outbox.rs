//! Runs' outboxes: what `kith-send` leaves for the app from an app chat's run or a `kith-sched` job.
//!
//! `<machine>/outbox/<run>/` holds a run's items (`<n>.json`, and the files they name). `<run>.json` beside it, written
//! by whoever started the run and out of the run's reach (a guest's sandbox may write that one folder only), says whom
//! the run was for. Each item lands once, across restarts too, in that person's own chat with the agent, never in a
//! group. The run may still be writing, so items and their files are moved into `.taken/<run>/`, where nothing but the
//! host writes, before anything in them is trusted.
//!
//! A person's scheduled run goes through `deliver`: their chat is made if they have none yet, and they get a push. A run
//! file that names something this host does not know (a room, say) is set aside: nothing is posted anywhere, and it is
//! never read as the owner's. `deliver`'s `Dest::Room` is never built here: only the group routines' own step posts in a
//! room (`room_routines::clock`), so a detached run still cannot post in a group.
//!
//! Two items become cards (`crate::rich_card`): a `kith-sched` change, checked against the agent's live jobs before
//! it is shown, and a scheduled run's brief.
use crate::chat::files;
use crate::deliver::{self, Dest};
use crate::hub::Hub;
use crate::remote::push::AlertKind;
use crate::rich_card;
use crate::store::{EntryKind, Lane};
use anyhow::{Context as _, Result};
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

const MAX_ITEM: u64 = 1 << 20;
const MAX_FILES: usize = 10;
/// A schedule run's box, empty this long, is done with.
const KEEP_EMPTY: Duration = Duration::from_secs(24 * 3600);
const TAKEN: &str = ".taken";

/// Every field a starter writes (`schedule_meta`, `make`, `kith-sched`). Another one is a destination this host does
/// not know, so it refuses the file.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Meta {
    agent: String,
    person: Option<String>,
    #[serde(default)]
    via: String,
    job: Option<String>,
    cron: Option<String>,
    /// The thread of the person's chat a fired follow-up answers in (the root entry's id). Written by the starter, never by the run.
    #[serde(default)]
    thread: Option<String>,
    /// Set for a fired follow-up's run: its row, so the reply says what it is and the row learns where the reply landed.
    #[serde(default, rename = "followUp")]
    follow_up: Option<FollowUpMeta>,
    #[serde(default, rename = "at")]
    _at: IgnoredAny,
    /// The share number of a person's job, when it has one: [`deliver`] asks that the share still stands. Anything but
    /// a whole number refuses the file, so a broken one is never taken for none.
    #[serde(default, deserialize_with = "whole")]
    share: Option<i64>,
}

/// A field that is there must be a number: `null` too is refused.
fn whole<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    i64::deserialize(d).map(Some)
}

impl Meta {
    fn read(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice::<Self>(bytes).ok().filter(|m| matches!(m.via.as_str(), "" | "app" | "schedule"))
    }

    /// Where the run's items go when they are delivered rather than posted in place: a person's scheduled run. The
    /// owner's runs and everyone's app chats stay as they are. Never `Dest::Room`: a run's file may not pick a room.
    fn dest(&self) -> Option<Dest> {
        let person = self.person.clone().filter(|_| self.via == "schedule")?;
        Some(Dest::Person { agent: self.agent.clone(), person, share: self.share })
    }
}

#[derive(Deserialize)]
struct FollowUpMeta {
    id: String,
    job: String,
    quote: Option<String>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(default, rename = "as")]
    sender: String,
    text: Option<String>,
    caption: Option<String>,
    #[serde(default)]
    files: Vec<Stored>,
    schedule: Option<rich_card::Op>,
}

#[derive(Deserialize)]
struct Stored {
    file: String,
    name: String,
}

fn root() -> Option<PathBuf> {
    // Unit tests never touch a real outbox.
    if cfg!(test) {
        return Some(crate::service::default_data_dir().join("outbox"));
    }
    let machine = crate::kernel::var("MACHINE")
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| crate::kernel::machine_dir(&home)))?;
    Some(machine.join("outbox"))
}

/// The outbox of `agent`'s runs for `person`'s app chat (`None` is the owner), made if it isn't there:
/// `KITH_RUN_OUTBOX` for them.
pub fn for_chat(agent: &str, person: Option<&str>) -> Result<PathBuf> {
    make(&root().context("no home folder")?, agent, person)
}

/// The outbox of one scheduled run (`<machine>/outbox/sched-AGENT-JOB-NS/`), as `kith-sched`'s `run_outbox` made it: the run
/// leaves what it sends with `kith-send` here and who it is for is in `<run>.json` beside it, out of the run's reach.
///
/// A fired follow-up's run (`follow`) also has the thread it answers in and the follow-up's id and quote there.
pub fn for_schedule(
    agent: &str,
    job: &Value,
    person: Option<&str>,
    follow: Option<&crate::store::FollowUp>,
) -> Result<PathBuf> {
    let root = root().context("no home folder")?;
    let id = job["id"].as_str().unwrap_or_default();
    let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let run = clean(&format!("sched-{agent}-{id}-{ns}"));
    let dir = root.join(&run);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let meta = schedule_meta(agent, job, person, follow, at);
    let tmp = root.join(format!(".{run}.json.tmp"));
    std::fs::write(&tmp, meta.to_string())?;
    std::fs::rename(&tmp, root.join(format!("{run}.json")))?;
    Ok(dir)
}

/// The `<run>.json` of a scheduled run. A follow-up's adds `thread` (its source thread, `null` for none) and `followUp`.
fn schedule_meta(
    agent: &str,
    job: &Value,
    person: Option<&str>,
    follow: Option<&crate::store::FollowUp>,
    at: u64,
) -> Value {
    let id = job["id"].as_str().unwrap_or_default();
    let mut meta =
        json!({"agent": agent, "person": person, "via": "schedule", "job": id, "cron": job["cron"], "at": at});
    // As it is, a broken one too: the reader refuses it.
    if let Some(share) = job.get("share") {
        meta["share"] = share.clone();
    }
    if let Some(f) = follow {
        meta["thread"] = json!(f.source_thread);
        meta["followUp"] = json!({"id": f.id, "job": f.job_id, "quote": f.source_excerpt});
    }
    meta
}

fn make(root: &Path, agent: &str, person: Option<&str>) -> Result<PathBuf> {
    // A hash, so no two people's chats can ever share a folder however their ids are spelled.
    let who = files::digest_hex(&Sha256::digest(format!("{agent}\0{}", person.unwrap_or("\0owner"))));
    let run = format!("chat-{}-{}", clean(agent), &who[..16]);
    let dir = root.join(&run);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let meta = root.join(format!("{run}.json"));
    let tmp = root.join(format!(".{run}.json.tmp"));
    std::fs::write(&tmp, json!({"agent": agent, "person": person, "via": "app"}).to_string())?;
    std::fs::rename(&tmp, &meta)?;
    Ok(dir)
}

fn clean(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect()
}

fn valid(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && !name.starts_with('.')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// A file an item names: never another item.
fn is_data(name: &str) -> bool {
    valid(name) && !Path::new(name).extension().is_some_and(|e| e.eq_ignore_ascii_case("json"))
}

pub fn start(hub: &Arc<Hub>) {
    let Some(root) = root() else { return };
    let weak = Arc::downgrade(hub);
    let rt = tokio::runtime::Handle::current();
    tokio::spawn(async move {
        let mut clock = tokio::time::interval(Duration::from_secs(2));
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            clock.tick().await;
            let Some(hub) = weak.upgrade() else { break };
            let (root, rt) = (root.clone(), rt.clone());
            if let Err(error) = tokio::task::spawn_blocking(move || drain(&hub, &root, &|a| live_jobs(&rt, a))).await {
                tracing::warn!(%error, "run outbox will retry");
            }
        }
    });
}

/// What `kith-info` says `agent`'s jobs are now, not a cached answer: the run has just changed them.
fn live_jobs(rt: &tokio::runtime::Handle, agent: &str) -> Option<Vec<Value>> {
    let info = rt.block_on(crate::agent::hq::info(agent, true)).info.ok()?;
    info.get("schedules")?.as_array().cloned()
}

/// The agents' live jobs, read at most once a drain and only for an agent whose run changed one.
struct Live<'a> {
    read: &'a dyn Fn(&str) -> Option<Vec<Value>>,
    got: HashMap<String, Option<Vec<Value>>>,
}

impl Live<'_> {
    fn jobs(&mut self, agent: &str) -> Option<&[Value]> {
        self.got.entry(agent.to_owned()).or_insert_with(|| (self.read)(agent)).as_deref()
    }
}

/// [`drain`] of a test's own folder, for the tests that run a routine end to end.
#[cfg(test)]
pub(crate) fn drain_for_test(hub: &Hub, root: &Path) {
    drain(hub, root, &|_| None);
}

/// Posts every item waiting in `root`, each once.
fn drain(hub: &Hub, root: &Path, jobs: &dyn Fn(&str) -> Option<Vec<Value>>) {
    let Ok(list) = std::fs::read_dir(root) else { return };
    let mut live = Live { read: jobs, got: HashMap::new() };
    for meta_path in list.flatten().map(|e| e.path()) {
        let Some(run) = meta_path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".json")) else {
            continue;
        };
        if !valid(run) || !regular(&meta_path) {
            continue;
        }
        if let Err(error) = drain_run(hub, root, run, &meta_path, &mut live) {
            tracing::warn!(run, error = format!("{error:#}"), "run outbox item will retry");
        }
    }
}

fn drain_run(hub: &Hub, root: &Path, run: &str, meta_path: &Path, live: &mut Live) -> Result<()> {
    let Some(meta) = Meta::read(&std::fs::read(meta_path).context("reading the run's meta")?) else {
        tracing::warn!(run, "run outbox refused: its run file names something this host does not know");
        std::fs::rename(meta_path, root.join(format!("{run}.json.refused")))?;
        return Ok(());
    };
    let dir = root.join(run);
    let taken = root.join(TAKEN).join(run);
    let in_box = std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir());
    if in_box {
        take(&dir, &taken)?;
    }
    let chat = crate::calls::chat_of(hub, &meta.agent, meta.person.as_deref());
    if let Ok(items) = std::fs::read_dir(&taken) {
        let mut stems: Vec<String> = items
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(str::to_owned))
            .filter(|s| valid(s))
            .collect();
        stems.sort_by_key(|s| s.parse::<u128>().unwrap_or(u128::MAX));
        for stem in stems {
            post(hub, chat.as_deref(), &meta, run, &taken, &stem, live)?;
        }
        let _ = std::fs::remove_dir(&taken);
    }
    // A schedule run's box is used once; a chat's stays for the chat's next run.
    if meta.via == "schedule"
        && (!in_box || std::fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_none()))
        && std::fs::metadata(meta_path)
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().unwrap_or_default() > KEEP_EMPTY)
    {
        let _ = std::fs::remove_dir(&dir);
        std::fs::remove_file(meta_path)?;
    }
    Ok(())
}

/// Moves the box's finished items, and the files they name, out of the run's reach.
fn take(dir: &Path, taken: &Path) -> Result<()> {
    let names: Vec<String> = std::fs::read_dir(dir)?
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(str::to_owned))
        .filter(|n| n.strip_suffix(".json").is_some_and(valid))
        .collect();
    if names.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(taken)?;
    for name in names {
        let at = taken.join(&name);
        std::fs::rename(dir.join(&name), &at)?;
        for f in read_item(&at).map(|i| i.files).unwrap_or_default() {
            if is_data(&f.file) {
                let _ = std::fs::rename(dir.join(&f.file), taken.join(&f.file));
            }
        }
    }
    Ok(())
}

/// A plain file of its own: not a link, not a second name of another file.
fn regular(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| {
        #[cfg(unix)]
        let single = std::os::unix::fs::MetadataExt::nlink(&m) == 1;
        #[cfg(not(unix))]
        let single = true;
        m.file_type().is_file() && single
    })
}

fn read_item(path: &Path) -> Option<Item> {
    let size = std::fs::symlink_metadata(path).ok()?.len();
    if !regular(path) || size > MAX_ITEM {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn post(
    hub: &Hub,
    chat: Option<&str>,
    meta: &Meta,
    run: &str,
    taken: &Path,
    stem: &str,
    live: &mut Live,
) -> Result<()> {
    let at = taken.join(format!("{stem}.json"));
    let item = read_item(&at);
    let id = format!("outbox-{run}-{stem}");
    if let Some(item) = &item
        && hub.store.entry(&id).is_none()
    {
        if let Some(dest) = meta.dest() {
            let mut draft = None;
            let sent = deliver::deliver(hub, &dest, &id, |chat| {
                draft = compose(hub, &chat.id, meta, run, taken, item, live);
                Ok(draft.as_ref().map(|d| deliver::Post {
                    lane: d.lane.clone(),
                    kind: EntryKind::Agent,
                    data: d.data.clone(),
                    alert: AlertKind::Done,
                }))
            })?;
            if let (deliver::Sent::Added { chat, entry, .. }, Some(draft)) = (sent, draft) {
                landed(hub, &chat, meta, &id, draft, &entry, true)?;
            }
        } else if let Some(chat) = chat {
            if let Some(draft) = compose(hub, chat, meta, run, taken, item, live) {
                let (entry, added) = hub.add_entry_once(&id, &draft.lane, EntryKind::Agent, &draft.data)?;
                landed(hub, chat, meta, &id, draft, &entry, added)?;
            }
        } else {
            tracing::info!(
                run,
                agent = meta.agent,
                "run outbox item dropped: the person has no app chat with the agent"
            );
        }
    }
    for f in item.iter().flat_map(|i| &i.files) {
        if is_data(&f.file) {
            let _ = std::fs::remove_file(taken.join(&f.file));
        }
    }
    std::fs::remove_file(&at)?;
    Ok(())
}

/// An item as the entry it will be in one chat.
struct Draft {
    lane: Lane,
    data: Value,
    /// Copied into the chat's files, and kept only once the entry is in.
    snapshots: Vec<files::Snapshot>,
    text: String,
    schedule: Option<ScheduleDraft>,
}

/// What a Schedule card changes besides its own entry.
struct ScheduleDraft {
    key: String,
    prior: Option<crate::store::Entry>,
    removed: bool,
}

/// `None`: the item has nothing to show.
fn compose(hub: &Hub, chat: &str, meta: &Meta, run: &str, taken: &Path, item: &Item, live: &mut Live) -> Option<Draft> {
    if let Some(op) = &item.schedule {
        return schedule_card(hub, chat, meta, op, &item.sender, live);
    }
    let root = files::root(chat);
    let mut snapshots = Vec::new();
    for f in item.files.iter().take(MAX_FILES) {
        let ok = valid(&f.file) && regular(&taken.join(&f.file));
        let shot = files::name(&f.name)
            .and_then(|name| ok.then_some(name).context("not a plain file"))
            .and_then(|name| files::snapshot(&root, taken, &f.file, Some(&name), None, &AtomicBool::new(false)));
        match shot {
            Ok(s) => snapshots.push(s),
            Err(error) => tracing::warn!(run, file = f.name, error = format!("{error:#}"), "outbox file skipped"),
        }
    }
    let caption = item.caption.as_deref().or(item.text.as_deref()).unwrap_or_default().trim().to_owned();
    let text = if caption.is_empty() {
        snapshots.iter().map(|s| format!("{} ({} bytes)", s.meta.name, s.meta.size)).collect::<Vec<_>>().join(", ")
    } else {
        caption
    };
    if text.is_empty() {
        return None;
    }
    let mut data = json!({
        "text": text,
        "final": true,
        "outbox": outbox(meta, &item.sender),
    });
    if let Some(f) = &meta.follow_up {
        data["followUp"] = json!({"id": f.id, "job": f.job, "quote": f.quote});
    }
    if !snapshots.is_empty() {
        data["files"] = Value::from(snapshots.iter().map(|s| json!(s.meta)).collect::<Vec<_>>());
    } else if meta.via == "schedule"
        && meta.follow_up.is_none()
        && let Some(job) = &meta.job
        && let Some(mut card) = rich_card::news::card(&text, &meta.agent, job, meta.cron.as_deref())
    {
        card["snapshot"]["name"] = json!(rich_card::job_name_for(meta.person.as_deref(), job));
        data["richCard"] = card;
    }
    Some(Draft { lane: lane_of(hub, chat, meta), data, snapshots, text, schedule: None })
}

/// What follows the entry: its files are kept, and, when it is new, whatever hangs off a new message.
fn landed(
    hub: &Hub,
    chat: &str,
    meta: &Meta,
    id: &str,
    mut draft: Draft,
    entry: &crate::store::Entry,
    added: bool,
) -> Result<()> {
    draft.snapshots.iter_mut().for_each(files::Snapshot::commit);
    if let Some(card) = draft.schedule {
        // Its words in their chat on Telegram, Discord or Slack too, unless they turned that off; the card stays either way.
        if added && schedule_messages(&hub.store, meta.person.as_deref()) {
            crate::channels::tell(meta.person.clone(), meta.agent.clone(), draft.text);
        }
        if let Some(mut prior) = card.prior {
            prior.data["richCard"]["snapshot"]["folded"] = json!(if card.removed { "removed" } else { "changed" });
            hub.set_entry(&prior.id, &prior.data);
        }
        return hub.store.kv_set(&card.key, id);
    }
    // Told every time, not only when added: a restart between the entry and the mark must still leave the row its reply.
    if let Some(f) = &meta.follow_up {
        crate::followups::sweep::mark_fired(&hub.store, &f.id, Some((chat, &entry.id)), crate::store::now_ms());
    }
    if added {
        if meta.via == "schedule" {
            let thread = draft.lane.thread.as_deref();
            crate::feed::point_detached_in(hub, chat, thread, &meta.agent, entry.created_at, &entry.id);
        }
        feed_posts(hub, chat, meta, entry, id, &draft.text, &draft.data, &draft.snapshots);
    }
    Ok(())
}

/// The Feed's side of an item that just landed: a scheduled run's text is its job's card, and each html file is a page.
#[allow(clippy::too_many_arguments, reason = "one fact, as the entry and the item have it")]
fn feed_posts(
    hub: &Hub,
    chat: &str,
    meta: &Meta,
    entry: &crate::store::Entry,
    id: &str,
    text: &str,
    data: &Value,
    snapshots: &[files::Snapshot],
) {
    let person = meta.person.as_deref();
    let mut shared: Vec<_> = snapshots.iter().map(|s| &s.meta).collect();
    if meta.via == "schedule"
        && let Some(job) = &meta.job
    {
        let mut news_lead = None;
        let (file, kind) = match snapshots.first().map(|s| crate::feed::host::routine_file(&s.meta)) {
            Some((attachment, kind)) => {
                // An html file is the routine's own page card: it gets no second one.
                if kind == "page" {
                    shared.remove(0);
                }
                (Some(attachment), kind)
            }
            None if data["richCard"]["type"] == "news" => {
                let (stack, lead) = crate::feed::host::news_feed(&data["richCard"]);
                news_lead = Some(lead).filter(|l| !l.is_empty());
                (stack, "news")
            }
            None if data.get("richCard").is_some() => (None, "news"),
            None => (None, "plain"),
        };
        crate::feed::host::run_post(
            hub,
            crate::feed::host::RunFact {
                chat,
                person,
                agent: Some(&meta.agent),
                entry: Some(&entry.id),
                key: format!("job:{job}"),
                name: &rich_card::job_name(job),
                text: news_lead.as_deref().unwrap_or(text),
                ok: true,
                attachment: file,
                kind: Some(kind),
                fact_at: entry.created_at,
                fact_id: id.to_owned(),
            },
        );
    }
    crate::feed::host::page_posts(hub, chat, person, Some(&meta.agent), &entry.id, &shared);
}

/// Where an item lands: the thread the starter named when it is a thread of this very chat, else the chat's main lane.
fn lane_of(hub: &Hub, chat: &str, meta: &Meta) -> Lane {
    match meta.thread.as_deref() {
        Some(root) if hub.store.entry(root).is_some_and(|e| e.bot_id == chat) => Lane::in_thread(chat, root),
        _ => Lane::main(chat),
    }
}

fn outbox(meta: &Meta, sender: &str) -> Value {
    json!({"agent": meta.agent, "person": meta.person, "via": meta.via, "job": meta.job, "as": sender})
}

/// A run changed one of the agent's jobs: its Schedule card, when the live jobs show that change for the run's
/// person, and the job's previous card in this chat folds to a line.
fn schedule_card(
    hub: &Hub,
    chat: &str,
    meta: &Meta,
    op: &rich_card::Op,
    sender: &str,
    live: &mut Live,
) -> Option<Draft> {
    let Some(jobs) = live.jobs(&meta.agent) else {
        tracing::warn!(agent = meta.agent, job = op.id, "schedule card dropped: the agent's jobs couldn't be read");
        return None;
    };
    let key = format!("richcard.schedule.{chat}.{}.{}", meta.agent, op.id);
    let prior = hub.store.kv_get(&key).and_then(|p| hub.store.entry(&p));
    let now = chrono::Local::now().fixed_offset();
    let snapshot = prior.as_ref().map(|p| &p.data["richCard"]["snapshot"]);
    let Some(mut data) = rich_card::schedule(&meta.agent, meta.person.as_deref(), op, jobs, snapshot, now) else {
        tracing::info!(agent = meta.agent, job = op.id, op = op.op, "schedule card dropped: the jobs don't show it");
        return None;
    };
    data["outbox"] = outbox(meta, sender);
    let text = data["text"].as_str().unwrap_or_default().to_owned();
    let schedule = Some(ScheduleDraft { key, prior, removed: op.op == "removed" });
    Some(Draft { lane: Lane::main(chat), data, snapshots: Vec::new(), text, schedule })
}

fn schedule_messages_key(person: Option<&str>) -> String {
    format!("schedule_messages.{}", person.unwrap_or("-"))
}

/// Whether `person`'s (`None` is the owner) Schedule cards are also said in their chat-channel thread with the agent:
/// on unless they turned it off.
pub fn schedule_messages(store: &crate::store::Store, person: Option<&str>) -> bool {
    store.kv_get(&schedule_messages_key(person)).as_deref() != Some("off")
}

pub fn set_schedule_messages(store: &crate::store::Store, person: Option<&str>, on: bool) -> Result<()> {
    let key = schedule_messages_key(person);
    if on { store.kv_delete(&key) } else { store.kv_set(&key, "off") }
}

// Unix-only until W22b/W23: the fixture is a scripted core on a Unix socket (std::os::unix, libc); Windows core pipes are W5b, guests W23.
#[cfg(test)]
#[cfg(unix)]
mod tests;

#[cfg(test)]
#[cfg(unix)]
mod person_tests;

#[cfg(test)]
#[cfg(unix)]
mod person_rig_tests;
