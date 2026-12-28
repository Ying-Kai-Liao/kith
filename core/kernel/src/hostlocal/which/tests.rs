//! Every case builds its own home in a tempdir and names it (or another) as the account's, so no test can reach a real host.

use std::collections::HashMap;
use std::net::TcpListener;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};

use super::*;

/// A home with `kith` a link to `disk/kith`, a migrated `.kith`, and a kernel whose `kith-serve endpoint` names a port only
/// the test listens on (so wrong code knocks there, not on a real host).
struct Rig {
    root: PathBuf,
    home: PathBuf,
    kernel: PathBuf,
    live: TcpListener,
}

impl Rig {
    fn new(tag: &str) -> Rig {
        // short: a socket path is
        let root = PathBuf::from(format!("/tmp/kw-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (home, kernel) = (root.join("home"), root.join("kernel"));
        for d in ["disk/kith/agents", "home/.kith", "kernel/bin", "other"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        symlink(root.join("disk/kith"), home.join("kith")).unwrap();
        std::fs::write(home.join(".kith/.migrated"), "").unwrap();
        let live = TcpListener::bind("127.0.0.1:0").unwrap();
        live.set_nonblocking(true).unwrap();
        let script = kernel.join("bin/kith-serve");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\necho {} {}\n",
                home.join(".kith/serve").display(),
                live.local_addr().unwrap().port()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        Rig {
            root,
            home,
            kernel,
            live,
        }
    }

    fn path(&self, rel: &str) -> String {
        self.root.join(rel).to_string_lossy().into_owned()
    }

    fn find(&self, account: Option<&Path>, vars: &[(&str, String)]) -> Find {
        let vars: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect();
        let env = |k: &str| vars.get(k).cloned();
        // a script written a moment ago can be "text file busy" when another test forks at that instant: try again
        for _ in 0..10 {
            let found = find_for(&self.home, account, &self.kernel, &env);
            if !matches!(found, Find::Host { said: false, .. }) {
                return found;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        find_for(&self.home, account, &self.kernel, &env)
    }

    /// The account's own run of the rig.
    fn mine(&self, vars: &[(&str, String)]) -> Find {
        self.find(Some(&self.home), vars)
    }

    fn is_the_default(&self, found: &Find) -> bool {
        matches!(found, Find::Host { data, said: true, .. } if *data == self.home.join(".kith/serve"))
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn each_folder_elsewhere_alone_is_not_mine() {
    let rig = Rig::new("else");
    assert!(rig.is_the_default(&rig.mine(&[])));
    for name in [
        "KITH_HOME",
        "KITH_AGENTS",
        "KITH_STATE",
        "HQ_HOME",
        "HQ_AGENTS",
        "HQ_STATE",
    ] {
        assert_eq!(
            rig.mine(&[(name, rig.path("other"))]),
            Find::NotMine,
            "{name}"
        );
        // a folder that is not there yet is still somewhere else
        assert_eq!(
            rig.mine(&[(name, rig.path("not/yet"))]),
            Find::NotMine,
            "{name}"
        );
    }
    // nor can a port alone name a host for it
    let vars = [
        ("KITH_HOME", rig.path("other")),
        ("KITH_SERVE_PORT", "1".to_owned()),
    ];
    assert_eq!(rig.mine(&vars), Find::NotMine);
}

#[test]
fn the_default_exported_through_a_link_or_its_real_path_is_still_mine() {
    let rig = Rig::new("link");
    symlink(&rig.home, rig.root.join("h2")).unwrap();
    for (home, state) in [
        ("home/kith", "home/.kith"),
        ("disk/kith", "h2/.kith"),
        ("h2/kith", "home/.kith"),
    ] {
        let found = rig.mine(&[
            ("KITH_HOME", rig.path(home)),
            ("KITH_AGENTS", rig.path(&format!("{home}/agents"))),
            ("KITH_STATE", rig.path(state)),
            ("HQ_HOME", rig.path(home)),
        ]);
        assert!(rig.is_the_default(&found), "{home} {state}: {found:?}");
    }
}

#[test]
fn the_old_link_layout_exports_its_state_and_stays_mine() {
    let rig = Rig::new("old");
    // not migrated and no ~/.kith: state is <home>/state
    std::fs::remove_dir_all(rig.home.join(".kith")).unwrap();
    let found = rig.mine(&[
        ("KITH_HOME", rig.path("home/kith")),
        ("KITH_STATE", rig.path("home/kith/state")),
    ]);
    assert!(rig.is_the_default(&found), "{found:?}");
}

#[test]
fn a_loop_of_links_is_not_mine() {
    let rig = Rig::new("loop");
    symlink(rig.root.join("loop"), rig.root.join("loop")).unwrap();
    assert_eq!(
        rig.mine(&[("KITH_AGENTS", rig.path("loop"))]),
        Find::NotMine
    );
}

#[test]
fn with_no_kith_folder_the_one_around_the_kernel_is_the_default() {
    let rig = Rig::new("apponly");
    std::fs::remove_file(rig.home.join("kith")).unwrap();
    let kernel = rig.root.join("share/kith/kernel");
    std::fs::create_dir_all(&kernel).unwrap();
    // what `kith kernel paths` exports there
    let around = rig.path("share/kith");
    let vars = HashMap::from([
        ("KITH_HOME", around.clone()),
        ("KITH_AGENTS", format!("{around}/agents")),
        ("KITH_STATE", rig.path("home/.kith")),
    ]);
    let env = |k: &str| vars.get(k).cloned();
    assert!(may_restart_for(&rig.home, Some(&rig.home), &kernel, &env));
    let moved = |k: &str| (k == "KITH_HOME").then(|| rig.path("other"));
    assert!(!may_restart_for(
        &rig.home,
        Some(&rig.home),
        &kernel,
        &moved
    ));
}

#[test]
fn a_named_serve_folder_wins() {
    let rig = Rig::new("told");
    let vars = [
        ("KITH_HOME", rig.path("other")),
        ("KITH_SERVE_DIR", rig.path("sandbox")),
        ("KITH_SERVE_PORT", "7".to_owned()),
    ];
    let want = Find::Host {
        data: rig.root.join("sandbox"),
        port: "7".to_owned(),
        said: true,
    };
    assert_eq!(rig.find(Some(&rig.root.join("other")), &vars), want);
}

#[test]
fn a_throwaway_home_finds_only_a_host_that_answers_under_it() {
    let rig = Rig::new("temp");
    let account = rig.root.join("other");
    // nothing answers: no host, whatever the port says, and no knock
    let port = rig.live.local_addr().unwrap().port().to_string();
    for vars in [vec![], vec![("KITH_SERVE_PORT", port)]] {
        assert_eq!(rig.find(Some(&account), &vars), Find::NotMine);
        assert_eq!(rig.find(None, &vars), Find::NotMine);
    }
    assert!(rig.live.accept().is_err(), "the port was knocked on");
    let data = rig.home.join(".kith/serve");
    std::fs::create_dir_all(&data).unwrap();
    let _l = crate::hostlocal::testkit::listen(&data);
    let want = Find::Host {
        data,
        port: "0".to_owned(),
        said: true,
    };
    assert_eq!(rig.find(Some(&account), &[]), want);
}

#[test]
fn a_named_folder_is_restarted_only_when_it_is_the_accounts_own() {
    let rig = Rig::new("restart");
    let data = rig.home.join(".kith/serve");
    std::fs::create_dir_all(&data).unwrap();
    symlink(&rig.home, rig.root.join("h2")).unwrap();
    let other = rig.root.join("other");
    let may = |home: &Path, account: Option<&Path>, serve: Option<String>| {
        let env = |k: &str| serve.clone().filter(|_| k == "KITH_SERVE_DIR");
        may_restart_for(home, account, &rig.kernel, &env)
    };
    let mine = Some(rig.home.as_path());
    // the account's own default run may; from a throwaway HOME, or with no account to compare, not
    assert!(may(&rig.home, mine, None));
    assert!(!may(&rig.home, Some(&other), None));
    assert!(!may(&rig.home, None, None));
    // a sandbox is not the account's host
    assert!(!may(&rig.home, mine, Some(rig.path("sandbox"))));
    // its own folder is, named directly or through a link, whatever HOME says
    for dir in ["home/.kith/serve", "h2/.kith/serve"] {
        for home in [&rig.home, &other] {
            assert!(may(home, mine, Some(rig.path(dir))), "{dir}");
        }
        assert!(!may(&rig.home, Some(&other), Some(rig.path(dir))), "{dir}");
        assert!(!may(&rig.home, None, Some(rig.path(dir))), "{dir}");
    }
    // the OS's answer, not $HOME, is what the public one compares with
    let told = |k: &str| (k == "KITH_SERVE_DIR").then(|| rig.path("sandbox"));
    assert!(!may_restart(&rig.home, &rig.kernel, &told));
    let elsewhere = |k: &str| (k == "KITH_HOME").then(|| rig.path("other"));
    assert!(!may_restart_for(&rig.home, mine, &rig.kernel, &elsewhere));
}

// --- the moved-folder test on KITH_SERVE_HOME -------------------------------------------------------------------------

/// Writes `folder` into both systems' job files of `home`, as each `install` shapes one (the scans' own cases are in
/// job.rs).
fn job_names(home: &Path, folder: &str) -> [PathBuf; 2] {
    [true, false].map(|mac| {
        let file = job::file(home, &|_| None, mac);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let text = if mac {
            format!(
                "<plist><dict><key>EnvironmentVariables</key><dict><key>KITH_SERVE_HOME</key><string>{folder}</string></dict></dict></plist>\n"
            )
        } else {
            format!("[Service]\nEnvironment=\"KITH_SERVE_HOME={folder}\"\n")
        };
        std::fs::write(&file, text).unwrap();
        file
    })
}

/// (may stop or restart, may install) for the rig's own run with these variables, the same on either system.
fn may(rig: &Rig, home: &Path, vars: &[(&str, &str)]) -> (bool, bool) {
    let env = |k: &str| {
        vars.iter()
            .find(|(n, _)| *n == k)
            .map(|(_, v)| (*v).to_owned())
    };
    let account = Some(rig.home.as_path());
    let answer = (
        may_restart_for(home, account, &rig.kernel, &env),
        may_install_for(home, account, &rig.kernel, &env),
    );
    // the public two read this system's job file; the other system's gives the same answer
    let own = own_job(home, account, &rig.kernel, &env);
    for mac in [true, false] {
        let on = |absent_passes| own && folder_is_the_jobs(account, &env, absent_passes, mac);
        assert_eq!((on(false), on(true)), answer, "mac: {mac}");
    }
    answer
}

const PASS: (bool, bool) = (true, true);
const REFUSED: (bool, bool) = (false, false);

/// A rig with the live folder, a moved one, a sandbox and a link to the home.
fn moved_rig(tag: &str) -> Rig {
    let rig = Rig::new(tag);
    for d in ["home/.kith/serve", "moved", "sandbox"] {
        std::fs::create_dir_all(rig.root.join(d)).unwrap();
    }
    symlink(&rig.home, rig.root.join("h2")).unwrap();
    symlink(rig.root.join("moved"), rig.root.join("moved-link")).unwrap();
    rig
}

fn folder(rig: &Rig, value: &str) -> (bool, bool) {
    may(rig, &rig.home, &[("KITH_SERVE_HOME", value)])
}

#[test]
fn a_sandbox_named_only_by_kith_serve_home_does_not_touch_the_job() {
    let rig = moved_rig("sbx");
    let live = rig.path("home/.kith/serve");
    job_names(&rig.home, &live);
    assert_eq!(folder(&rig, &rig.path("sandbox")), REFUSED);
    // the named folder does not excuse it, and the folder does not excuse a named sandbox
    let both = [
        ("KITH_SERVE_DIR", live.as_str()),
        ("KITH_SERVE_HOME", &rig.path("sandbox")),
    ];
    assert_eq!(may(&rig, &rig.home, &both), REFUSED);
    let both = [
        ("KITH_SERVE_DIR", &*rig.path("sandbox")),
        ("KITH_SERVE_HOME", live.as_str()),
    ];
    assert_eq!(may(&rig, &rig.home, &both), REFUSED);
}

#[test]
fn the_live_folder_passes_whatever_the_job_file_is_like() {
    let rig = moved_rig("live");
    let files = job_names(&rig.home, &rig.path("moved"));
    for broken in [false, true] {
        if broken {
            for f in &files {
                std::fs::write(f, "not a job").unwrap();
            }
        }
        for dir in ["home/.kith/serve", "h2/.kith/serve"] {
            assert_eq!(folder(&rig, &rig.path(dir)), PASS, "{dir} {broken}");
        }
    }
}

#[test]
fn a_moved_install_passes_with_its_own_folder_only() {
    let rig = moved_rig("mv");
    for named in ["moved", "moved-link"] {
        job_names(&rig.home, &rig.path(named));
        for dir in ["moved", "moved-link"] {
            assert_eq!(folder(&rig, &rig.path(dir)), PASS, "{named} {dir}");
        }
        assert_eq!(folder(&rig, &rig.path("sandbox")), REFUSED, "{named}");
    }
    // unset or empty is a run that moves nothing
    assert_eq!(may(&rig, &rig.home, &[]), PASS);
    assert_eq!(folder(&rig, ""), PASS);
    // the matching folder does not make another home's run this one's
    let other = [
        ("KITH_HOME", &*rig.path("other")),
        ("KITH_SERVE_HOME", &*rig.path("moved")),
    ];
    assert_eq!(may(&rig, &rig.home, &other), REFUSED);
}

#[test]
fn only_a_job_file_that_is_not_there_is_absent() {
    let rig = moved_rig("abs");
    let moved = rig.path("moved");
    assert_eq!(folder(&rig, &moved), (false, true));
    let files = job_names(&rig.home, &moved);
    for file in &files {
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o000)).unwrap();
    }
    assert_eq!(folder(&rig, &moved), REFUSED);
    for file in &files {
        std::fs::remove_file(file).unwrap();
        std::fs::create_dir(file).unwrap();
    }
    assert_eq!(folder(&rig, &moved), REFUSED);
}

#[test]
fn a_relative_folder_is_refused_even_when_it_resolves_to_live() {
    let rig = moved_rig("rel");
    let up = std::env::current_dir().unwrap().components().count() - 1;
    let relative = "../".repeat(up) + rig.path("home/.kith/serve").trim_start_matches('/');
    assert!(same(Path::new(&relative), &rig.home.join(".kith/serve")));
    assert_eq!(folder(&rig, &relative), REFUSED);
}

/// Only the account's job file is consulted: it names the live folder, so a named sandbox is refused by it. A throwaway
/// HOME is refused on its own (not the account), even with a job file there that names the sandbox.
#[test]
fn a_sandbox_is_refused_by_the_accounts_job_file_and_by_a_throwaway_home() {
    let rig = moved_rig("own");
    job_names(&rig.home, &rig.path("home/.kith/serve"));
    let throwaway = rig.root.join("other");
    job_names(&throwaway, &rig.path("sandbox"));
    let vars = [("KITH_SERVE_HOME", &*rig.path("sandbox"))];
    assert_eq!(may(&rig, &throwaway, &vars), REFUSED);
    assert_eq!(may(&rig, &rig.home, &vars), REFUSED);
}

/// [`find_own_for`] as the host binary asks it, with the rig's home and `account`.
fn own(rig: &Rig, account: Option<&Path>, vars: &[(&str, String)], port: u16, used: Use) -> Find {
    let vars: HashMap<String, String> = vars
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    let env = |k: &str| vars.get(k).cloned();
    find_own_for(&rig.home, account, &rig.kernel, &env, port, used)
}

fn host(data: PathBuf, port: &str) -> Find {
    Find::Host {
        data,
        port: port.to_owned(),
        said: true,
    }
}

#[test]
fn a_client_of_the_hosts_own_finds_the_accounts_folder_for_a_normal_run() {
    let rig = Rig::new("own");
    symlink(&rig.home, rig.root.join("h2")).unwrap();
    let want = host(rig.home.join(".kith/serve"), "19224");
    let me = Some(rig.home.as_path());
    for used in [Use::Socket, Use::Files] {
        assert_eq!(own(&rig, me, &[], 19224, used), want);
        let linked = [("KITH_HOME", rig.path("h2/kith"))];
        assert_eq!(own(&rig, me, &linked, 19224, used), want);
        // the live host's launchd job sets KITH_SERVE_HOME and its runs inherit it: it names nothing
        for live in ["home/.kith/serve", "h2/.kith/serve"] {
            let vars = [("KITH_SERVE_HOME", rig.path(live))];
            assert_eq!(own(&rig, me, &vars, 19224, used), want, "{live}");
        }
    }
}

#[test]
fn another_home_has_no_host_even_with_the_live_folder_in_kith_serve_home() {
    let rig = Rig::new("oelse");
    let me = Some(rig.home.as_path());
    for name in [
        "KITH_HOME",
        "KITH_AGENTS",
        "KITH_STATE",
        "HQ_HOME",
        "HQ_AGENTS",
        "HQ_STATE",
    ] {
        for used in [Use::Socket, Use::Files] {
            let mut vars = vec![(name, rig.path("other"))];
            assert_eq!(own(&rig, me, &vars, 19224, used), Find::NotMine, "{name}");
            vars.push(("KITH_SERVE_HOME", rig.path("home/.kith/serve")));
            assert_eq!(own(&rig, me, &vars, 19224, used), Find::NotMine, "{name}");
            // an account the OS can't name: the variable is ignored, a sandbox or not
            vars[1].1 = rig.path("sandbox");
            assert_eq!(own(&rig, None, &vars, 19224, used), Find::NotMine, "{name}");
        }
    }
}

#[test]
fn a_named_host_is_reached_and_never_knocked_on_the_live_port() {
    let rig = Rig::new("named");
    let me = Some(rig.home.as_path());
    let other = ("KITH_HOME", rig.path("other"));
    for name in ["KITH_SERVE_DIR", "KITH_SERVE_HOME"] {
        let vars = [other.clone(), (name, rig.path("sandbox"))];
        let sandbox = rig.root.join("sandbox");
        assert_eq!(
            own(&rig, me, &vars, 19224, Use::Socket),
            host(sandbox.clone(), "0"),
            "{name}"
        );
        assert_eq!(
            own(&rig, me, &vars, 7, Use::Socket),
            host(sandbox.clone(), "7")
        );
        let vars = [
            other.clone(),
            (name, rig.path("sandbox")),
            ("KITH_SERVE_PORT", "9".to_owned()),
        ];
        assert_eq!(own(&rig, me, &vars, 19224, Use::Files), host(sandbox, "9"));
    }
    // KITH_SERVE_DIR wins over a sandbox's KITH_SERVE_HOME, and may name the account's own folder
    let vars = [
        other,
        ("KITH_SERVE_HOME", rig.path("sandbox")),
        ("KITH_SERVE_DIR", rig.path("home/.kith/serve")),
    ];
    assert_eq!(
        own(&rig, me, &vars, 19224, Use::Socket),
        host(rig.home.join(".kith/serve"), "19224")
    );
}

#[test]
fn a_throwaway_home_reads_its_own_folder_and_opens_only_a_socket_that_answers() {
    let rig = Rig::new("otemp");
    let account = rig.root.join("other");
    let data = rig.home.join(".kith/serve");
    assert_eq!(
        own(&rig, Some(&account), &[], 19224, Use::Socket),
        Find::NotMine
    );
    assert_eq!(
        own(&rig, Some(&account), &[], 19224, Use::Files),
        host(data.clone(), "0")
    );
    // a port the caller typed is kept; KITH_SERVE_PORT alone names no host here
    assert_eq!(
        own(&rig, Some(&account), &[], 7, Use::Files),
        host(data.clone(), "7")
    );
    let vars = [("KITH_SERVE_PORT", "9".to_owned())];
    assert_eq!(
        own(&rig, Some(&account), &vars, 19224, Use::Files),
        host(data.clone(), "0")
    );
    std::fs::create_dir_all(&data).unwrap();
    let _l = crate::hostlocal::testkit::listen(&data);
    assert_eq!(
        own(&rig, Some(&account), &[], 19224, Use::Socket),
        host(data.clone(), "0")
    );
    // a folder that really is the account's is not this run's, however it is reached
    std::fs::create_dir_all(account.join(".kith")).unwrap();
    symlink(&data, account.join(".kith/serve")).unwrap();
    assert_eq!(
        own(&rig, Some(&account), &[], 19224, Use::Files),
        Find::NotMine
    );
}
