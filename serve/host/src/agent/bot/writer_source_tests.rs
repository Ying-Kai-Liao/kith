//! The source a turn names at `hostclaim.enqueue` (`writer_turn::source_of`), against the core's own list and then the real core.
//!
//! The scripted cores of `writer_tests.rs` answered any source, so a word only the host knew (`group`, `routine`, `off`) went
//! unseen until a person's first message in a room ("kith-core: no such turn source group"). Here every source the host can send
//! is asked of `kith_api::TURN_SOURCES`, and each kind of turn begins through the claim path on a daemon the host tests start
//! (`core_front::serve_for_test`), the room turn with the basis the core expects of it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::source_of;

/// `(what, off, routine, group, source)` for each state an actor can be in (an off turn is never in a room or a routine: `off_lane`
/// is none after both).
const KINDS: [(&str, bool, bool, bool, &str); 4] = [
    ("a message in the chat", false, false, false, "app"),
    ("a turn the agent opened by itself", true, false, false, "app"),
    ("a routine the host runs itself", false, true, false, "schedule"),
    ("a turn in a room", false, false, true, "room"),
];

#[test]
fn every_source_the_host_names_is_one_the_core_accepts() {
    for (what, off, routine, group, want) in KINDS {
        let source = source_of(off, routine, group);
        assert_eq!(source, want, "{what}");
        assert!(kith_api::TURN_SOURCES.contains(&source), "{what}: the core has no turn source {source:?}");
    }
    // Every combination, not only the ones an actor reaches today.
    for bits in 0..8u8 {
        let source = source_of(bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
        assert!(kith_api::TURN_SOURCES.contains(&source), "{bits:03b}: the core has no turn source {source:?}");
    }
}

/// The words the host used to send are not the core's: this is what the core's list is checked with (the failing case before the fix).
#[test]
fn the_words_the_host_used_before_are_not_the_cores() {
    for old in ["group", "routine", "off"] {
        assert!(!kith_api::TURN_SOURCES.contains(&old), "{old} became a core source: `source_of` may name it again");
    }
}

#[cfg(unix)]
mod real_core {
    use super::{KINDS, source_of};
    use crate::core_front::{TestDaemon, serve_for_test};
    use crate::terminal::core_writer::{
        Begin, CoreWriter, Dropped, End, Ensured, Running, Turn, WarmStub, new_turn_key,
    };
    use kith_acp::{Release, Take};
    use kith_kernel::paths::Paths;
    use serde_json::{Value, json};
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};

    /// A core with the claims stepped (the one the host tests of `wake_clock_core_tests` use), asked by a host's writer.
    struct Core {
        home: PathBuf,
        folders: Paths,
        daemon: Option<TestDaemon>,
        stubs: Vec<Child>,
    }

    impl Core {
        fn start() -> Self {
            let home = PathBuf::from("/tmp").join(format!("kws-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
            std::fs::create_dir_all(home.join(".kith")).expect("home");
            let folders = crate::kernel::folders(&home);
            // The claims step wants a start stub to exist (nothing here runs it).
            let stub = PathBuf::from("/tmp").join(format!("kws-stub-{}", std::process::id()));
            std::fs::write(&stub, "#!/bin/sh\n").expect("stub");
            std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).expect("stub mode");
            // SAFETY: every test of this file sets the same name before it starts a thread of its own.
            unsafe { std::env::set_var("KITH_STUB_BIN", &stub) };
            std::fs::create_dir_all(folders.machine.join("live/terminal")).expect("tombstone dir");
            let kernel = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../kernel");
            let said = crate::core_front::step_claims_for_test(&folders, &kernel).expect("the claims step");
            assert!(said.iter().any(|l| l.contains("switched")), "{said:?}");
            let daemon = serve_for_test(&folders);
            daemon.reconciled();
            Self { home, folders, daemon: Some(daemon), stubs: Vec::new() }
        }

        fn writer(&self) -> CoreWriter {
            CoreWriter::with_instance(self.folders.clone(), "kith-serve-host/1-a".to_owned())
        }

        /// A process the core can see alive, for a turn to be redeemed on.
        fn stub(&mut self) -> Stub {
            let child = Command::new("sleep").arg("60").stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
            let pid = child.id();
            self.stubs.push(child);
            Stub(pid)
        }

        fn turn_state(&self, conversation: &str) -> Option<String> {
            self.daemon.as_ref().expect("the daemon").turns(conversation).last().map(|t| t.1.clone())
        }
    }

    impl Drop for Core {
        fn drop(&mut self) {
            for mut child in self.stubs.drain(..) {
                let _ = child.kill();
                let _ = child.wait();
            }
            if let Some(d) = self.daemon.take() {
                d.stop();
            }
            let _ = std::fs::remove_dir_all(&self.home);
        }
    }

    /// The warm process of a begin: a real pid, and a lock that is always free.
    struct Stub(u32);

    impl WarmStub for Stub {
        fn pid(&self) -> u32 {
            self.0
        }
        fn account(&self) -> Option<String> {
            // Until the accounts are switched the claim names the account the process runs as.
            Some("main".to_owned())
        }
        fn take(&self, _key: &str, _claim: i64) -> std::io::Result<Take> {
            Ok(Take::Locked)
        }
        fn release(&self, _key: &str, _claim: i64) -> std::io::Result<Release> {
            Ok(Release::Released)
        }
        fn restart(&mut self, _account: Option<&str>) -> std::io::Result<()> {
            Ok(())
        }
        fn kill_group(&self) {}
    }

    /// The fields `Actor::room_fields` sends for a room turn that opens a chain: the core's `room()` helper in `hostclaim_tests.rs`.
    fn room_fields(room: &str, author: &str) -> Value {
        room_at(room, author, 1)
    }

    /// [`room_fields`] at join epoch `epoch`, as the 3c host sends them (`bind`).
    fn room_at(room: &str, author: &str, epoch: i64) -> Value {
        json!({"level": "room", "basis": [author], "epochs": {author: 0}, "room": room, "gen": 4, "joinEpoch": epoch,
               "author": author, "budget": 1, "bind": true})
    }

    fn turn<'a>(
        conversation: &'a str,
        source: &'a str,
        person: &'a str,
        key: &'a str,
        room: Option<&'a Value>,
    ) -> Turn<'a> {
        Turn {
            id: None,
            conversation,
            session: None,
            rebind: Some(false),
            agent: "designer",
            engine: "claude",
            source,
            person,
            cwd: "/tmp",
            revoke_seen: 0,
            deadline: None,
            key,
            room,
        }
    }

    /// Each kind of turn, with the source `source_of` names for it, is queued, claimed and redeemed by the real core: the room's with
    /// the room principal and basis the core requires of it.
    #[test]
    fn every_kind_of_turn_begins_on_the_real_core() {
        let mut core = Core::start();
        let writer = core.writer();
        let room = room_fields("fragenizer", "alan");
        for (n, (what, off, routine, group, _)) in KINDS.into_iter().enumerate() {
            let conversation = format!("sess-{n}");
            let (person, fields) = if group { ("room-fragenizer-1", Some(&room)) } else { ("", None) };
            let key = new_turn_key();
            let mut stub = core.stub();
            let t = turn(&conversation, source_of(off, routine, group), person, &key, fields);
            match writer.begin(&t, &mut stub) {
                Begin::Running(run) => assert_eq!(run.pid, stub.0, "{what}"),
                other => panic!("{what}: the turn did not begin on source {:?}: {other:?}", t.source),
            }
            assert_eq!(core.turn_state(&conversation).as_deref(), Some("running"), "{what}");
        }
    }

    /// A guest's turn runs with what the room grants and no more: the word `room` carries no access. A turn that names it without the
    /// room's basis, or a plain turn of a guest sent to the room's conversation, is refused by the core as before.
    #[test]
    fn the_source_room_grants_nothing_without_the_basis() {
        let mut core = Core::start();
        let writer = core.writer();
        let room = room_fields("fragenizer", "alan");
        let key = new_turn_key();
        let mut stub = core.stub();
        let first = turn("room-sess", source_of(false, false, true), "room-fragenizer-1", &key, Some(&room));
        assert!(matches!(writer.begin(&first, &mut stub), Begin::Running(_)));

        // The room's principal with no basis: speaks for nobody.
        let key = new_turn_key();
        let mut other = core.stub();
        let bare = turn("room-sess-2", "room", "room-fragenizer-1", &key, None);
        match writer.begin(&bare, &mut other) {
            Begin::Dropped { why: Dropped::Refused, said, .. } => assert!(said.contains("room"), "{said}"),
            got => panic!("a room turn with no basis began: {got:?}"),
        }
        assert_eq!(core.turn_state("room-sess-2"), None, "nothing was queued");

        // A guest's own turn on the room's conversation: the room conversation takes the owner's turns outside a room turn only.
        let key = new_turn_key();
        let mut third = core.stub();
        let guest = turn("room-sess", "room", "alan", &key, None);
        match writer.begin(&guest, &mut third) {
            Begin::Dropped { why: Dropped::Refused, said, .. } => assert!(said.contains("room conversation"), "{said}"),
            got => panic!("a guest's plain turn reached the room's conversation: {got:?}"),
        }
    }

    // MARK: the bind protocol (room-turn design step 3c): the host asks the core which session it prompts

    /// The room's conversation of `epoch`, as the core answers `hostclaim.ensure`.
    fn epoch_of(writer: &CoreWriter, epoch: i64) -> String {
        match writer.ensure_room("designer", "claude", "fragenizer", epoch) {
            Ensured::Conversation(c) => c,
            other => panic!("no conversation for epoch {epoch}: {other:?}"),
        }
    }

    /// A room turn of `alan` on `conversation` that prompts `session`; `id` is the queued turn a repeated begin goes on with.
    fn room_turn<'a>(
        conversation: &'a str,
        session: &'a str,
        rebind: bool,
        id: Option<i64>,
        key: &'a str,
        room: &'a Value,
    ) -> Turn<'a> {
        Turn {
            id,
            session: Some(session),
            rebind: Some(rebind),
            ..turn(conversation, "room", "room-fragenizer-1", key, Some(room))
        }
    }

    /// The turn a refused begin left queued.
    fn queued(b: &Begin) -> i64 {
        match b {
            Begin::Have { turn, .. } => *turn,
            other => panic!("not refused a session: {other:?}"),
        }
    }

    /// Ends a running turn the way a finished one ends, so the conversation can claim again.
    fn end(writer: &CoreWriter, run: &Running, lock_key: &str, stub: &mut Stub) {
        assert_eq!(writer.finish(run, lock_key, stub, End::Done), crate::terminal::core_writer::Finished::Reported);
    }

    /// The wedge heals: a host that came back with another session than the one the epoch's conversation is bound to is told which
    /// (`have`), prompts nothing of its own, and resumes the conversation's session on the same turn. Before step 3 the core made the
    /// host's session the epoch's conversation and refused every turn after as a second conversation of the epoch.
    #[test]
    fn a_room_whose_epoch_has_a_conversation_bound_to_another_session_resumes_it() {
        let mut core = Core::start();
        let writer = core.writer();
        let room = room_at("fragenizer", "alan", 1);
        let mut stub = core.stub();
        let conversation = epoch_of(&writer, 1);
        let key = new_turn_key();
        let first = room_turn(&conversation, "s-first", false, None, &key, &room);
        let Begin::Running(run) = writer.begin(&first, &mut stub) else { panic!("the first turn did not run") };
        end(&writer, &run, "s-first", &mut stub);

        // The host restarted and loaded another session. The epoch's conversation is the same one: asked again, answered again.
        assert_eq!(epoch_of(&writer, 1), conversation);
        let key = new_turn_key();
        let other = room_turn(&conversation, "s-other", false, None, &key, &room);
        let refused = writer.begin(&other, &mut stub);
        assert!(matches!(&refused, Begin::Have { have: Some(h), .. } if h == "s-first"), "{refused:?}");
        let turn = queued(&refused);
        assert_eq!(core.turn_state(&conversation).as_deref(), Some("queued"), "the turn waits, nothing was claimed");

        // It loads `have` and begins the same turn again: the session the conversation is bound to is the one prompted.
        let again = room_turn(&conversation, "s-first", false, Some(turn), &key, &room);
        let Begin::Running(run) = writer.begin(&again, &mut stub) else {
            panic!("the conversation's session was refused")
        };
        assert_eq!(run.turn, turn);
        end(&writer, &run, "s-first", &mut stub);
    }

    /// A session that cannot be loaded again is replaced by one this process made, with `rebind`: the conversation moves onto it, and
    /// is then bound to it for the turns after. Without `rebind` the core keeps its row and refuses.
    #[test]
    fn a_session_made_after_a_refusal_rebinds_the_conversation_and_only_with_rebind() {
        let mut core = Core::start();
        let writer = core.writer();
        let room = room_at("fragenizer", "alan", 1);
        let mut stub = core.stub();
        let conversation = epoch_of(&writer, 1);
        let key = new_turn_key();
        let Begin::Running(run) =
            writer.begin(&room_turn(&conversation, "s-first", false, None, &key, &room), &mut stub)
        else {
            panic!("the first turn did not run")
        };
        end(&writer, &run, "s-first", &mut stub);

        let key = new_turn_key();
        let refused = writer.begin(&room_turn(&conversation, "s-new", false, None, &key, &room), &mut stub);
        let turn = queued(&refused);
        let Begin::Running(run) =
            writer.begin(&room_turn(&conversation, "s-new", true, Some(turn), &key, &room), &mut stub)
        else {
            panic!("the host's own session was not rebound")
        };
        end(&writer, &run, "s-new", &mut stub);

        // Bound to s-new now: the old session is the one the core refuses, naming the new one.
        let key = new_turn_key();
        let old = writer.begin(&room_turn(&conversation, "s-first", false, None, &key, &room), &mut stub);
        assert!(matches!(&old, Begin::Have { have: Some(h), .. } if h == "s-new"), "{old:?}");
        let turn = queued(&old);
        let Begin::Running(run) =
            writer.begin(&room_turn(&conversation, "s-new", false, Some(turn), &key, &room), &mut stub)
        else {
            panic!("the rebound session was refused")
        };
        end(&writer, &run, "s-new", &mut stub);
    }

    /// A session another conversation holds is never prompted, whatever `rebind` says: the answer names no session of this
    /// conversation's, so the host makes its own. A guest's room turn binds only to a new session or to its own epoch's.
    #[test]
    fn a_session_another_conversation_holds_is_refused_and_a_guests_room_turn_binds_only_a_new_one_or_its_epochs() {
        let mut core = Core::start();
        let writer = core.writer();
        let mut stub = core.stub();
        // The owner's own conversation runs on `sess-owner`: its session is that.
        let key = new_turn_key();
        let owner = turn("sess-owner", "app", "", &key, None);
        let Begin::Running(run) = writer.begin(&owner, &mut stub) else { panic!("the owner's turn did not run") };
        end(&writer, &run, "sess-owner", &mut stub);

        let (room, later) = (room_at("fragenizer", "alan", 1), room_at("fragenizer", "alan", 2));
        let first = epoch_of(&writer, 1);
        for rebind in [false, true] {
            let key = new_turn_key();
            let got = writer.begin(&room_turn(&first, "sess-owner", rebind, None, &key, &room), &mut stub);
            assert!(
                matches!(&got, Begin::Have { have: None, .. }),
                "rebind {rebind}: the owner's session was offered a guest: {got:?}"
            );
        }
        // Its own: a session of this room's epoch 1, bound by the first turn.
        let key = new_turn_key();
        let Begin::Running(run) = writer.begin(&room_turn(&first, "s-guest", false, None, &key, &room), &mut stub)
        else {
            panic!("a new session was refused")
        };
        end(&writer, &run, "s-guest", &mut stub);
        // The next epoch is another conversation: epoch 1's session is not its, a new one is.
        let second = epoch_of(&writer, 2);
        assert_ne!(first, second, "a rejoin gives a new conversation");
        let key = new_turn_key();
        let got = writer.begin(&room_turn(&second, "s-guest", true, None, &key, &later), &mut stub);
        assert!(matches!(&got, Begin::Have { have: None, .. }), "epoch 1's session reached epoch 2: {got:?}");
        let turn = queued(&got);
        let Begin::Running(run) =
            writer.begin(&room_turn(&second, "s-guest-2", false, Some(turn), &key, &later), &mut stub)
        else {
            panic!("a new session for the new epoch was refused")
        };
        end(&writer, &run, "s-guest-2", &mut stub);
    }

    /// The revoke, the basis and the room key are the claim's and the enqueue's, and run before the bind: a revoked person's turn is
    /// dropped without binding the session it offered (which the next conversation can then have), and a turn for another epoch's
    /// conversation is refused at the enqueue with nothing queued.
    #[test]
    fn the_revoke_and_the_room_key_are_checked_before_the_bind() {
        let mut core = Core::start();
        let writer = core.writer();
        let mut stub = core.stub();
        let room = room_at("fragenizer", "alan", 1);
        let conversation = epoch_of(&writer, 1);
        // Another epoch's conversation takes no turn for this one: R-g, before anything is queued or bound.
        let wrong = epoch_of(&writer, 2);
        let key = new_turn_key();
        match writer.begin(&room_turn(&wrong, "s-one", false, None, &key, &room), &mut stub) {
            Begin::Dropped { why: Dropped::Refused, turn: None, .. } => {}
            got => panic!("a room turn went to another epoch's conversation: {got:?}"),
        }
        assert_eq!(core.turn_state(&wrong), None, "nothing was queued");

        // Queued, refused a session, then alan is revoked: the turn is dropped, not bound to the session it offers.
        let key = new_turn_key();
        let owner_key = new_turn_key();
        let owner = turn("sess-owner", "app", "", &owner_key, None);
        let Begin::Running(run) = writer.begin(&owner, &mut stub) else { panic!("the owner's turn did not run") };
        end(&writer, &run, "sess-owner", &mut stub);
        let refused = writer.begin(&room_turn(&conversation, "sess-owner", false, None, &key, &room), &mut stub);
        let turn_id = queued(&refused);
        writer.data("claim.sweepPerson", &json!({"persons": ["alan"]})).expect("the revoke");
        let got = writer.begin(&room_turn(&conversation, "s-fresh", true, Some(turn_id), &key, &room), &mut stub);
        // The sweep may have cancelled the queued turn already (`notWaiting`); either way it does not run.
        assert!(
            matches!(&got, Begin::Dropped { why: Dropped::Revoked | Dropped::NotWaiting, .. }),
            "a revoked person's turn went on: {got:?}"
        );
        // `s-fresh` was never bound: a plain conversation of that name binds it.
        let key = new_turn_key();
        let free = turn("s-fresh", "app", "", &key, None);
        assert!(matches!(writer.begin(&free, &mut stub), Begin::Running(_)), "the refused turn had bound the session");
    }

    /// A wake on a bot lane goes to the lane's conversation `acp:<bot>:<lane>`, whose row the core keeps from the lane's first wake.
    /// The lane has moved on since (its plain conversation holds its current session). Bound strictly, the wake would be refused with
    /// the old session as `have` and pull the lane back to it; sent without `rebind` (as the host sends a pulled wake) it runs on the
    /// lane's current session, and the user's next message resumes that session on its own conversation.
    #[test]
    fn a_wake_runs_on_the_lanes_session_though_its_conversation_holds_an_older_one() {
        let mut core = Core::start();
        let writer = core.writer();
        let mut stub = core.stub();
        let wake = |session, key| Turn {
            session: Some(session),
            rebind: None,
            ..turn("acp:designer:", "wake", "", key, None)
        };
        // The lane's first wake, on the session the lane had then: the core makes the wake conversation's row of it.
        let key = new_turn_key();
        let Begin::Running(run) = writer.begin(&wake("s-first", &key), &mut stub) else {
            panic!("the first wake did not run")
        };
        end(&writer, &run, "s-first", &mut stub);
        // The lane moved to `s-lane`: a message there binds it to the plain conversation of that name.
        let key = new_turn_key();
        let Begin::Running(run) = writer.begin(&turn("s-lane", "app", "", &key, None), &mut stub) else {
            panic!("the message did not run")
        };
        end(&writer, &run, "s-lane", &mut stub);

        // A later wake. With `rebind` the core binds strictly: refused, and `have` is the session the lane has left.
        let key = new_turn_key();
        let strict = Turn { rebind: Some(false), ..wake("s-lane", &key) };
        let refused = writer.begin(&strict, &mut stub);
        assert!(matches!(&refused, Begin::Have { have: Some(h), .. } if h == "s-first"), "{refused:?}");
        let id = queued(&refused);
        // Without it, as the host sends a wake: the same turn runs on the lane's current session.
        let Begin::Running(run) = writer.begin(&Turn { id: Some(id), ..wake("s-lane", &key) }, &mut stub) else {
            panic!("the wake was not run on the lane's session")
        };
        assert_eq!(run.turn, id);
        end(&writer, &run, "s-lane", &mut stub);
        // The user's next message resumes the lane's session.
        let key = new_turn_key();
        let Begin::Running(run) = writer.begin(&turn("s-lane", "app", "", &key, None), &mut stub) else {
            panic!("the next message was refused the lane's session")
        };
        end(&writer, &run, "s-lane", &mut stub);
    }
}
