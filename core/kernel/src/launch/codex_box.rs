//! What an owner's codex run may write and read when it is a reader (`reads_others`, the default) or its role declares
//! service steps (`steps:` or `calls:` in capabilities.yaml): design 2026-12-07-sandboxed-service-steps, packages A and A2.
//!
//! A secret reaches a step's program only if no run of the agent could have rewritten that program, and no reader run may
//! hold a secret it could read out. So these runs write only the agent's own folder except `role/` (whose
//! `skills/learned` stays free, Kai's rule), the registered project folders, and tmp; they never write `role/` (the
//! `.git` in it too), `~/.kith`, the installed kernel, the package store or another agent, and cannot read the files
//! that hold secrets. Claude's runs keep their `add_dirs` and are not here. uv in the box uses folders under the agent's
//! own `files/.uv`, and `HuggingFace` tools its `files/.hf` (`CodexBox::own_env`), never the owner's.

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
}
