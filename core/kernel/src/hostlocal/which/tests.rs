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
