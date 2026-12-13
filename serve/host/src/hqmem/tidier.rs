//! Tidying in the host: when a bot's run starts, what it reads, and running its model on the bot's own harness.
//! What a run may change is the crate's decision (`kith_mem::tidy`).

use super::tidy::bot;
use crate::LockExt;
use crate::chat::naming;
use crate::hub::Hub;
use crate::store::{BotConfig, BotGuest, Entry, EntryKind, Store};
use anyhow::Result;
use kith_mem::tidy::Message;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::Instant;

/// Quiet time after the last turn before a run. A test host shortens it with `KITH_SERVE_TIDY_IDLE_MS`.
fn quiet_time() -> Duration {
    static IDLE: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
    *IDLE.get_or_init(|| {
        std::env::var("KITH_SERVE_TIDY_IDLE_MS")
            .ok()
            .and_then(|ms| ms.parse().ok())
            .map_or(Duration::from_secs(5 * 60), Duration::from_millis)
    })
}
/// User messages that start a run without waiting, and the most one run reads.
const BATCH: usize = 8;
/// Entries (the user's messages and final replies) one run looks at.
const READ_LIMIT: i64 = 40;
const MESSAGE_CHARS: usize = 4_000;
/// Usage of the bot's plan above which runs wait, so tidying never spends the user's last headroom.
const HEADROOM_PERCENT: f64 = 75.0;
/// How often an idle bot checks whether its daily time review is due.
const REVIEW_CHECK: Duration = Duration::from_secs(60 * 60);

pub enum TidyEvent {
    /// A turn the user started has finished. Its words fed the automatic naming, which is gone; it only counts now.
    #[allow(dead_code)]
    Turn(naming::Turn),
    /// Run soon: a new session started or the context was compacted.
    Flush,
}

enum Ran {
    /// Read up to here; more may wait.
    Done { more: bool },
    /// Try again later without counting a failure: usage is high, or memory changed during the run.
    Later,
}

fn bookmark_key(bot: &str) -> String {
    format!("memory.tidy.{bot}")
}

fn reviewed_key(bot: &str) -> String {
    format!("memory.tidy.reviewed.{bot}")
}

// Keys written before the rename live under `memory.dream.`; they are read when the new key isn't there yet, and
// the next write moves them to the new one.
fn kv_get_or_old(store: &Store, key: &str) -> Option<String> {
    store.kv_get(key).or_else(|| store.kv_get(&key.replacen("memory.tidy.", "memory.dream.", 1)))
}

/// Tidying starts reading after `seq`.
fn set_bookmark(store: &Store, bot: &str, seq: i64) -> Result<()> {
    store.kv_set(&bookmark_key(bot), &seq.to_string())
}

fn bookmark(store: &Store, bot: &str) -> i64 {
    kv_get_or_old(store, &bookmark_key(bot)).and_then(|v| v.parse().ok()).unwrap_or(0)
}

/// Starts the bot's tidier. It runs once the bot has been quiet for [`quiet_time`] after the user's turns, or right
/// away when [`BATCH`] of them are waiting, and once a day for the time review. It stops when the bot actor drops
/// the sender; what it hasn't read waits for the next one.
pub fn spawn_tidier(hub: Arc<Hub>, bot_id: String) -> mpsc::UnboundedSender<TidyEvent> {
    let (tx, mut rx) = mpsc::unbounded_channel::<TidyEvent>();
    // Only an hq agent's memory is tidied by the host: a host-native row (C5) or a room has none, so events sent to
    // it are dropped.
    if !hub.store.bot(&bot_id).ok().flatten().is_some_and(|b| b.config.is_hq()) {
        return tx;
    }
    if kv_get_or_old(&hub.store, &bookmark_key(&bot_id)).is_none() {
        // An hq bot's months of earlier chat were never tidied over: the first run starts from now, not from them.
        if let Err(e) = set_bookmark(&hub.store, &bot_id, hub.store.last_seq(&bot_id)) {
            tracing::warn!(bot = %bot_id, error = format!("{e:#}"), "couldn't start the tidy-up bookmark");
        }
    }
    tokio::spawn(async move {
        let mut waiting = waiting(&hub.store, &bot_id);
        let idle = tokio::time::sleep(quiet_time());
        tokio::pin!(idle);
        let mut failures = 0u32;
        let mut last_error: Option<String> = None;
        let mut retry_at: Option<Instant> = None;
        let quiet_until = |retry_at: Option<Instant>| {
            let after = Instant::now() + quiet_time();
            retry_at.map_or(after, |at| at.max(after))
        };
        loop {
            let due = waiting > 0 || review_due_blocking(&hub, &bot_id).await;
            let run = tokio::select! {
                event = rx.recv() => match event {
                    None => break,
                    Some(TidyEvent::Turn(_)) => {
                        waiting += 1;
                        idle.as_mut().reset(quiet_until(retry_at));
                        waiting >= BATCH && retry_at.is_none()
                    }
                    Some(TidyEvent::Flush) => {
                        idle.as_mut().reset(retry_at.unwrap_or_else(Instant::now));
                        false
                    }
                },
                () = &mut idle, if due => true,
                () = tokio::time::sleep(REVIEW_CHECK), if !due => false,
            };
            if !run {
                continue;
            }
            let next = match self::run(&hub, &bot_id).await {
                Ok(Ran::Done { more }) => {
                    failures = 0;
                    last_error = None;
                    retry_at = None;
                    waiting = if more { waiting.max(1) } else { self::waiting(&hub.store, &bot_id) };
                    if more { Instant::now() } else { quiet_until(None) }
                }
                Ok(Ran::Later) => quiet_until(retry_at),
                Err(e) => {
                    failures += 1;
                    let wait = quiet_time() * 2u32.pow(failures.min(5));
                    retry_at = Some(Instant::now() + wait);
                    let error = format!("{e:#}");
                    let retry_min = wait.as_secs() / 60;
                    if tell_failure(failures, last_error.as_deref(), &error) {
                        tracing::warn!(bot = %bot_id, failures, retry_min, error, "tidying failed; it retries later");
                    } else {
                        tracing::debug!(bot = %bot_id, failures, retry_min, error, "tidying failed again; it retries later");
                    }
                    last_error = Some(error);
                    quiet_until(retry_at)
                }
            };
            idle.as_mut().reset(next);
        }
    });
    tx
}

/// Whether a failed run is told at WARN: the first of a streak, a failure that differs from the one before it, and then
/// each time the count doubles (the retries stretch to hours, so that is a few lines a day, not one per retry). The
/// others are DEBUG lines.
fn tell_failure(failures: u32, last: Option<&str>, error: &str) -> bool {
    last != Some(error) || failures.is_power_of_two()
}

/// The bot guest an agent chat belongs to (the chat's person is the bot's), if it is one.
fn guest_of_chat(store: &Store, chat: &str) -> Option<BotGuest> {
    let person = store.bot(chat).ok().flatten()?.config.person?;
    store.bot_guest_of_person(&person)
}

/// The user's messages since the bookmark (in an outside bot's chat, the bot's).
fn waiting(store: &Store, bot: &str) -> usize {
    let after = bookmark(store, bot);
    let entries = match guest_of_chat(store, bot) {
        Some(guest) => store.bot_thread_since(bot, &guest.bot_id, after, READ_LIMIT),
        None => store.owner_conversation_since(bot, after, READ_LIMIT),
    };
    entries.map_or(0, |entries| entries.iter().filter(|e| e.kind == EntryKind::User.as_str()).count())
}

/// One review check on a blocking thread at a time, for any bot: the check reads the agent's folder, and when that disk
/// hangs every tick of every bot would otherwise park another blocking thread on it for good (25 of them in the
/// 2026-11-21 freeze). The bots whose tick finds it taken wait their turn as tasks (no thread) and are not skipped: a
/// skip would read as "not due", and bots that start together would keep colliding for an hour each time.
static REVIEW_CHECK_OUT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

/// [`review_due`] off the async workers: an hq agent's answer reads files.
async fn review_due_blocking(hub: &Arc<Hub>, bot: &str) -> bool {
    let (hub, bot) = (hub.clone(), bot.to_owned());
    one_check(&REVIEW_CHECK_OUT, move || review_due(&hub.store, &bot)).await
}

/// Runs `check` on a blocking thread once `slot` is free; until then the caller waits without holding a thread. The slot is
/// given back when the check ends (even by a panic, or when the caller stopped waiting), never before.
async fn one_check(slot: &'static tokio::sync::Semaphore, check: impl FnOnce() -> bool + Send + 'static) -> bool {
    let Ok(permit) = slot.acquire().await else { return false };
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        check()
    })
    .await
    .unwrap_or(false)
}

/// Once a day, when the bot's memory holds a dated entry it may rewrite (the time review).
fn review_due(store: &Store, bot: &str) -> bool {
    if kv_get_or_old(store, &reviewed_key(bot)).as_deref() == Some(today().as_str()) {
        return false;
    }
    store
        .bot(bot)
        .ok()
        .flatten()
        .and_then(|b| b.config.hq_agent)
        .is_some_and(|agent| super::hq_tidy::review_due(&agent))
}

/// Whether a memory names a date the time review may have to turn into the past: a year, a month or day in
/// Chinese, or an English month next to a number. Other numbers (prices, counts) don't count.
pub(super) fn dated(text: &str) -> bool {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let chars: Vec<char> = text.chars().collect();
    let year =
        chars.windows(4).any(|w| matches!(w[..2], ['1', '9'] | ['2', '0']) && w[2..].iter().all(char::is_ascii_digit));
    let cjk = chars.windows(2).any(|w| w[0].is_ascii_digit() && "年月日號号".contains(w[1]));
    let lower = text.to_lowercase();
    let english = MONTHS.iter().any(|m| lower.contains(m)) && chars.iter().any(char::is_ascii_digit);
    year || cjk || english
}

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

async fn run(hub: &Arc<Hub>, bot_id: &str) -> Result<Ran> {
    let Some(cfg) = hub.store.bot(bot_id)?.filter(|b| !b.deleted).map(|b| b.config) else {
        return Ok(Ran::Done { more: false });
    };
    if near_limit(hub, &cfg) {
        return Ok(Ran::Later);
    }
    let after = bookmark(&hub.store, bot_id);
    if let Some(person) = &cfg.person {
        // An outside bot's chat with this agent is tidied into the agent's record of that bot, and only there.
        if let Some(guest) = hub.store.bot_guest_of_person(person).filter(|g| g.state.live()) {
            return run_bot_thread(hub, &cfg, &guest, after).await;
        }
        // An invited person's chat isn't the owner's: nothing in it feeds the owner's memory. Skip past it.
        set_bookmark(&hub.store, bot_id, hub.store.last_seq(bot_id))?;
        return Ok(Ran::Done { more: false });
    }
    let entries = hub.store.owner_conversation_since(bot_id, after, READ_LIMIT)?;
    let read = within_batch(&entries);
    let more = read.len() < entries.len() || i64::try_from(entries.len()).is_ok_and(|n| n == READ_LIMIT);
    let last_seq = read.last().map_or(after, |e| e.seq);
    let messages: Vec<Message> = read.iter().filter_map(message).collect();
    let today = today();
    let review = review_due_blocking(hub, bot_id).await;
    let worth = messages.iter().any(|m| m.from_user && m.text.iter().any(|run| kith_mem::evidence::substantive(run)));
    if !worth && !review {
        set_bookmark(&hub.store, bot_id, last_seq)?;
        return Ok(Ran::Done { more });
    }

    if super::hq_tidy::tidy(hub, &cfg, &messages, &today).await? {
        return Ok(Ran::Later);
    }
    set_bookmark(&hub.store, bot_id, last_seq)?;
    if review {
        hub.store.kv_set(&reviewed_key(bot_id), &today)?;
    }
    Ok(Ran::Done { more })
}

/// The pass over an outside bot's threads (G8 of the bots design): what the bot said since the bookmark and the replies
/// it got become notes in the agent's folder for that bot, nothing else (`tidy::bot`).
async fn run_bot_thread(hub: &Arc<Hub>, cfg: &BotConfig, guest: &BotGuest, after: i64) -> Result<Ran> {
    let entries = hub.store.bot_thread_since(&cfg.id, &guest.bot_id, after, READ_LIMIT)?;
    let read = within_batch(&entries);
    let more = read.len() < entries.len() || i64::try_from(entries.len()).is_ok_and(|n| n == READ_LIMIT);
    let last_seq = read.last().map_or(after, |e| e.seq);
    let said = bot::read_thread(read);
    if bot::worth(&said) && bot::tidy(hub, cfg, guest, &said, &today()).await? {
        return Ok(Ran::Later);
    }
    set_bookmark(&hub.store, &cfg.id, last_seq)?;
    Ok(Ran::Done { more })
}

/// Usage of the bot's harness above [`HEADROOM_PERCENT`] in any window.
fn near_limit(hub: &Hub, cfg: &BotConfig) -> bool {
    hub.usage
        .locked()
        .providers
        .iter()
        .filter(|p| p.id == cfg.backend)
        .flat_map(|p| &p.windows)
        .any(|w| w.percent > HEADROOM_PERCENT)
}

/// The entries up to the [`BATCH`]th user message and the replies after it.
fn within_batch(entries: &[Entry]) -> &[Entry] {
    let mut users = 0;
    for (i, e) in entries.iter().enumerate() {
        if e.kind == EntryKind::User.as_str() {
            if users == BATCH {
                return &entries[..i];
            }
            users += 1;
        }
    }
    entries
}

/// What a run sees of an entry. A user message counts only for what the user typed themselves; one the host wrote
/// in the user's place (`from: host`) isn't the user's words.
fn message(e: &Entry) -> Option<Message> {
    let clip = |text: &str| crate::agent::acp::truncate(text, MESSAGE_CHARS);
    let (from_user, text) = if e.kind == EntryKind::User.as_str() {
        if e.data["from"] == "host" {
            return None;
        }
        (true, typed(&e.data).iter().map(|run| clip(run)).collect::<Vec<_>>())
    } else {
        (false, vec![clip(e.data["text"].as_str().unwrap_or_default())])
    };
    let text: Vec<String> = text.into_iter().filter(|run| !run.trim().is_empty()).collect();
    (!text.is_empty()).then(|| Message { id: e.id.clone(), from_user, text, date: super::ymd(e.created_at) })
}

/// The runs of a user message the user typed themselves: not pasted, quoted or forwarded text.
fn typed(data: &serde_json::Value) -> Vec<String> {
    let pasted: Vec<String> =
        data["pasted"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_owned)).collect();
    kith_mem::evidence::typed(data["text"].as_str().unwrap_or_default(), &pasted)
}

#[cfg(test)]
mod tests {
    use super::{dated, message, one_check, tell_failure, waiting};
    use crate::store::Store;
    use crate::store::{EntryKind, Lane};
    use serde_json::json;

    #[test]
    fn tidying_reads_only_the_owners_turns() {
        let dir = std::env::temp_dir().join(format!("kith-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = Store::open(&dir.join("t.db")).unwrap();
        let main = Lane::main("b1");
        s.insert_entry(&main, EntryKind::User, 1, &json!({"text": "owner"})).unwrap();
        s.insert_entry(&main, EntryKind::Agent, 1, &json!({"text": "ok", "final": true})).unwrap();
        s.insert_entry(&main, EntryKind::User, 2, &json!({"text": "sam says", "person": "sam"})).unwrap();
        s.insert_entry(&main, EntryKind::Agent, 2, &json!({"text": "reply to sam", "final": true})).unwrap();
        s.insert_entry(&main, EntryKind::User, 3, &json!({"text": "guest", "sender": {"botId": "g"}})).unwrap();
        assert_eq!(waiting(&s, "b1"), 1);
        let seen: Vec<String> =
            s.owner_conversation_since("b1", 0, 50).unwrap().iter().filter_map(message).flat_map(|m| m.text).collect();
        assert_eq!(seen, ["owner", "ok"]);
    }

    fn guest(id: &str) -> crate::store::BotGuest {
        crate::store::BotGuest {
            bot_id: id.into(),
            person_id: format!("bot-{id}"),
            owner_person: None,
            name: "Rex".into(),
            provider: "grok".into(),
            agents: vec!["scout".into()],
            state: crate::store::BotState::Active,
            device_key: None,
            cloud_device: None,
            rate_per_hour: 60,
            concurrent: 2,
            turn_timeout_s: 300,
            wake_profile: None,
            created_at: 1,
            joined_at: None,
            decided_at: None,
            decided_by: None,
            last_seen_at: None,
            revoked_at: None,
            revoked_why: None,
        }
    }

    #[test]
    fn an_outside_bots_chat_waits_on_the_bots_own_words_and_a_persons_chat_on_none() {
        use super::{bot, guest_of_chat};
        let dir = std::env::temp_dir().join(format!("kith-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = Store::open(&dir.join("t.db")).unwrap();
        let chat = |id: &str, person: &str| {
            let cfg = json!({"id": id, "name": "scout", "backend": "claude", "cwd": "/", "person": person, "hqAgent": "scout"});
            s.save_bot(&serde_json::from_value(cfg).unwrap()).unwrap();
        };
        chat("c1", "bot-ab12");
        chat("c2", "sam");
        s.put_bot_guest(&guest("ab12")).unwrap();
        assert_eq!(guest_of_chat(&s, "c1").map(|g| g.bot_id), Some("ab12".to_owned()));
        assert!(guest_of_chat(&s, "c2").is_none(), "an invited person's chat is not a bot's");
        assert!(guest_of_chat(&s, "nope").is_none());

        let main = Lane::main("c1");
        let rex = json!({"botId": "ab12"});
        s.insert_entry(&main, EntryKind::User, 1, &json!({"text": "make a poster", "sender": rex})).unwrap();
        s.insert_entry(&main, EntryKind::Agent, 1, &json!({"text": "on it", "final": true})).unwrap();
        s.insert_entry(&main, EntryKind::User, 2, &json!({"text": "and a flyer", "sender": rex})).unwrap();
        s.insert_entry(&main, EntryKind::User, 3, &json!({"text": "the owner types in the thread"})).unwrap();
        assert_eq!(waiting(&s, "c1"), 2, "the bot's two asks, not the owner's line");
        // What the pass reads is the same record.
        let guest = guest_of_chat(&s, "c1").unwrap();
        let entries = s.bot_thread_since("c1", &guest.bot_id, 0, 50).unwrap();
        let said = bot::read_thread(&entries);
        assert_eq!(
            said.iter().map(|m| m.message.text[0].as_str()).collect::<Vec<_>>(),
            ["make a poster", "on it", "and a flyer"]
        );
        // A person's chat has no bot's words to wait on, whoever typed in it.
        s.insert_entry(&Lane::main("c2"), EntryKind::User, 1, &json!({"text": "hello", "person": "sam"})).unwrap();
        assert_eq!(waiting(&s, "c2"), 0);
    }

    #[test]
    fn only_dates_trigger_the_time_review() {
        assert!(dated("Going to Singapore in July 2026"));
        assert!(dated("下個月 3號 要搬家"));
        assert!(dated("Dentist on Oct 21"));
        assert!(!dated("Prompt is too long: Provided 10,389 tokens"));
        assert!(!dated("Has 2 cats"));
    }

    fn block_on<T>(f: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
    }

    #[test]
    fn with_one_review_check_blocked_another_bot_waits_its_turn_and_gets_its_answer() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, mpsc};
        static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        let ran = Arc::new(AtomicUsize::new(0));
        let (started_tx, started) = mpsc::channel::<()>();
        let (unblock, blocked) = mpsc::channel::<()>();
        let count = ran.clone();
        // Bot one's check hangs on the disk.
        let first = std::thread::spawn(move || {
            block_on(one_check(&SLOT, move || {
                count.fetch_add(1, Ordering::SeqCst);
                started_tx.send(()).unwrap();
                blocked.recv().unwrap();
                true
            }))
        });
        started.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        // Bot two's tick waits: its check does not run, and no thread is spawned for it.
        let count = ran.clone();
        let second = std::thread::spawn(move || {
            block_on(one_check(&SLOT, move || {
                count.fetch_add(1, Ordering::SeqCst);
                true
            }))
        });
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(ran.load(Ordering::SeqCst), 1, "no second check while one is out");
        assert!(!second.is_finished(), "it waits, it is not answered \"not due\"");
        unblock.send(()).unwrap();
        assert!(first.join().unwrap());
        assert!(second.join().unwrap(), "both bots get their review answer");
        assert_eq!(ran.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn two_bots_that_start_together_both_get_their_review() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        let ran = Arc::new(AtomicUsize::new(0));
        let answers = block_on(async {
            let check = |ran: Arc<AtomicUsize>| {
                one_check(&SLOT, move || {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    ran.fetch_add(1, Ordering::SeqCst);
                    true
                })
            };
            tokio::join!(check(ran.clone()), check(ran.clone()))
        });
        assert_eq!(answers, (true, true));
        assert_eq!(ran.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_repeated_failure_is_told_on_the_first_and_each_doubling_only() {
        let told: Vec<u32> = (1..=20).filter(|&n| tell_failure(n, (n > 1).then_some("same"), "same")).collect();
        assert_eq!(told, [1, 2, 4, 8, 16]);
        assert!(tell_failure(3, Some("one thing"), "another"), "a different failure is always told");
    }
}
