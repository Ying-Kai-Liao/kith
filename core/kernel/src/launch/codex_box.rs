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

/// The owner's uv and `HuggingFace` caches, which a tool the agent runs (`uvx yt-dlp`, `uvx mlx_whisper`) fills: without
/// them the box refuses the write and, since the host refuses every escalation from a box connection (`pre_card`), the
/// tool simply fails. Only these two, not `~/.cache`. The default places, not `UV_CACHE_DIR`/`HF_HOME`: the launch
/// does not hold the owner's environment. Guests never get here (the box is an owner's), and their own cache stays in
/// their workspace (`kernel/lib/guest-env.sh`). Created when missing, since the box can't create `~/.cache`; real
/// paths, and none that is or sits under a denied path. The box carries no field for them: the renderer
/// (`CodexBox::profile`) derives them from its own home, and only for the home this box was built for (its deny list
/// holds that home's `.hermes`), so a box built for another home never makes the renderer touch this one.
pub fn cache_dirs(user_home: &Path, deny: &[String]) -> Vec<String> {
    let mut v = vec![];
    if !deny.contains(&s(&realpath(&user_home.join(".hermes")))) {
        return v;
    }
    for rel in [".cache/uv", ".cache/huggingface"] {
        let d = user_home.join(rel);
        if std::fs::create_dir_all(&d).is_err() {
            continue;
        }
        let real = s(&realpath(&d));
        if !deny.iter().any(|x| under(&real, x)) {
            push(&mut v, real);
        }
    }
    v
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
    fn the_owners_uv_and_huggingface_caches_are_writable_and_made_when_missing() {
        let h = home("make");
        let w = cache_dirs(&h, &[s(&h.join(".hermes"))]);
        assert_eq!(
            w,
            [s(&h.join(".cache/uv")), s(&h.join(".cache/huggingface"))]
        );
        assert!(h.join(".cache/uv").is_dir());
        // Not the whole `~/.cache`, and nothing else in it.
        assert!(!w.contains(&s(&h.join(".cache"))));
        let _ = fs::remove_dir_all(&h);
    }

    #[test]
    fn a_cache_that_is_a_link_is_the_real_path_and_a_denied_one_is_left_out() {
        let h = home("link");
        let ext = h.join("elsewhere/uv");
        fs::create_dir_all(&ext).unwrap();
        fs::create_dir_all(h.join(".cache")).unwrap();
        std::os::unix::fs::symlink(&ext, h.join(".cache/uv")).unwrap();
        let hermes = s(&h.join(".hermes"));
        assert!(cache_dirs(&h, std::slice::from_ref(&hermes)).contains(&s(&ext)));
        // The secret deny list wins over the cache.
        let deny = [hermes, s(&h.join("elsewhere"))];
        let w = cache_dirs(&h, &deny);
        assert_eq!(w, [s(&h.join(".cache/huggingface"))]);
        let _ = fs::remove_dir_all(&h);
    }

    #[test]
    fn the_profile_writes_the_caches_apart_from_the_run_folders_and_denies_still_win() {
        let h = home("profile");
        let cache = s(&h.join(".cache/uv"));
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
}
