//! What an owner's codex run may write and read when it is a reader (`reads_others`, the default) or its role declares
//! service steps (`steps:` or `calls:` in capabilities.yaml): design 2026-12-07-sandboxed-service-steps, packages A and A2.
//!
//! A secret reaches a step's program only if no run of the agent could have rewritten that program, and no reader run may
//! hold a secret it could read out. So these runs write only the agent's own folder except `role/` (whose
//! `skills/learned` stays free, Kai's rule), the registered project folders, and tmp; they never write `role/` (the
//! `.git` in it too), `~/.kith`, the installed kernel, the package store or another agent, and cannot read the files
//! that hold secrets. Claude's runs keep their `add_dirs` and are not here. uv in the box uses folders under the agent's
//! own `files/.uv` (`CodexBox::uv_env`), never the owner's.

use std::path::Path;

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

fn push(v: &mut Vec<String>, x: String) {
    if !x.is_empty() && !v.contains(&x) {
        v.push(x);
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

    // The role stays first: `CodexBox::uv_env` finds the agent's folder from it.
    let mut read: Vec<String> = vec![];
    push(&mut read, role);
    for k in r.kernels {
        push(&mut read, s(&realpath(Path::new(k))));
    }
    for d in [&p.state_real, &p.agents_real, &p.store, &p.machine] {
        push(&mut read, s(&realpath(d)));
    }

    // Files that hold secrets: the Hermes keys, ssh and git/cloud logins, codex's own token, the login Keychain's files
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
        uh.join("Library/Keychains"),
        p.secrets.clone(),
        p.machine.join("backups"),
        p.machine.join("core"),
    ] {
        push(&mut deny, s(&realpath(&d)));
    }
    Built {
        dirs,
        cwd,
        codex: CodexBox { read, deny },
    }
}

/// The owner's `HuggingFace` cache, which a tool the agent runs (`uvx mlx_whisper`) fills: without it the box refuses the
/// write and, since the host refuses every escalation from a box connection (`pre_card`), the tool simply fails. Only this
/// one, not `~/.cache`. uv's folders are not here: uv runs code from them, so a boxed run that wrote the owner's could
/// change what later runs outside the box; it has folders of its own (`CodexBox::uv_env`). The default place, not
/// `HF_HOME`: the launch does not hold the owner's environment. Guests never get here (the box is an owner's). Created
/// when missing, since the box can't create `~/.cache`; the real path, and none that is or sits under a denied path. The
/// box carries no field for it: the renderer (`CodexBox::profile`) derives it from its own home, and only for the home
/// this box was built for (its deny list holds that home's `.hermes`), so a box built for another home never makes the
/// renderer touch this one.
pub fn cache_dirs(user_home: &Path, deny: &[String]) -> Vec<String> {
    if !deny.contains(&s(&realpath(&user_home.join(".hermes")))) {
        return vec![];
    }
    let d = user_home.join(".cache/huggingface");
    if std::fs::create_dir_all(&d).is_err() {
        return vec![];
    }
    let real = s(&realpath(&d));
    if deny.iter().any(|x| under(&real, x)) {
        return vec![];
    }
    vec![real]
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::fs;

    fn home(name: &str) -> std::path::PathBuf {
        let h = fs::canonicalize(std::env::temp_dir())
            .unwrap()
            .join(format!("kith-codex-box-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&h);
        fs::create_dir_all(&h).unwrap();
        h
    }

    #[test]
    fn the_owners_huggingface_cache_is_writable_and_made_and_its_uv_folders_are_not() {
        let h = home("make");
        let w = cache_dirs(&h, &[s(&h.join(".hermes"))]);
        assert_eq!(w, [s(&h.join(".cache/huggingface"))]);
        assert!(h.join(".cache/huggingface").is_dir());
        assert!(!h.join(".cache/uv").exists());
        // No uv folder of the owner's is in a box profile at all.
        let b = CodexBox {
            read: vec![s(&h.join("agents/echo/role"))],
            deny: vec![s(&h.join(".hermes"))],
        };
        let p = b.profile_in(&[s(&h.join("agents/echo"))], false, Some(&h));
        for rel in [".cache/uv", "Library/Caches/uv", ".local/share/uv"] {
            assert!(p["filesystem"].get(s(&h.join(rel))).is_none(), "{rel}");
        }
        // Not the whole `~/.cache`, and nothing else in it.
        assert!(!w.contains(&s(&h.join(".cache"))));
        let _ = fs::remove_dir_all(&h);
    }

    #[test]
    fn a_cache_that_is_a_link_is_the_real_path_and_a_denied_one_is_left_out() {
        let h = home("link");
        let ext = h.join("elsewhere/hf");
        fs::create_dir_all(&ext).unwrap();
        fs::create_dir_all(h.join(".cache")).unwrap();
        std::os::unix::fs::symlink(&ext, h.join(".cache/huggingface")).unwrap();
        let hermes = s(&h.join(".hermes"));
        assert_eq!(cache_dirs(&h, std::slice::from_ref(&hermes)), [s(&ext)]);
        // The secret deny list wins over the cache.
        let deny = [hermes, s(&h.join("elsewhere"))];
        assert_eq!(cache_dirs(&h, &deny).len(), 0);
        let _ = fs::remove_dir_all(&h);
    }

    #[test]
    fn the_profile_writes_the_caches_apart_from_the_run_folders_and_denies_still_win() {
        let h = home("profile");
        let cache = s(&h.join(".cache/huggingface"));
        let hermes = s(&h.join(".hermes"));
        let b = CodexBox {
            read: vec!["/r".into()],
            deny: vec![hermes.clone()],
        };
        let p = b.profile_in(&["/a".into()], false, Some(&h));
        assert_eq!(p["filesystem"]["/a"], "write");
        assert_eq!(p["filesystem"][&cache], "write");
        assert_eq!(p["filesystem"]["/r"], "read");
        // A cache under a denied path is not written, and the deny wins.
        let denied = CodexBox {
            read: vec![],
            deny: vec![hermes, cache.clone()],
        };
        let p = denied.profile_in(&[], false, Some(&h));
        assert_eq!(p["filesystem"][&cache], "none");
        // No home, or a box built for another one: no caches, no directories made.
        let none = b.profile_in(&["/a".into()], false, None);
        assert_eq!(none["filesystem"].as_object().unwrap().len(), 3);
        let other = home("other");
        let p = b.profile_in(&[], false, Some(&other));
        assert!(!other.join(".cache").exists());
        assert_eq!(p["filesystem"].as_object().unwrap().len(), 2);
        // The box's JSON is what it was.
        assert_eq!(CodexBox::from_env(&b.to_env()).unwrap(), b);
        let _ = fs::remove_dir_all(&h);
        let _ = fs::remove_dir_all(&other);
    }

    #[test]
    fn each_agents_box_has_uv_folders_in_its_own_files_which_no_other_box_writes() {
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
            });
            (agent, built)
        };
        let (echo, a) = of("echo");
        let (other, b) = of("other");
        assert_eq!(
            a.codex.uv_env(),
            [
                ("UV_CACHE_DIR", format!("{echo}/files/.uv/cache")),
                ("UV_TOOL_DIR", format!("{echo}/files/.uv/tools")),
                ("UV_TOOL_BIN_DIR", format!("{echo}/files/.uv/bin")),
                ("UV_PYTHON_INSTALL_DIR", format!("{echo}/files/.uv/python")),
                ("UV_PYTHON_BIN_DIR", format!("{echo}/files/.uv/bin")),
            ]
        );
        assert_eq!(b.codex.uv_env()[0].1, format!("{other}/files/.uv/cache"));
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
        // The launcher makes no uv folder, in the agent or the owner's home.
        assert!(!Path::new(&format!("{echo}/files/.uv")).exists());
        assert!(!h.join(".cache/uv").exists());
        // A newline or a quote in the agent's path stays inside its flag: the wrapper reads one flag a line.
        let odd = CodexBox {
            read: vec!["/a \"b\nc/role".into()],
            deny: vec![],
        };
        let flags = odd.shell_env_flags();
        assert_eq!(flags.len(), 5);
        assert_eq!(flags.join("\n").lines().count(), 5, "{flags:?}");
        // A box whose first read is no role, or none at all, sets nothing.
        for read in [
            vec![],
            vec!["/k".to_owned(), "/a/role".to_owned()],
            vec!["/role".to_owned()],
        ] {
            let b = CodexBox { read, deny: vec![] };
            assert!(b.uv_env().is_empty() && b.shell_env_flags().is_empty());
        }
        let _ = fs::remove_dir_all(&h);
    }
}
