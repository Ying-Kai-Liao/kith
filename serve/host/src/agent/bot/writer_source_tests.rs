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
    use crate::terminal::core_writer::{Begin, CoreWriter, Dropped, Turn, WarmStub, new_turn_key};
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
        json!({"level": "room", "basis": [author], "epochs": {author: 0}, "room": room, "gen": 4, "joinEpoch": 1,
               "author": author, "budget": 1})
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
}
