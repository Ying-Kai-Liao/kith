//! What an owner's codex run may write and read when it is a reader (`reads_others`, the default) or its role declares
//! service steps (`steps:` or `calls:` in capabilities.yaml): design 2026-12-07-sandboxed-service-steps, packages A and A2.
//!
//! A secret reaches a step's program only if no run of the agent could have rewritten that program, and no reader run may
//! hold a secret it could read out. So these runs write only the agent's own folder except `role/` (whose
//! `skills/learned` stays free, Kai's rule), the registered project folders, and tmp; they never write `role/` (the
//! `.git` in it too), `~/.kith`, the installed kernel, the package store or another agent, and cannot read the files
//! that hold secrets. Claude's runs keep their `add_dirs` and are not here.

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
