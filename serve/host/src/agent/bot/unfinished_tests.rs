//! A message the engine had started on when the host stopped (`sendrec`, step `received`): the resume answers it, or the
//! message says it did not finish and can be sent again. Never sent again by itself.

use super::{Rig, entry_of};
use crate::api::devices::Caller;
use crate::hub::Hub;
use crate::store::{EntryKind, Lane, Store, now_ms};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

const TEXT: &str = "please do the thing";
const UNFINISHED_TEXT: &str = "The agent may have started on this but didn't finish";

/// Whose chat the message is in, and where.
#[derive(Clone, Copy, Debug)]
struct At {
    guest: bool,
    thread: bool,
}

const EVERYWHERE: [At; 4] = [
    At { guest: false, thread: false },
    At { guest: false, thread: true },
    At { guest: true, thread: false },
    At { guest: true, thread: true },
];

/// Why the resume cannot answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    NoSession,
    SessionGone,
    OtherSession,
    Stale,
    Silent,
    Fails,
}

struct Cut {
    rig: Rig,
    id: String,
    lane: Lane,
    at: At,
}

impl Cut {
    /// What a host that died after the engine's first sign left: the message `sent`, a `received` record naming
    /// `session`, the running mark from `started`, and `stored` as the place's saved session.
    fn new(at: At, session: &str, stored: Option<&str>, started: i64) -> Self {
        let rig = Rig::new();
        if at.guest {
            let mut cfg = rig.store().bot("a").unwrap().unwrap().config;
            cfg.person = Some("ann".into());
            rig.store().save_bot(&cfg).unwrap();
        }
        let store = rig.store();
        let root = at.thread.then(|| {
            let data = json!({"text": "a task", "status": "sent", "attachments": []});
            store.insert_entry(&Lane::main("a"), EntryKind::User, 1, &data).unwrap().id
        });
        let lane = root.as_ref().map_or_else(|| Lane::main("a"), |r| Lane::in_thread("a", r));
        let data = json!({"text": TEXT, "status": "sent", "attachments": []});
        let id = store.insert_entry(&lane, EntryKind::User, 2, &data).unwrap().id;
        let record = json!({"step": "received", "chat": "a", "thread": root, "turn": 2, "session": session,
            "pid": null, "entries": [id], "at": now_ms()});
        store.kv_set("sendrec.turn.a", &record.to_string()).unwrap();
        let mark = root.as_ref().map_or_else(|| started.to_string(), |r| format!("{started}\t{r}"));
        store.kv_set("turn.inflight.a", &mark).unwrap();
        if let Some(sid) = stored {
            // A guest's run continues only a session every run of which was isolated (`kith_kernel::launch::isolated`); the
            // stand-in kernel's machine folder is beside the agent's.
            if at.guest {
                let marks = rig.dir.join("machine/isolated-sessions");
                std::fs::create_dir_all(&marks).unwrap();
                std::fs::write(marks.join(sid), "").unwrap();
            }
            match &root {
                Some(r) => {
                    store.kv_set(&crate::store::lane_key("session", "a", &Lane::in_thread("a", r)), sid).unwrap();
                }
                None => store.set_session("a", Some(sid)).unwrap(),
            }
        }
        Self { rig, id, lane, at }
    }

    /// A cut-off turn whose resume runs: its own session, saved and recent.
    fn resumable(at: At) -> Self {
        Self::new(at, "session", Some("session"), now_ms())
    }

    fn why(at: At, why: Why) -> Self {
        let cut = match why {
            Why::NoSession => Self::new(at, "session", None, now_ms()),
            Why::OtherSession => Self::new(at, "backup-session", Some("session"), now_ms()),
            Why::Stale => Self::new(at, "session", Some("session"), now_ms() - 2 * 60 * 60 * 1000),
            Why::SessionGone | Why::Silent | Why::Fails => Self::resumable(at),
        };
        match why {
            Why::SessionGone => cut.mark_file("no-load"),
            Why::Silent => cut.mark_file("resume-silent"),
            Why::Fails => cut.mark_file("resume-fail"),
            _ => {}
        }
        cut
    }

    fn mark_file(&self, name: &str) {
        std::fs::write(self.rig.dir.join("a").join(name), "").unwrap();
    }

    fn unmark_file(&self, name: &str) {
        let _ = std::fs::remove_file(self.rig.dir.join("a").join(name));
    }

    async fn restart(&mut self) -> Arc<Hub> {
        if let Some(hub) = self.rig.hub.take() {
            hub.shutdown().await;
            self.rig.store = Some(Store::open(&self.rig.dir.join("test.db")).unwrap());
        }
        self.rig.start()
    }

    fn hub(&self) -> Arc<Hub> {
        self.rig.hub.clone().unwrap()
    }

    fn entry(&self) -> Value {
        entry_of(&self.hub(), &self.id)
    }

    fn record(&self) -> Option<String> {
        self.hub().store.kv_get("sendrec.turn.a")
    }

    /// Prompts that carry the person's words.
    fn sent_again(&self) -> usize {
        self.rig.prompts().iter().filter(|p| p.contains(TEXT)).count()
    }

    fn notices(&self) -> Vec<String> {
        self.hub()
            .store
            .entries_since(0, 100)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "notice")
            .filter_map(|e| e.data["text"].as_str().map(str::to_owned))
            .collect()
    }

    fn assert_marked(&self, case: &str) {
        let e = self.entry();
        assert_eq!(e["status"], "failed", "{case}: {e}");
        assert_eq!(e["send"], json!({"state": "unfinished", "text": UNFINISHED_TEXT, "group": self.id}), "{case}");
        assert_eq!(self.record(), None, "{case}: the live record became the held one");
        assert!(self.hub().store.kv_get(&format!("sendrec.held.{}", self.id)).is_some(), "{case}");
        let told = self.notices();
        assert!(
            !told.iter().any(|t| t.starts_with("Kith restarted before")),
            "{case}: the mark alone tells it: {told:?}"
        );
    }

    async fn marked(&self, case: &str) {
        self.rig.until(case, || self.entry()["status"] == "failed" && self.record().is_none()).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        self.assert_marked(case);
    }

    /// The turn is over and nothing is left of it: no mark, no record.
    async fn answered(&self, case: &str) {
        self.rig.until(case, || self.record().is_none()).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        self.assert_unmarked(case);
    }

    fn assert_unmarked(&self, case: &str) {
        let e = self.entry();
        assert_eq!((e["status"].as_str(), e["send"].is_null()), (Some("sent"), true), "{case}: {e}");
        assert_eq!(self.record(), None, "{case}");
        assert!(self.hub().store.kv_get(&format!("sendrec.held.{}", self.id)).is_none(), "{case}");
    }

    /// Two devices tap Retry: one new turn with the message's words.
    async fn retry_once(&self, case: &str) {
        for marker in ["no-load", "resume-silent", "resume-fail"] {
            self.unmark_file(marker);
        }
        let hub = self.hub();
        let person = self.at.guest.then_some("ann");
        let (one, two) = tokio::join!(
            crate::agent::bot::retry_send(&hub, person, "a", &self.id),
            crate::agent::bot::retry_send(&hub, person, "a", &self.id)
        );
        one.unwrap();
        two.unwrap();
        self.rig.until(case, || self.sent_again() == 1).await;
        self.rig.until(case, || self.record().is_none()).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(self.sent_again(), 1, "{case}: sent once");
        assert!(self.entry()["send"].is_null(), "{case}: {}", self.entry());
    }
}

/// The message says it did not finish, after any number of restarts, and only a retry sends it again.
async fn cannot_answer(why: Why) {
    for at in EVERYWHERE {
        let case = format!("{why:?}, {at:?}");
        let mut cut = Cut::why(at, why);
        cut.restart().await;
        cut.marked(&case).await;
        if why == Why::Fails {
            // The owner reads the error, a guest that the agent couldn't finish.
            let said = if at.guest { "couldn't finish" } else { "fixture failure" };
            cut.rig.until(&case, || cut.notices().iter().any(|t| t.contains(said))).await;
        }
        let prompted = cut.rig.prompts().len();
        assert_eq!(prompted, usize::from(matches!(why, Why::Silent | Why::Fails)), "{case}: {:?}", cut.rig.prompts());
        for _ in 0..2 {
            cut.restart().await;
            tokio::time::sleep(Duration::from_millis(600)).await;
            cut.assert_marked(&case);
            assert_eq!(cut.rig.prompts().len(), prompted, "{case}: nothing prompted again by itself");
        }
        cut.retry_once(&case).await;
        cut.rig.shutdown().await;
    }
}

#[tokio::test]
async fn a_cut_off_message_with_no_saved_session_says_it_did_not_finish() {
    cannot_answer(Why::NoSession).await;
}

#[tokio::test]
async fn a_cut_off_message_whose_session_is_gone_says_it_did_not_finish() {
    cannot_answer(Why::SessionGone).await;
}

#[tokio::test]
async fn a_cut_off_message_of_another_session_is_not_resumed_on_this_one() {
    cannot_answer(Why::OtherSession).await;
}

#[tokio::test]
async fn a_message_cut_off_too_long_ago_to_resume_says_it_did_not_finish() {
    cannot_answer(Why::Stale).await;
}

#[tokio::test]
async fn a_resume_that_ends_with_nothing_said_marks_the_message() {
    cannot_answer(Why::Silent).await;
}

#[tokio::test]
async fn a_resume_that_fails_marks_the_message_and_keeps_its_cause() {
    cannot_answer(Why::Fails).await;
}

#[tokio::test]
async fn a_resume_that_answers_leaves_no_mark_and_no_record() {
    for at in EVERYWHERE {
        let case = format!("{at:?}");
        let mut cut = Cut::resumable(at);
        cut.restart().await;
        cut.answered(&case).await;
        assert_eq!(cut.rig.prompts().len(), 1, "{case}: one resume");
        cut.restart().await;
        tokio::time::sleep(Duration::from_millis(600)).await;
        cut.assert_unmarked(&case);
        cut.rig.shutdown().await;
    }
}

#[tokio::test]
async fn an_answer_that_was_final_when_the_host_died_is_never_marked() {
    for at in EVERYWHERE {
        for stale in [false, true] {
            // The message's own turn, and the turn of a resume that answered just before the host died.
            for turn in [2, 3] {
                let case = format!("{at:?}, stale: {stale}, turn {turn}");
                let started = if stale { now_ms() - 2 * 60 * 60 * 1000 } else { now_ms() };
                let mut cut = Cut::new(at, "session", Some("session"), started);
                let mut record: Value =
                    serde_json::from_str(&cut.rig.store().kv_get("sendrec.turn.a").unwrap()).unwrap();
                if turn == 3 {
                    record["resume_turn"] = 3.into();
                    cut.rig.store().kv_set("sendrec.turn.a", &record.to_string()).unwrap();
                }
                let data = json!({"text": "done", "final": true, "author": "a"});
                cut.rig.store().insert_entry(&cut.lane, EntryKind::Agent, turn, &data).unwrap();
                for _ in 0..3 {
                    cut.restart().await;
                    tokio::time::sleep(Duration::from_millis(600)).await;
                    let e = cut.entry();
                    assert!(e["send"].is_null() && e["status"] == "sent", "{case}: {e}");
                }
                cut.rig.shutdown().await;
            }
        }
    }
}

/// Words that were still streaming are no answer.
#[tokio::test]
async fn a_partial_answer_does_not_count() {
    let at = At { guest: false, thread: false };
    let mut cut = Cut::why(at, Why::Stale);
    cut.rig.store().insert_entry(&cut.lane, EntryKind::Agent, 2, &json!({"text": "I will", "final": false})).unwrap();
    cut.restart().await;
    cut.marked("partial").await;
    cut.rig.shutdown().await;
}

#[tokio::test]
async fn a_stop_during_the_resume_is_the_persons_ending_and_leaves_no_mark() {
    for at in EVERYWHERE {
        let case = format!("{at:?}");
        let mut cut = Cut::resumable(at);
        cut.mark_file("resume-block");
        cut.restart().await;
        cut.rig.until(&case, || cut.rig.prompts().len() == 1).await;
        let mut stop = json!({"botId": "a"});
        if let Some(root) = &cut.lane.thread {
            stop["threadId"] = json!(root);
        }
        crate::api::dispatch(&cut.hub(), &Caller::Local, "stop", stop).await.unwrap();
        cut.answered(&case).await;
        cut.restart().await;
        tokio::time::sleep(Duration::from_millis(600)).await;
        cut.assert_unmarked(&case);
        cut.rig.shutdown().await;
    }
}

/// The host goes again while the resume runs: it resumes again, and the message is marked at most once.
#[tokio::test]
async fn a_restart_during_the_resume_resumes_again() {
    for silent in [false, true] {
        let at = At { guest: false, thread: false };
        let case = format!("silent: {silent}");
        let mut cut = Cut::resumable(at);
        cut.mark_file("resume-block");
        cut.restart().await;
        cut.rig.until(&case, || cut.rig.prompts().len() == 1).await;
        let e = cut.entry();
        assert!(e["send"].is_null() && cut.record().is_some(), "{case}: still being answered: {e}");
        cut.hub().shutdown().await;
        cut.unmark_file("resume-block");
        if silent {
            cut.mark_file("resume-silent");
        }
        cut.restart().await;
        if silent {
            cut.marked(&case).await;
        } else {
            cut.answered(&case).await;
        }
        assert_eq!(cut.rig.prompts().len(), 2, "{case}");
        assert_eq!(cut.sent_again(), 0, "{case}");
        cut.rig.shutdown().await;
    }
}
