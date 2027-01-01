//! What an owner's codex run may write and read when it is a reader (`reads_others`, the default) or its role declares
//! service steps (`steps:` or `calls:` in capabilities.yaml): design 2026-12-07-sandboxed-service-steps, packages A and A2.
//!
//! A secret reaches a step's program only if no run of the agent could have rewritten that program, and no reader run may
//! hold a secret it could read out. So these runs write only the agent's own folder except `role/` (whose
//! `skills/learned` stays free, Kai's rule), the registered project folders, and tmp; they never write `role/` (the
//! `.git` in it too), `~/.kith`, the installed kernel, the package store or another agent, and cannot read the files
//! that hold secrets, nor any Kith folder that holds a credential or a saved login: the serve folders (but for what a run
//! needs of them, `SERVE_READS`), `serve-main`, `browsers`, `accounts`, `bridge`, `secrets`, `core`, `backups` and the
//! dated copies made of them, in the state folder, the machine folder and `~/.kith` (one folder on an ordinary install).
//! A glob deny beats a nested allow, so no glob here may match a serve folder itself. A
//! process keeps the box it started with: a change here applies at an agent's next start. Claude's runs keep their
//! `add_dirs` and are not here. uv in the box uses folders under the agent's own `files/.uv`, and `HuggingFace` tools its
//! `files/.hf` (`CodexBox::own_env`), never the owner's.

use std::path::{Path, PathBuf};

use super::guard::SECRET_DIRS;
use crate::engines::CodexBox;
use crate::paths::{Paths, realpath};

/// Does this run get the box: a reader, or a role with `steps:`/`calls:` at the top of its capabilities.yaml.
/// A missing or unreadable file is a reader, as everywhere else (`machine::reads_others`).
pub fn wanted(reads_others: bool, caps_file: &Path) -> bool {
    reads_others || declares_steps(caps_file)
}

fn declares_steps(caps_file: &Path) -> bool {
    std::fs::read(caps_file).is_ok_and(|b| {
        String::from_utf8_lossy(&b)
            .lines()
            .any(|l| l.starts_with("steps:") || l.starts_with("calls:"))
    })
}

/// Of `SECRET_DIRS`, what the box leaves readable: they (and `memory.db`) hold memory, not logins.
const MEMORY_DIRS: [&str; 2] = ["index", "room-ledger"];
/// Unreadable under a Kith folder besides `SECRET_DIRS`: an older host's data folder, the accounts' logins, backups.
const ALSO_DENIED: [&str; 3] = ["serve-main", "accounts", "backups"];
/// Dated copies under a Kith folder. Globs, so one made while a run is going is refused too; a folder's must end in
/// `/**`, or the files inside stay readable.
const DENIED_COPIES: [&str; 6] = [
    "db-backup-*/**",
    "serve-backup-*/**",
    "launchd-backup-*/**",
    "plugin-config-backup-*/**",
    "rename-backup-*/**",
    "settings.json.bak*",
];
/// What a boxed run reads of a serve folder: chat attachments, workspaces and bot memory (`bots`, whole, so every chat's
/// attachments: the box does not know its chat), marketplace skills, Kith's Node, downloaded adapters, the sync hold
/// (`access::rules::bridge_held` answers "not held" when it cannot read it) and the host program, which is the `kith` of
/// `kith-memory check` where the host is the only one installed, and the files people send over Telegram, Discord or Slack
/// (`channels/attachments`, of which the agent gets only the path; not `channels` whole, whose `state.json` is the
/// host's). Everything else there is the host's: tokens, identity, `serve.db` and its copies.
const SERVE_READS: [&str; 7] = [
    "bots",
    "skills",
    "node",
    "agents",
    "cloud-sync.json",
    "bin/kith-serve",
    "channels/attachments",
];
/// What a command reads of a named codex account's `CODEX_HOME` (`accounts/codex/<name>`): codex lists these skills to
/// the model, which opens them from inside the box. The login beside them stays refused, and so does `plugins/data`, where
/// an MCP plugin may keep a token.
const ACCOUNT_READS: [&str; 2] = ["skills", "plugins/cache"];

/// What the box is made of.
pub struct Roots<'a> {
    pub paths: &'a Paths,
    /// The agent's folder, symlinks resolved.
    pub home_real: &'a str,
    /// The installed kernel, as given and resolved.
    pub kernels: [&'a str; 2],
    /// The folders of the project the run is in (the run already gets them).
    pub project_dirs: &'a [String],
    pub user_home: &'a Path,
    /// Where the run was started.
    pub cwd: &'a str,
    /// The data folders the run's environment names a host by (`KITH_SERVE_DIR`, `KITH_SERVE_HOME`), as given.
    pub serve_dirs: &'a [String],
    /// `KITH_SERVE_DB`, as given.
    pub serve_db: Option<&'a str>,
}

/// The run's folders, the folder it starts in, and the box.
pub struct Built {
    /// The folders added to the run's own (cwd), real paths, once each.
    pub dirs: Vec<String>,
    pub cwd: Option<String>,
    pub codex: CodexBox,
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn under(path: &str, root: &str) -> bool {
    path == root || path.strip_prefix(root).is_some_and(|r| r.starts_with('/'))
}

/// A folder or file the environment names, `~` expanded. A relative one is relative to the host's folder, which the
/// launch does not know.
fn named(given: &str, user_home: &Path) -> Option<PathBuf> {
    let path = match given.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            user_home.join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(given),
    };
    path.is_absolute().then_some(path)
}

/// `path` as a glob's literal part. A backslash escapes in codex's globs (probed, 0.180: left alone, the dated copies were
/// readable). This does not make a Kith folder with `*` or `[` in its path work: codex takes the plain `read` entry for a
/// glob too and refuses to start.
fn glob_literal(path: &str) -> String {
    path.chars().fold(String::new(), |mut out, c| {
        if "\\*?[]{}".contains(c) {
            out.extend(['[', c, ']']);
        } else {
            out.push(c);
        }
        out
    })
}

fn push(v: &mut Vec<String>, x: String) {
    if !x.is_empty() && !v.contains(&x) {
        v.push(x);
    }
}

/// `folder/entry` to read back out of a refused folder, `folder` a real path. Not where a link is on the way: its target
/// would be opened, and that may be a login refused elsewhere. One that does not exist yet is kept: the box is built once
/// for a process, and the folder may be made while it runs.
fn read_back(read: &mut Vec<String>, folder: &Path, entry: &str) {
    let path = folder.join(entry);
    if realpath(&path) == path {
        push(read, s(&path));
    }
}

pub fn build(r: &Roots<'_>) -> Built {
    let p = r.paths;
    let role = format!("{}/role", r.home_real);
    let learned = format!("{role}/skills/learned");
    let projects: Vec<String> = r
        .project_dirs
        .iter()
        .map(|d| s(&realpath(Path::new(d))))
        .collect();

    // Where it starts: its own folder (outside role/, but learned) or a project folder; else its own folder. A scheduled
    // run starts in `~`, which is never writable.
    let cwd_real = s(&realpath(Path::new(r.cwd)));
    let own =
        under(&cwd_real, r.home_real) && (!under(&cwd_real, &role) || under(&cwd_real, &learned));
    let in_project = projects.iter().any(|d| under(&cwd_real, d));
    let cwd = (!own && !in_project).then(|| r.home_real.to_owned());

    let mut dirs: Vec<String> = vec![];
    push(&mut dirs, r.home_real.to_owned());
    if Path::new(&learned).is_dir() {
        push(&mut dirs, learned);
    }
    for d in projects {
        push(&mut dirs, d);
    }

    // The role stays first: `CodexBox::own_env` finds the agent's folder from it.
    let mut read: Vec<String> = vec![];
    push(&mut read, role);
    for k in r.kernels {
        push(&mut read, s(&realpath(Path::new(k))));
    }
    for d in [&p.state_real, &p.agents_real, &p.store, &p.machine] {
        push(&mut read, s(&realpath(d)));
    }
    // The owner's `HuggingFace` folder: models in it can carry code that loaders outside the box run. The default place, not
    // `HF_HOME`: the launch does not hold the owner's environment.
    let hf = realpath(&r.user_home.join(".cache/huggingface"));
    push(&mut read, s(&hf));

    // The Kith folders, then the host's data folders in them and any the environment names.
    let mut roots: Vec<PathBuf> = vec![];
    for d in [&p.state, &p.machine, &r.user_home.join(".kith")] {
        let d = realpath(d);
        if !roots.contains(&d) {
            roots.push(d);
        }
    }
    let serve: Vec<PathBuf> = roots
        .iter()
        .map(|d| d.join("serve"))
        .chain(r.serve_dirs.iter().filter_map(|d| named(d, r.user_home)))
        .map(|d| realpath(&d))
        .collect();
    for d in &serve {
        for x in SERVE_READS {
            read_back(&mut read, d, x);
        }
    }
    for root in &roots {
        let mut accounts: Vec<PathBuf> = std::fs::read_dir(root.join("accounts/codex"))
            .into_iter()
            .flatten()
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|a| a.is_dir())
            .collect();
        accounts.sort();
        for a in accounts {
            for x in ACCOUNT_READS {
                read_back(&mut read, &realpath(&a), x);
            }
        }
    }

    // Files that hold secrets: the Hermes keys, ssh and git/cloud/`HuggingFace` logins, codex's own token, the login Keychain's files
    // (`security find-generic-password` reads them itself, and the network profile's proxy leaves it a way to the keychain
    // daemon: probed, codex 0.172), and what kith keeps for the core. `ps` of another process is refused by the sandbox.
    let uh = r.user_home;
    let mut deny: Vec<String> = vec![];
    for d in [
        uh.join(".hermes"),
        uh.join(".ssh"),
        uh.join(".codex/auth.json"),
        uh.join(".config/gh"),
        uh.join(".aws"),
        uh.join(".netrc"),
        hf.join("token"),
        hf.join("stored_tokens"),
        uh.join("Library/Keychains"),
        p.secrets.clone(),
    ] {
        push(&mut deny, s(&realpath(&d)));
    }
    for root in &roots {
        for d in SECRET_DIRS
            .iter()
            .filter(|d| !MEMORY_DIRS.contains(d))
            .chain(&ALSO_DENIED)
        {
            push(&mut deny, s(&realpath(&root.join(d))));
        }
    }
    for d in &serve {
        push(&mut deny, s(d));
    }
    if let Some(db) = r.serve_db.and_then(|d| named(d, r.user_home)) {
        let db = s(&realpath(&db));
        for x in ["", "-wal", "-shm", "-journal"] {
            push(&mut deny, format!("{db}{x}"));
        }
    }
    for root in &roots {
        let root = glob_literal(&s(root));
        for g in DENIED_COPIES {
            push(&mut deny, format!("{root}/{g}"));
        }
    }
    Built {
        dirs,
        cwd,
        codex: CodexBox { read, deny },
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::fs;

    fn home(name: &str) -> PathBuf {
        let h = fs::canonicalize(std::env::temp_dir())
            .unwrap()
            .join(format!("kith-codex-box-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&h);
        fs::create_dir_all(&h).unwrap();
        h
    }

    #[test]
    fn the_owners_huggingface_folder_is_read_only_its_tokens_unreadable_and_nothing_is_made() {
        let h = home("hf");
        let env = |k: &str| (k == "KITH_HOME").then(|| s(&h.join("kith")));
        let paths = crate::paths::paths(&h, &h.join("kernel"), &env);
        let agent = s(&h.join("kith/agents/echo"));
        fs::create_dir_all(format!("{agent}/role")).unwrap();
        let of = || {
            build(&Roots {
                paths: &paths,
                home_real: &agent,
                kernels: ["", ""],
                project_dirs: &[],
                user_home: &h,
                cwd: &agent,
                serve_dirs: &[],
                serve_db: None,
            })
        };
        let check = |cache: &Path| {
            let b = of();
            let fs = b.codex.profile(&b.dirs, false)["filesystem"].clone();
            assert_eq!(fs[s(cache)], "read");
            for token in ["token", "stored_tokens"] {
                assert_eq!(fs[s(&cache.join(token))], "none", "{token}");
            }
            // The role is still first: the agent's own folders are found from it.
            assert_eq!(b.codex.read[0], format!("{agent}/role"));
        };
        // Not there yet: judged all the same, and the launch makes nothing in the owner's home.
        check(&h.join(".cache/huggingface"));
        assert!(!h.join(".cache").exists());
        // A link (the owner's cache on another disk): the sandbox judges real paths.
        let ext = h.join("elsewhere/hf");
        fs::create_dir_all(&ext).unwrap();
        fs::create_dir_all(h.join(".cache")).unwrap();
        std::os::unix::fs::symlink(&ext, h.join(".cache/huggingface")).unwrap();
        check(&ext);
        let _ = fs::remove_dir_all(&h);
    }

    #[test]
    fn each_agents_box_has_uv_and_hf_folders_in_its_own_files_which_no_other_box_writes() {
        let h = home("uv");
        let env = |k: &str| (k == "KITH_HOME").then(|| s(&h.join("kith")));
        let paths = crate::paths::paths(&h, &h.join("kernel"), &env);
        let of = |name: &str| {
            let agent = s(&h.join("kith/agents").join(name));
            fs::create_dir_all(format!("{agent}/role")).unwrap();
            let built = build(&Roots {
                paths: &paths,
                home_real: &agent,
                kernels: ["", ""],
                project_dirs: &[],
                user_home: &h,
                cwd: &agent,
                serve_dirs: &[],
                serve_db: None,
            });
            (agent, built)
        };
        let (echo, a) = of("echo");
        let (other, b) = of("other");
        assert_eq!(
            a.codex.own_env(),
            [
                ("UV_CACHE_DIR", format!("{echo}/files/.uv/cache")),
                ("UV_TOOL_DIR", format!("{echo}/files/.uv/tools")),
                ("UV_TOOL_BIN_DIR", format!("{echo}/files/.uv/bin")),
                ("UV_PYTHON_INSTALL_DIR", format!("{echo}/files/.uv/python")),
                ("UV_PYTHON_BIN_DIR", format!("{echo}/files/.uv/bin")),
                ("HF_HOME", format!("{echo}/files/.hf")),
            ]
        );
        assert_eq!(b.codex.own_env()[0].1, format!("{other}/files/.uv/cache"));
        // Neither writes the other's: the agents folder is read-only and neither run lists the other agent's folder.
        let agents = s(&realpath(&paths.agents_real));
        for (built, theirs) in [(&a, &other), (&b, &echo)] {
            assert!(built.codex.read.contains(&agents));
            assert!(
                !built.dirs.iter().any(|d| under(theirs, d)),
                "{:?}",
                built.dirs
            );
        }
        // The launcher makes none of them, in the agent or the owner's home.
        assert!(!Path::new(&format!("{echo}/files/.uv")).exists());
        assert!(!Path::new(&format!("{echo}/files/.hf")).exists());
        assert!(!h.join(".cache/uv").exists());
        // A newline or a quote in the agent's path stays inside its flag: the wrapper reads one flag a line.
        let odd = CodexBox {
            read: vec!["/a \"b\nc/role".into()],
            deny: vec![],
        };
        let flags = odd.shell_env_flags();
        assert_eq!(flags.len(), 6);
        assert_eq!(flags.join("\n").lines().count(), 6, "{flags:?}");
        // A box whose first read is no role, or none at all, sets nothing.
        for read in [
            vec![],
            vec!["/k".to_owned(), "/a/role".to_owned()],
            vec!["/role".to_owned()],
        ] {
            let b = CodexBox { read, deny: vec![] };
            assert!(b.own_env().is_empty() && b.shell_env_flags().is_empty());
        }
        let _ = fs::remove_dir_all(&h);
    }

    /// The box of an agent `echo` under `h`, with `env` as the launch's and the names of a serve folder and database.
    fn boxed(
        h: &Path,
        env: &[(&str, PathBuf)],
        serve_dirs: &[String],
        serve_db: Option<&str>,
    ) -> CodexBox {
        let env = |k: &str| env.iter().find(|(n, _)| *n == k).map(|(_, v)| s(v));
        let paths = crate::paths::paths(h, &h.join("kernel"), &env);
        let agent = s(&h.join("kith/agents/echo"));
        fs::create_dir_all(format!("{agent}/role")).unwrap();
        let b = build(&Roots {
            paths: &paths,
            home_real: &agent,
            kernels: ["", ""],
            project_dirs: &[],
            user_home: h,
            cwd: &agent,
            serve_dirs,
            serve_db,
        });
        assert_eq!(b.codex.read[0], format!("{agent}/role"));
        b.codex
    }

    // The names are written out, not taken from the lists above, so that one dropped from a list fails here.
    const REFUSED: [&str; 8] = [
        "serve",
        "serve-main",
        "browsers",
        "accounts",
        "bridge",
        "secrets",
        "core",
        "backups",
    ];
    const COPIES: [&str; 6] = [
        "db-backup-*/**",
        "serve-backup-*/**",
        "launchd-backup-*/**",
        "plugin-config-backup-*/**",
        "rename-backup-*/**",
        "settings.json.bak*",
    ];
    const OF_SERVE: [&str; 7] = [
        "bots",
        "skills",
        "node",
        "agents",
        "cloud-sync.json",
        "bin/kith-serve",
        "channels/attachments",
    ];

    fn refused(b: &CodexBox, p: &str) {
        assert!(b.deny.iter().any(|d| d == p), "{p} in {:?}", b.deny);
    }

    fn readable(b: &CodexBox, p: &str) {
        assert!(b.read.iter().any(|r| r == p), "{p} in {:?}", b.read);
        assert!(!b.deny.iter().any(|d| d == p), "{p}");
    }

    #[test]
    fn every_kith_folder_with_a_login_is_refused_and_only_the_named_paths_of_a_serve_folder_read() {
        let h = home("deny");
        fs::create_dir_all(h.join(".kith")).unwrap();
        // There before the first box: paths take <home>/kith for the Kith folder only once it is.
        fs::create_dir_all(h.join("kith")).unwrap();
        fs::create_dir_all(h.join(".kith/accounts/codex/work")).unwrap();
        fs::write(h.join(".kith/accounts/codex/work.lock"), "").unwrap();
        // An ordinary install: the state folder, the machine folder and ~/.kith are one.
        let k = s(&h.join(".kith"));
        let b = boxed(&h, &[], &[], None);
        for d in REFUSED {
            refused(&b, &format!("{k}/{d}"));
        }
        for g in COPIES {
            refused(&b, &format!("{k}/{g}"));
        }
        // Memory, not logins.
        for d in ["index", "room-ledger", "memory.db"] {
            assert!(!b.deny.contains(&format!("{k}/{d}")), "{d}");
        }
        let in_kith: Vec<&String> = b.deny.iter().filter(|d| under(d, &k)).collect();
        assert_eq!(in_kith.len(), REFUSED.len() + COPIES.len(), "{in_kith:?}");
        // Allowed before they exist: a running agent's box must already cover the first file sent over a channel.
        assert!(!h.join(".kith/serve").exists());
        for x in OF_SERVE {
            readable(&b, &format!("{k}/serve/{x}"));
        }
        for x in ["skills", "plugins/cache"] {
            readable(&b, &format!("{k}/accounts/codex/work/{x}"));
        }
        for x in ["plugins", "plugins/data", "auth.json"] {
            assert!(
                !b.read.contains(&format!("{k}/accounts/codex/work/{x}")),
                "{x}"
            );
        }
        assert!(!b.read.iter().any(|r| r.contains("work.lock")));

        // Unset and equal to the default add nothing; relative names nothing.
        let default = s(&h.join(".kith/serve"));
        assert_eq!(
            boxed(&h, &[], &["~/.kith/serve".to_owned(), default], None),
            b
        );
        assert_eq!(
            boxed(&h, &[], &["serve-data".to_owned()], Some("serve.db")),
            b
        );
        // Elsewhere, through a link: the real folder, with the same named reads; and the database with its journals.
        fs::create_dir_all(h.join("disk/sandbox")).unwrap();
        std::os::unix::fs::symlink(h.join("disk/sandbox"), h.join("linked")).unwrap();
        let named = boxed(
            &h,
            &[],
            &[s(&h.join("linked")), "~/moved".to_owned()],
            Some("~/kept/serve.db"),
        );
        for serve in [s(&h.join("disk/sandbox")), s(&h.join("moved"))] {
            refused(&named, &serve);
            for x in OF_SERVE {
                readable(&named, &format!("{serve}/{x}"));
            }
        }
        assert!(!named.deny.contains(&s(&h.join("linked"))));
        for x in ["", "-wal", "-shm", "-journal"] {
            refused(&named, &format!("{}/kept/serve.db{x}", s(&h)));
        }
        // A run folder under `bots` stays writable in the profile, above the refused serve folder.
        let ws = format!("{k}/serve/bots/b/workspace");
        let fs_of = b.profile(std::slice::from_ref(&ws), false)["filesystem"].clone();
        assert_eq!(fs_of[&ws], "write");
        assert_eq!(fs_of[format!("{k}/serve/bots")], "read");
        assert_eq!(fs_of[format!("{k}/serve")], "none");
        let _ = fs::remove_dir_all(&h);
    }

    #[test]
    fn a_moved_state_folder_and_the_old_layout_are_covered_like_the_machine_folder() {
        let h = home("roots");
        // The old layout: no ~/.kith, so the machine folder is ~/.config/kith and the state is in the Kith folder.
        let old = boxed(&h, &[("KITH_HOME", h.join("kith"))], &[], None);
        // A moved state folder, which is then the machine folder too.
        let moved = boxed(
            &h,
            &[("KITH_HOME", h.join("kith")), ("KITH_STATE", h.join("st"))],
            &[],
            None,
        );
        for (b, roots) in [
            (&old, ["kith/state", ".config/kith", ".kith"].as_slice()),
            (&moved, ["st", ".kith"].as_slice()),
        ] {
            for root in roots {
                let root = s(&h.join(root));
                for d in REFUSED {
                    refused(b, &format!("{root}/{d}"));
                }
                for g in COPIES {
                    refused(b, &format!("{root}/{g}"));
                }
                for x in OF_SERVE {
                    readable(b, &format!("{root}/serve/{x}"));
                }
            }
        }
        let _ = fs::remove_dir_all(&h);
    }

    #[test]
    fn a_link_never_reopens_what_is_refused() {
        let h = home("links");
        let k = h.join(".kith");
        for d in [
            "accounts/claude/main",
            "accounts/codex/lnk/plugins",
            "serve/channels",
        ] {
            fs::create_dir_all(k.join(d)).unwrap();
        }
        let link = std::os::unix::fs::symlink::<&str, PathBuf>;
        // Into another account's logins, into the account's own plugin data, and into the serve folder itself.
        link("../../claude/main", k.join("accounts/codex/lnk/skills")).unwrap();
        link("data", k.join("accounts/codex/lnk/plugins/cache")).unwrap();
        link("../accounts/claude/main", k.join("serve/bots")).unwrap();
        link("token", k.join("serve/cloud-sync.json")).unwrap();
        link("..", k.join("serve/channels/attachments")).unwrap();
        let b = boxed(&h, &[], &[], None);
        let k = s(&k);
        for target in [
            "accounts/claude/main",
            "accounts/codex/lnk/plugins/data",
            "serve/token",
        ] {
            assert!(!b.read.contains(&format!("{k}/{target}")), "{target}");
        }
        for linked in [
            "accounts/codex/lnk/skills",
            "accounts/codex/lnk/plugins/cache",
            "serve/bots",
            "serve/cloud-sync.json",
            "serve/channels/attachments",
        ] {
            assert!(!b.read.contains(&format!("{k}/{linked}")), "{linked}");
        }
        readable(&b, &format!("{k}/serve/skills"));
        let _ = fs::remove_dir_all(&h);
    }

    #[test]
    fn a_path_in_a_glob_has_its_special_characters_escaped() {
        assert_eq!(glob_literal("/a b/.kith"), "/a b/.kith");
        assert_eq!(glob_literal(r"/a\b"), r"/a[\]b");
        assert_eq!(glob_literal("/a*?[1]{2}"), "/a[*][?][[]1[]][{]2[}]");
    }
}
