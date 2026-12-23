#![allow(clippy::unwrap_used)]
//! The unit rules of `project-id`; the whole verb is compared with the Python by `kernel/tests/difftest` (golden/project-id.json).

use std::path::Path;

#[cfg(unix)]
use super::is_guest;
use super::{Ctx, Out, folder, normalize, repr, run};

fn ctx(root: &Path) -> Ctx {
    let state = root.join("state");
    std::fs::create_dir_all(&state).unwrap();
    Ctx {
        state,
        home: root.join("home"),
        cwd: root.to_path_buf(),
        guest: None,
    }
}

fn go(c: &Ctx, args: &[&str]) -> Out {
    run(c, &args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>())
}

fn scratch(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("kith-projid-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("home")).unwrap();
    // realpath, so a tmp that is itself a link (macOS /var) does not change what the paths compare to
    // and without the `\\?\` prefix Windows puts on it, which `realpath` does not keep
    std::path::PathBuf::from(crate::paths::strip_verbatim(
        &std::fs::canonicalize(&d).unwrap().to_string_lossy(),
    ))
}

#[test]
fn remotes_are_normalised_to_host_slash_owner_slash_repo() {
    for (url, want) in [
        ("git@github.com:Owner/Repo.git", "github.com/owner/repo"),
        ("https://github.com/Owner/Repo", "github.com/owner/repo"),
        ("ssh://git@host:22/a/B.git/", "host/22/a/b.git"),
        ("https://user@example.com/x.git", "example.com/x"),
        ("  github.com/a/b  ", "github.com/a/b"),
        ("/srv/git/repo.git", "/srv/git/repo"),
    ] {
        assert_eq!(normalize(url), want, "{url}");
    }
}

#[test]
fn repr_picks_quotes_like_python() {
    assert_eq!(repr("a"), "'a'");
    assert_eq!(repr("it's"), "\"it's\"");
    assert_eq!(repr("it's \"x\""), "'it\\'s \"x\"'");
    assert_eq!(repr("a\nb\\"), "'a\\nb\\\\'");
}

/// A host that answers one connection per reply in `replies` with exactly those bytes, and records the request lines.
#[cfg(unix)]
fn fake_host(sock: &Path, replies: Vec<Vec<u8>>) -> std::thread::JoinHandle<Vec<String>> {
    use std::io::{Read, Write};
    let listener = std::os::unix::net::UnixListener::bind(sock).unwrap();
    std::thread::spawn(move || {
        let mut seen = Vec::new();
        for reply in replies {
            let (mut c, _) = listener.accept().unwrap();
            let mut got = Vec::new();
            let mut one = [0u8; 1];
            while c.read(&mut one).unwrap_or(0) == 1 {
                got.push(one[0]);
                if one[0] == b'\n' {
                    break;
                }
            }
            seen.push(String::from_utf8(got).unwrap());
            let _ = c.write_all(&reply);
        }
        seen
    })
}

fn guest_ctx(root: &Path, token: &str, sock: &Path) -> Ctx {
    let mut c = ctx(root);
    c.guest = Some(super::Guest {
        token: token.into(),
        socket: sock.as_os_str().to_owned(),
    });
    c
}

/// A unix socket path holds about 100 bytes: a short name inside the scratch folder.
fn sock_in(root: &Path) -> std::path::PathBuf {
    root.join("s")
}

#[cfg(unix)]
#[test]
fn a_guest_run_asks_the_host_and_relays_the_answer() {
    let root = scratch("g1");
    let sock = sock_in(&root);
    let host = fake_host(
        &sock,
        vec![
            br#"{"ok": true, "stdout": "alpha\n", "stderr": "", "code": 0}"#.to_vec(),
            br#"{"ok": true, "stdout": "o\n", "stderr": "e\n", "code": 3}"#.to_vec(),
            br#"{"ok": true, "stdout": "plain\n"}"#.to_vec(),
            br#"{"ok": false, "error": "that project-id form is not available here"}"#.to_vec(),
            br#"{"ok": false}"#.to_vec(),
        ],
    );
    let c = guest_ctx(&root, "good", &sock);
    assert_eq!(
        go(&c, &[]),
        Out {
            stdout: "alpha\n".into(),
            stderr: String::new(),
            code: 0
        }
    );
    assert_eq!(
        go(&c, &["--info", "alpha"]),
        Out {
            stdout: "o\n".into(),
            stderr: "e\n".into(),
            code: 3
        }
    );
    assert_eq!(go(&c, &["x"]).stdout, "plain\n");
    assert_eq!(
        go(&c, &["--list"]),
        Out {
            stdout: String::new(),
            stderr: "project-id: that project-id form is not available here\n".into(),
            code: 2
        }
    );
    assert_eq!(go(&c, &[]).stderr, "project-id: the core refused\n");
    // the request is the token, the method and the arguments, Python's json.dumps bytes, one line
    assert_eq!(
        host.join().unwrap(),
        [
            "{\"token\": \"good\", \"method\": \"projectId\", \"args\": []}\n",
            "{\"token\": \"good\", \"method\": \"projectId\", \"args\": [\"--info\", \"alpha\"]}\n",
            "{\"token\": \"good\", \"method\": \"projectId\", \"args\": [\"x\"]}\n",
            "{\"token\": \"good\", \"method\": \"projectId\", \"args\": [\"--list\"]}\n",
            "{\"token\": \"good\", \"method\": \"projectId\", \"args\": []}\n",
        ]
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_guest_never_reads_the_registry() {
    let root = scratch("g2");
    let c = guest_ctx(&root, "t", &sock_in(&root));
    // a registry that is not one, and no host: the answer is the unreachable host, not a registry error
    std::fs::write(c.state.join("projects.json"), "not json").unwrap();
    let out = go(&c, &[]);
    assert_eq!(out.code, 1);
    // a guest is refused on a Windows host, and says so
    let windows = if cfg!(unix) {
        ""
    } else {
        "project-id: not on Windows yet: guest runs (a guest is refused on a Windows host)\n"
    };
    assert_eq!(
        out.stderr,
        format!("project-id: the Kith core could not be reached from this run\n{windows}")
    );
    let mut c = guest_ctx(&root, "t", &sock_in(&root));
    c.state = root.join("no-such-state");
    let _ = go(&c, &["--register", "x"]);
    assert!(!root.join("no-such-state").exists());
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(unix)]
#[test]
fn a_host_that_misbehaves_is_unreachable() {
    let root = scratch("g3");
    let sock = sock_in(&root);
    let host = fake_host(
        &sock,
        vec![
            Vec::new(),
            b"not json\n".to_vec(),
            b"[1]".to_vec(),
            vec![b'x'; (1 << 20) + 1],
            // what the Python client dies on: a null or non-integer code, a stdout that is not text
            br#"{"ok": true, "code": null}"#.to_vec(),
            br#"{"ok": true, "code": 1.5}"#.to_vec(),
            br#"{"ok": true, "code": "3"}"#.to_vec(),
            br#"{"ok": true, "stdout": 5}"#.to_vec(),
        ],
    );
    let c = guest_ctx(&root, "t", &sock);
    for _ in 0..8 {
        let out = go(&c, &[]);
        assert_eq!((out.code, out.stdout.as_str()), (1, ""));
        assert_eq!(
            out.stderr,
            "project-id: the Kith core could not be reached from this run\n"
        );
    }
    host.join().unwrap();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn register_then_match_by_path_and_list() {
    let root = scratch("reg");
    let c = ctx(&root);
    let dir = root.join("work dir").join("inner");
    std::fs::create_dir_all(&dir).unwrap();
    let top = root.join("work dir");
    let top_s = top.to_str().unwrap();
    let out = go(&c, &["--register", "alpha", top_s, "--home", ""]);
    assert_eq!(
        (out.code, out.stdout.as_str()),
        (0, "alpha\n"),
        "{}",
        out.stderr
    );
    let got = go(&c, &[dir.to_str().unwrap()]);
    assert_eq!((got.code, got.stdout.as_str()), (0, "alpha\n"));
    assert_eq!(go(&c, &[root.to_str().unwrap()]).code, 1);
    let list = go(&c, &["--list"]);
    assert_eq!(list.stdout, format!("alpha\t{top_s}\n"));
    let bad = go(&c, &["--info", "nope"]);
    assert_eq!(
        (bad.code, bad.stderr.as_str()),
        (1, "project-id: no project 'nope'\n")
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_file_is_written_as_python_dumps_it() {
    let root = scratch("fmt");
    let c = ctx(&root);
    let dir = root.join("é dir");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        c.state.join("projects.json"),
        "{\"projects\": {\"é\": {\"remotes\": [], \"paths\": []}}, \"note\": \"é\"}",
    )
    .unwrap();
    let out = go(
        &c,
        &["--register", "p1", dir.to_str().unwrap(), "--home", ""],
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    let text = std::fs::read_to_string(c.state.join("projects.json")).unwrap();
    let want = format!(
        "{{\n  \"projects\": {{\n    \"\\u00e9\": {{\n      \"remotes\": [],\n      \"paths\": []\n    }},\n    \"p1\": {{\n      \"remotes\": [],\n      \"paths\": [\n        \"{}\"\n      ]\n    }}\n  }},\n  \"note\": \"\\u00e9\"\n}}\n",
        dir.to_str()
            .unwrap()
            .replace('\\', "\\\\")
            .replace('é', "\\u00e9")
    );
    assert_eq!(text, want);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn register_refuses_a_bad_id_and_an_unknown_parent() {
    let root = scratch("bad");
    let c = ctx(&root);
    assert_eq!(go(&c, &["--register", "Bad"]).code, 2);
    let out = go(&c, &["--register", "x", "--home", "", "--in", "ghost"]);
    assert_eq!(out.code, 2);
    assert_eq!(
        out.stderr,
        "project-id: 'ghost' is not a project (register it first)\n"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(unix)]
#[test]
fn a_token_that_is_not_utf8_still_makes_a_guest() {
    use std::ffi::OsString;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let env = |token: OsString, socket: &'static str| {
        move |n: &str| match n {
            "KITH_RUN_TOKEN" => Some(token.clone()),
            "KITH_CORE_RUN_SOCKET" => Some(OsString::from(socket)),
            _ => None,
        }
    };
    assert!(is_guest(env(OsString::from_vec(vec![0xff, 0xfe]), "/s")));
    let g = super::Guest::from_env(env(OsString::from_vec(vec![0xff, 0xfe]), "/s")).unwrap();
    assert_eq!(g.token.as_bytes(), [0xff, 0xfe]);
    assert!(is_guest(env(OsString::from("t"), "/s")));
    assert!(!is_guest(env(OsString::from(""), "/s")));
    assert!(
        is_guest(env(OsString::from("t"), "")),
        "the token alone makes a guest"
    );
}

#[test]
fn a_guest_with_no_core_socket_is_answered_with_nothing() {
    let root = scratch("g3");
    let mut c = ctx(&root);
    c.guest = super::Guest::from_env(|n| (n == "KITH_RUN_TOKEN").then(|| "t".into()));
    assert!(c.guest.is_some());
    std::fs::write(
        c.state.join("projects.json"),
        r#"{"projects":{"x":{"remotes":[],"paths":[]}}}"#,
    )
    .unwrap();
    for args in [&[][..], &["--list"], &["--info", "x"]] {
        let out = go(&c, args);
        assert_eq!(out.code, 1);
        assert_eq!(out.stdout, "");
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn two_registers_at_once_both_land() {
    let root = scratch("concurrent");
    let c = std::sync::Arc::new(ctx(&root));
    let handles: Vec<_> = (0..8)
        .map(|i| {
            let c = c.clone();
            std::thread::spawn(move || {
                let id = format!("proj{i}");
                let out = go(&c, &["--register", &id, "--home", ""]);
                assert_eq!(out.code, 0, "{}", out.stderr);
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    let reg: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(c.state.join("projects.json")).unwrap())
            .unwrap();
    for i in 0..8 {
        assert!(
            reg["projects"].get(format!("proj{i}")).is_some(),
            "proj{i} lost: {reg}"
        );
    }
}

#[test]
fn a_crash_before_the_rename_leaves_the_old_file_whole() {
    let root = scratch("crash");
    let c = ctx(&root);
    assert_eq!(go(&c, &["--register", "first", "--home", ""]).code, 0);
    let file = c.state.join("projects.json");
    let before = std::fs::read_to_string(&file).unwrap();
    let err = super::write_atomic(&file, b"{\"projects\": {\"torn", true).unwrap_err();
    assert!(err.to_string().contains("crash"), "{err}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    let strays: Vec<_> = std::fs::read_dir(&c.state)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .filter(|n| n.contains(".tmp"))
        .collect();
    assert!(strays.is_empty(), "temp left behind: {strays:?}");
}

#[test]
fn a_held_lock_makes_a_register_wait_until_it_is_released() {
    let root = scratch("held");
    let c = std::sync::Arc::new(ctx(&root));
    let held = super::lock(&c.state).unwrap();
    let c2 = c.clone();
    let t = std::thread::spawn(move || go(&c2, &["--register", "late", "--home", ""]));
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(
        !c.state.join("projects.json").exists(),
        "register ran under a held lock"
    );
    drop(held);
    assert_eq!(t.join().unwrap().code, 0);
    assert!(c.state.join("projects.json").exists());
}

#[test]
fn two_handles_on_the_registry_lock_take_turns() {
    use fs2::FileExt as _;
    let root = scratch("lock");
    let c = ctx(&root);
    let first = super::lock(&c.state).unwrap();
    let other = std::fs::OpenOptions::new()
        .write(true)
        .open(c.state.join("projects.json.lock"))
        .unwrap();
    assert!(other.try_lock_exclusive().is_err());
    drop(first);
    // the lock goes with the handle: a new one gets in at once
    drop(other);
    drop(super::lock(&c.state).unwrap());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_registry_is_replaced_over_the_file_that_is_there() {
    let root = scratch("swap");
    let c = ctx(&root);
    let file = c.state.join("projects.json");
    std::fs::write(&file, "{\"projects\": {}}").unwrap();
    super::write_atomic(&file, b"{\"projects\": {\"a\": {}}}", false).unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "{\"projects\": {\"a\": {}}}"
    );
    // a crash before the swap leaves the old file whole and no temp file behind
    let _ = super::write_atomic(&file, b"x", true);
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "{\"projects\": {\"a\": {}}}"
    );
    assert_eq!(std::fs::read_dir(&c.state).unwrap().count(), 1);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn lookup_finds_a_project_by_id_remote_or_path_and_refuses_an_ambiguous_name() {
    let root = scratch("lookup");
    let state = root.join("state");
    std::fs::create_dir_all(&state).unwrap();
    assert_eq!(super::lookup(&state, "kith"), Ok(None), "no registry yet");
    std::fs::write(
        state.join("projects.json"),
        r#"{"projects": {
            "kith": {"remotes": ["github.com/me/kith"], "paths": ["/work/kith"]},
            "fork": {"remotes": ["github.com/me/fork"], "paths": ["/work/shared"]},
            "twin": {"paths": ["/work/shared"]}
        }}"#,
    )
    .unwrap();
    assert_eq!(super::lookup(&state, "kith"), Ok(Some("kith".to_owned())));
    assert_eq!(
        super::lookup(&state, "https://github.com/Me/Kith.git"),
        Ok(Some("kith".to_owned()))
    );
    assert_eq!(
        super::lookup(&state, "/work/kith"),
        Ok(Some("kith".to_owned()))
    );
    assert_eq!(super::lookup(&state, "nothing"), Ok(None));
    assert!(
        super::lookup(&state, "/work/shared")
            .unwrap_err()
            .contains("more than one")
    );
    std::fs::write(state.join("projects.json"), "not json").unwrap();
    assert!(
        super::lookup(&state, "kith")
            .unwrap_err()
            .contains("not a registry")
    );
}

#[test]
fn a_launch_s_lookup_tells_a_project_none_and_could_not_check_apart() {
    let root = scratch("folder");
    let c = ctx(&root);
    let dir = root.join("work");
    std::fs::create_dir_all(dir.join("in")).unwrap();
    let file = c.state.join("projects.json");
    let at = |d: &Path| folder(&c, Some(&d.to_string_lossy()));
    assert_eq!(at(&dir), Ok(None), "no registry at all");
    std::fs::write(
        &file,
        serde_json::json!({"projects": {"shop": {"paths": [dir.join("in")]}}}).to_string(),
    )
    .unwrap();
    assert_eq!(at(&dir), Ok(None));
    assert_eq!(at(&dir.join("in")), Ok(Some("shop".to_owned())));
    for bad in ["{\"projects\": []}", "not json"] {
        std::fs::write(&file, bad).unwrap();
        assert!(at(&dir).is_err(), "{bad}");
    }
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    assert!(at(&dir).is_err(), "a registry that cannot be read");
}

#[test]
fn a_git_that_cannot_answer_is_could_not_check() {
    let root = scratch("folder-git");
    let c = ctx(&root);
    std::fs::write(
        c.state.join("projects.json"),
        r#"{"projects": {"shop": {"remotes": ["github.com/a/shop"]}}}"#,
    )
    .unwrap();
    let dir = root.join("work");
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(
        folder(&c, Some(&dir.to_string_lossy())),
        Ok(None),
        "no repository is an answer"
    );
    // git refuses a folder that says it is a repository
    std::fs::write(dir.join(".git"), "gitdir: /nonexistent/kith-test\n").unwrap();
    assert!(folder(&c, Some(&dir.to_string_lossy())).is_err());
    // git cannot start there
    let gone = root.join("gone");
    assert!(folder(&c, Some(&gone.to_string_lossy())).is_err());
}

#[test]
fn the_folder_verb_fails_on_a_project_named_none() {
    let root = scratch("folder-none");
    let c = ctx(&root);
    let dir = root.join("work");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        c.state.join("projects.json"),
        serde_json::json!({"projects": {"none": {"paths": [dir]}}}).to_string(),
    )
    .unwrap();
    let out = go(&c, &["--folder", &dir.to_string_lossy()]);
    assert_eq!((out.code, out.stdout.as_str()), (1, ""), "{}", out.stderr);
    let out = go(&c, &["--folder", &root.to_string_lossy()]);
    assert_eq!((out.code, out.stdout.as_str()), (0, "none\n"));
}
