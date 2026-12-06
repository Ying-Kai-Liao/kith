//! `kith self`: an agent changes its own package through one kernel step (design: architect's
//! `designs/2026-12-01-self-edit/design.md`, agreed 2026-12-01, model-checked 2026-12-06).
//!
//! The run edits a copy of its role's HEAD (`begin`), then `apply` sorts the edit into a class (Instructions, Code,
//! Reach, learned), checks it and lands it as one commit under a lock:
//! - the lock is one `flock` per role per Mac, outside the tree (`<life>/.self.lock`), taken by the verb, by recovery and by
//!   resolve's commit; resolve never waits on it.
//! - checks, all under the lock: (a) HEAD holds, on every path the edit changes, what the edit was made from; (b) the
//!   working tree and the index hold the same (Kai isn't mid-edit there); (c) `problems()` passes on HEAD + the edit.
//! - the commit is built from HEAD's tree plus only the edit's paths (a scratch index; never `git add -A`). A journal
//!   (`<life>/.self.journal`) is written, then the files (each one only if it still holds HEAD's content), then the
//!   branch moves with a compare-and-swap, then the index entries of those paths. Any miss puts back what was written;
//!   a put back that does not finish keeps the journal, marked `back`.
//! - recovery, by the next lock holder (resolve too, when the lock is free), finishes or rolls back an apply that crashed,
//!   and only rolls back a `back` journal (`recover`).
//!
//! Undo is an edit like any other: it puts back exactly what one applied edit changed, refused if those paths changed since.

// Unix only, as the `self-edit` and `self-sync` modules are (lib.rs MODULES): Windows does not serve `kith self`.
#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests;

pub mod cli;
pub mod sync;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use fs2::FileExt as _;
use serde::{Deserialize, Serialize};

use super::git::run;
use super::{Ctx, SKIP, STATE};

/// A refusal or a failure, in words for the run.
pub type Res<T> = Result<T, String>;

/// The file `begin` leaves at the top of a copy: which agent and which commit the copy was made from.
pub const MARKER: &str = ".kith-self";
const LOCK: &str = ".self.lock";
const JOURNAL: &str = ".self.journal";
/// How long the verb waits for the lock (resolve never waits).
pub const LOCK_WAIT: Duration = Duration::from_secs(60);
const GIT_LIMIT: Duration = Duration::from_secs(120);

/// One file as git holds it: the blob and its mode (`100644`, `100755`, `120000`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Blob {
    pub oid: String,
    pub mode: String,
}

/// What a path holds: nothing, or a blob.
pub type State = Option<Blob>;

/// One path of an edit, relative to the role folder (`/` between names).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    pub from: State,
    pub to: State,
}

/// What the edit's files do, from least to most reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// `skills/learned/`: free, as a direct write is.
    Learned,
    /// `agent.md`'s body, `skills/**/*.md`, `README.md`: applies at once.
    Instructions,
    /// `tools/**`, any other file: a card with the diff, applied on yes.
    Code,
    /// settings, capabilities, MCP, services, dot files, `agent.md`'s frontmatter: refused.
    Reach,
}

impl Class {
    pub fn word(self) -> &'static str {
        match self {
            Class::Learned => "learned",
            Class::Instructions => "instructions",
            Class::Code => "code",
            Class::Reach => "reach",
        }
    }
}

/// An agent's role as one git history: where the package is inside its repo and which branch it is on.
pub struct Role {
    pub agent: String,
    /// The package folder.
    pub home: PathBuf,
    /// The repo's work tree.
    pub top: PathBuf,
    /// The package inside the repo: `""` or `a/b/`.
    pub prefix: String,
    /// The branch HEAD names, `refs/heads/...`.
    pub branch: String,
    /// Where the agent's life is: the lock and the journal live here, outside the tree.
    pub life: PathBuf,
}

/// What `apply` did.
#[derive(Debug)]
pub struct Applied {
    pub commit: String,
    pub parent: String,
    /// Set when something was left for the next lock holder (the index entries).
    pub note: String,
}

fn git_cmd(top: &Path, index: Option<&Path>) -> Command {
    let mut c = Command::new("git");
    c.arg("-C")
        .arg(top)
        .args([
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    if let Some(i) = index {
        c.env("GIT_INDEX_FILE", i);
    }
    c
}

/// `git -C top args`, its stdout, or why it failed.
fn git_at(top: &Path, index: Option<&Path>, args: &[&str]) -> Res<String> {
    let mut c = git_cmd(top, index);
    c.args(args);
    let ran = run(c, GIT_LIMIT).map_err(|e| format!("git {}: {e}", args.join(" ")))?;
    if ran.code != 0 {
        return Err(format!(
            "git {} failed: {}",
            args.join(" "),
            ran.stderr.trim()
        ));
    }
    Ok(ran.stdout)
}

/// Whether `git -C top args` exits 0.
fn git_ok(top: &Path, args: &[&str]) -> Res<bool> {
    let mut c = git_cmd(top, None);
    c.args(args);
    Ok(run(c, GIT_LIMIT)
        .map_err(|e| format!("git {}: {e}", args.join(" ")))?
        .code
        == 0)
}

/// A blob's bytes.
fn blob_bytes(top: &Path, oid: &str) -> Res<Vec<u8>> {
    let out = git_cmd(top, None)
        .args(["cat-file", "blob", oid])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("git cat-file: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git cat-file blob {oid} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

/// The git id of a blob holding `data` (the repo is checked to use SHA-1 ids).
fn blob_id(data: &[u8]) -> String {
    let mut all = format!("blob {}\0", data.len()).into_bytes();
    all.extend_from_slice(data);
    super::sha1::hex(&all)
}

fn exec_bit(m: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        m.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = m;
        false
    }
}

fn write_link(target: &[u8], at: &Path) -> Res<()> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        std::os::unix::fs::symlink(std::ffi::OsStr::from_bytes(target), at)
            .map_err(|e| format!("{}: {e}", at.display()))
    }
    #[cfg(not(unix))]
    {
        let _ = (target, at);
        Err("links are not written on this system".to_owned())
    }
}

/// What a file on disk holds, as git would see it. A folder where a file should be is a blob of its own kind, so it never
/// equals any state an edit names.
pub fn disk_state(p: &Path) -> Res<State> {
    let Ok(m) = fs::symlink_metadata(p) else {
        return Ok(None);
    };
    if m.file_type().is_symlink() {
        let target = fs::read_link(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let bytes = target.as_os_str().as_encoded_bytes().to_vec();
        return Ok(Some(Blob {
            oid: blob_id(&bytes),
            mode: "120000".to_owned(),
        }));
    }
    if m.is_dir() {
        return Ok(Some(Blob {
            oid: String::new(),
            mode: "040000".to_owned(),
        }));
    }
    let data = fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(Some(Blob {
        oid: blob_id(&data),
        mode: if exec_bit(&m) { "100755" } else { "100644" }.to_owned(),
    }))
}

/// Whether a path of the package is one the package leaves out (live state at the top, noise anywhere): an edit never
/// touches it, as a snapshot never holds it.
fn left_out(path: &str) -> bool {
    let mut parts = path.split('/');
    let first = parts.next().unwrap_or_default();
    STATE.contains(&first)
        || SKIP.contains(&first)
        || first == MARKER
        || parts.any(|p| SKIP.contains(&p))
}

/// A top-level `edits_agents: true` line (a comment after it is fine; an indented or quoted one is not a declaration).
fn declares_edits_agents(capabilities: &str) -> bool {
    capabilities.lines().any(|l| {
        l.strip_prefix("edits_agents:")
            .is_some_and(|v| v.split('#').next().unwrap_or_default().trim() == "true")
    })
}

impl Role {
    /// The role of an installed agent that has a history of its own (on a branch, SHA-1 ids).
    pub fn open(ctx: &Ctx, agent: &str) -> Res<Role> {
        let home = super::agent_home(ctx, agent).map_err(|e| e.msg)?;
        if !super::git::owned(ctx, &home).unwrap_or(false) {
            return Err(format!(
                "{agent}'s package has no git history of its own in the agents folder: kith self has nothing to commit to"
            ));
        }
        let top = PathBuf::from(git_at(&home, None, &["rev-parse", "--show-toplevel"])?.trim());
        let prefix = git_at(&home, None, &["rev-parse", "--show-prefix"])?
            .trim()
            .to_owned();
        let format = git_at(&home, None, &["rev-parse", "--show-object-format"])
            .unwrap_or_else(|_| "sha1".to_owned());
        if format.trim() != "sha1" {
            return Err(format!(
                "{agent}'s repo uses {} ids; kith self knows SHA-1 repos only",
                format.trim()
            ));
        }
        let branch = git_at(&home, None, &["symbolic-ref", "-q", "HEAD"])
            .map_err(|_| {
                format!(
                    "{agent}'s role is not on a branch (detached HEAD): kith self won't move it"
                )
            })?
            .trim()
            .to_owned();
        Ok(Role {
            agent: agent.to_owned(),
            home,
            top,
            prefix,
            branch,
            life: super::life(ctx, agent),
        })
    }

    fn full(&self, path: &str) -> String {
        format!("{}{path}", self.prefix)
    }

    /// The commit the branch is at.
    pub fn head(&self) -> Res<String> {
        let spec = format!("{}^{{commit}}", self.branch);
        Ok(
            git_at(&self.top, None, &["rev-parse", "--verify", "-q", &spec])
                .map_err(|_| format!("{} has no commit yet", self.branch))?
                .trim()
                .to_owned(),
        )
    }

    /// Does this agent's committed `capabilities.yaml` declare `edits_agents: true` (builder)? Read from HEAD, so a
    /// working-tree edit nobody committed grants nothing; the file is Reach, so no apply can add the line.
    pub fn edits_agents(&self) -> bool {
        let Ok(head) = self.head() else {
            return false;
        };
        let spec = format!("{head}:{}", self.full("capabilities.yaml"));
        git_at(&self.top, None, &["show", &spec]).is_ok_and(|t| declares_edits_agents(&t))
    }

    /// `commit:prefix`, the package's tree in a commit.
    fn tree_spec(&self, commit: &str) -> String {
        format!("{commit}:{}", self.prefix.trim_end_matches('/'))
    }

    /// Every file of the package at `commit`: `{path: blob}`, paths relative to the package.
    pub fn files_at(&self, commit: &str) -> Res<BTreeMap<String, Blob>> {
        let out = git_at(
            &self.top,
            None,
            &["ls-tree", "-r", "-z", &self.tree_spec(commit)],
        )?;
        Ok(parse_ls(&out, "")
            .into_iter()
            .filter(|(p, _)| !left_out(p))
            .collect())
    }

    /// What each of `paths` holds at `commit`.
    pub fn states_at(&self, commit: &str, paths: &[&str]) -> Res<BTreeMap<String, State>> {
        let mut args = vec!["ls-tree", "-r", "-z", commit, "--"];
        let full: Vec<String> = paths.iter().map(|p| self.full(p)).collect();
        args.extend(full.iter().map(String::as_str));
        let found = parse_ls(&git_at(&self.top, None, &args)?, &self.prefix);
        Ok(paths
            .iter()
            .map(|p| ((*p).to_owned(), found.get(*p).cloned()))
            .collect())
    }

    /// What each of `paths` holds in the repo's own index (stage 0; a conflicted entry is a value of its own).
    fn index_states(&self, paths: &[&str]) -> Res<BTreeMap<String, State>> {
        let mut args = vec!["ls-files", "-s", "-z", "--"];
        let full: Vec<String> = paths.iter().map(|p| self.full(p)).collect();
        args.extend(full.iter().map(String::as_str));
        let out = git_at(&self.top, None, &args)?;
        let mut found: BTreeMap<String, State> = BTreeMap::new();
        for rec in out.split('\0').filter(|r| !r.is_empty()) {
            let Some((meta, path)) = rec.split_once('\t') else {
                continue;
            };
            let Some(rel) = path.strip_prefix(&self.prefix) else {
                continue;
            };
            let mut w = meta.split(' ');
            let (mode, oid, stage) = (w.next(), w.next(), w.next());
            let blob = Blob {
                oid: oid.unwrap_or_default().to_owned(),
                mode: if stage == Some("0") {
                    mode.unwrap_or_default().to_owned()
                } else {
                    "conflict".to_owned()
                },
            };
            found.insert(rel.to_owned(), Some(blob));
        }
        Ok(paths
            .iter()
            .map(|p| ((*p).to_owned(), found.get(*p).cloned().flatten()))
            .collect())
    }

    /// What `path` holds in the working tree.
    pub fn work_state(&self, path: &str) -> Res<State> {
        disk_state(&self.home.join(path))
    }

    /// Writes `state` at `path` under `root` (a blob's bytes and mode, or no file), through a temporary file and a rename.
    fn put(&self, root: &Path, path: &str, state: &State) -> Res<()> {
        #[cfg(all(test, unix))]
        tests::ON_PUT.with_borrow_mut(|f| f.as_mut().map_or(Ok(()), |f| f(path, state)))?;
        let dest = root.join(path);
        let Some(blob) = state else {
            match fs::remove_file(&dest) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("{}: {e}", dest.display())),
            }
            // git keeps no empty folders: neither does an edit that removed a folder's last file
            let mut dir = dest.parent();
            while let Some(d) = dir.filter(|d| d.starts_with(root) && *d != root) {
                if fs::remove_dir(d).is_err() {
                    break;
                }
                dir = d.parent();
            }
            return Ok(());
        };
        let data = blob_bytes(&self.top, &blob.oid)?;
        let parent = dest.parent().unwrap_or(root);
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        let tmp = parent.join(format!(
            ".{}.kith-self-{}",
            super::name_of(&dest),
            std::process::id()
        ));
        let _ = fs::remove_file(&tmp);
        if blob.mode == "120000" {
            write_link(&data, &tmp)?;
        } else {
            let mut f = fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
            f.write_all(&data)
                .and_then(|()| f.sync_all())
                .map_err(|e| format!("{}: {e}", tmp.display()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mode = if blob.mode == "100755" { 0o755 } else { 0o644 };
                fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))
                    .map_err(|e| format!("{}: {e}", tmp.display()))?;
            }
        }
        fs::rename(&tmp, &dest).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("{}: {e}", dest.display())
        })
    }

    /// Writes the package's tree at `commit` into `dest` (from a scratch index, so git's own index is never touched).
    pub fn checkout(&self, commit: &str, dest: &Path) -> Res<()> {
        fs::create_dir_all(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        let index = scratch_file(&self.life, "index");
        let done = (|| {
            git_at(
                &self.top,
                Some(&index),
                &["read-tree", &self.tree_spec(commit)],
            )?;
            let prefix = format!("--prefix={}/", dest.display());
            git_at(
                &self.top,
                Some(&index),
                &["checkout-index", "-a", "-f", &prefix],
            )?;
            Ok(())
        })();
        let _ = fs::remove_file(&index);
        done
    }

    /// The tree of `base` with only `changes` put in (a scratch index; the repo's own index is never touched).
    pub fn tree_with(&self, base: &str, changes: &[Change]) -> Res<String> {
        let index = scratch_file(&self.life, "index");
        let done = (|| {
            git_at(&self.top, Some(&index), &["read-tree", base])?;
            let mut add: Vec<String> = vec!["update-index".to_owned(), "--add".to_owned()];
            let mut gone: Vec<String> = vec![
                "update-index".to_owned(),
                "--force-remove".to_owned(),
                "--".to_owned(),
            ];
            for c in changes {
                match &c.to {
                    Some(b) => {
                        add.push("--cacheinfo".to_owned());
                        add.push(format!("{},{},{}", b.mode, b.oid, self.full(&c.path)));
                    }
                    None => gone.push(self.full(&c.path)),
                }
            }
            if add.len() > 2 {
                git_at(&self.top, Some(&index), &as_strs(&add))?;
            }
            if gone.len() > 3 {
                git_at(&self.top, Some(&index), &as_strs(&gone))?;
            }
            Ok(git_at(&self.top, Some(&index), &["write-tree"])?
                .trim()
                .to_owned())
        })();
        let _ = fs::remove_file(&index);
        done
    }

    /// The diff from `old` (a commit) to `new` (a commit or a tree), paths relative to the package.
    pub fn diff(&self, old: &str, new: &str) -> Res<String> {
        self.diff_of(old, new, None)
    }

    /// [`Role::diff`] of only `paths` (package-relative).
    pub fn diff_of(&self, old: &str, new: &str, paths: Option<&[&str]>) -> Res<String> {
        if paths.is_some_and(<[&str]>::is_empty) {
            return Ok(String::new());
        }
        let relative = format!("--relative={}", self.prefix);
        let mut args = vec!["diff", "--no-ext-diff", "--no-color", "--no-renames"];
        if !self.prefix.is_empty() {
            args.push(&relative);
        }
        args.extend([old, new]);
        let specs: Vec<String> = paths
            .unwrap_or_default()
            .iter()
            .map(|p| format!(":(top,literal){}", self.full(p)))
            .collect();
        if paths.is_some() {
            args.push("--");
            args.extend(as_strs(&specs));
        }
        git_at(&self.top, None, &args)
    }

    /// The paths of the edit `problems()` would see the package fail on, with `changes` put on HEAD (in a scratch copy named
    /// as the package is, so the checks that read the agent's name read the same one).
    fn problems_with(&self, ctx: &Ctx, head: &str, changes: &[Change]) -> Res<Vec<String>> {
        let scratch = scratch_dir(&format!("kith-self-check-{}", self.agent));
        let pkg = if super::name_of(&self.home) == "role" {
            scratch.join(&self.agent).join("role")
        } else {
            scratch.join(&self.agent)
        };
        let done = (|| {
            self.checkout(head, &pkg)?;
            for c in changes {
                self.put(&pkg, &c.path, &c.to)?;
            }
            // a package the checks can't even read (no agent.md) fails them
            Ok(super::problems::problems(ctx, &pkg).unwrap_or_else(|e| vec![e.msg]))
        })();
        let _ = fs::remove_dir_all(&scratch);
        done
    }

    fn journal_path(&self) -> PathBuf {
        self.life.join(JOURNAL)
    }
}

fn as_strs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

/// `ls-tree -z` records as `{path without prefix: blob}`; entries that are not blobs (a submodule) are left out.
fn parse_ls(out: &str, prefix: &str) -> BTreeMap<String, Blob> {
    let mut found = BTreeMap::new();
    for rec in out.split('\0').filter(|r| !r.is_empty()) {
        let Some((meta, path)) = rec.split_once('\t') else {
            continue;
        };
        let mut w = meta.split(' ');
        let (Some(mode), Some(kind), Some(oid)) = (w.next(), w.next(), w.next()) else {
            continue;
        };
        if kind != "blob" {
            continue;
        }
        if let Some(rel) = path.strip_prefix(prefix) {
            found.insert(
                rel.to_owned(),
                Blob {
                    oid: oid.to_owned(),
                    mode: mode.to_owned(),
                },
            );
        }
    }
    found
}

/// A file name in `dir` no other process uses.
fn scratch_file(dir: &Path, what: &str) -> PathBuf {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    dir.join(format!(".self.{what}.{}.{n}", std::process::id()))
}

/// A new folder under the system's temporary folder.
pub fn scratch_dir(stem: &str) -> PathBuf {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!("{stem}-{}-{n}", std::process::id()))
}

// ---------------------------------------------------------------------------------------------------------------------
// The edit: what a copy changed, and its class.

/// Every file of a copy: `{path: state}`, leaving out what a package leaves out and the copy's marker.
fn copy_files(dir: &Path) -> Res<BTreeMap<String, State>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, State>) -> Res<()> {
        let rd = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for e in rd.flatten() {
            let p = e.path();
            let rel = p
                .strip_prefix(root)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            if left_out(&rel) {
                continue;
            }
            let is_dir = fs::symlink_metadata(&p).is_ok_and(|m| m.is_dir());
            if is_dir {
                walk(root, &p, out)?;
            } else {
                out.insert(rel, disk_state(&p)?);
            }
        }
        Ok(())
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out)?;
    Ok(out)
}

/// What a copy in `dir` changed against the package at `base`. New file contents are written into the repo's objects
/// (as loose objects, which nothing refers to until a commit does).
pub fn changes_in_copy(role: &Role, base: &str, dir: &Path) -> Res<Vec<Change>> {
    let before = role.files_at(base)?;
    let after = copy_files(dir)?;
    let paths: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    let mut changes = vec![];
    for p in paths {
        let from = before.get(p).cloned();
        let to = after.get(p).cloned().flatten();
        if from != to {
            changes.push(Change {
                path: p.clone(),
                from,
                to,
            });
        }
    }
    // the new contents go into the object store, so the commit and the file writes read them from git
    let files: Vec<String> = changes
        .iter()
        .filter(|c| c.to.as_ref().is_some_and(|b| b.mode != "120000"))
        .map(|c| dir.join(&c.path).to_string_lossy().into_owned())
        .collect();
    if !files.is_empty() {
        let mut args = vec!["hash-object", "-w", "--no-filters", "--"];
        args.extend(files.iter().map(String::as_str));
        git_at(&role.top, None, &args)?;
    }
    Ok(changes)
}

/// The commit on `head`'s history that sync made by replaying the edit `old` (a full or short id), if there is one.
fn replayed_as(role: &Role, old: &str, head: &str) -> Res<Option<String>> {
    if old.len() < 4 || !old.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(None);
    }
    let pattern = format!("^{REPLAYED}: {old}");
    let out = git_at(
        &role.top,
        None,
        &["log", "-1", "--format=%H", "-E", "--grep", &pattern, head],
    )?;
    Ok(Some(out.trim().to_owned()).filter(|c| !c.is_empty()))
}

/// The trailer of a commit sync replayed onto origin's: the commit it was before (the id the Feed and the run were told).
pub const REPLAYED: &str = "Kith-Replayed-From";

/// What one applied edit changed, the other way round: its Undo. Only a commit `kith self` made for this agent, on the
/// branch's history, with one parent.
pub fn changes_to_undo(role: &Role, commit: &str) -> Res<(String, Vec<Change>)> {
    let spec = format!("{commit}^{{commit}}");
    let known = git_at(&role.top, None, &["rev-parse", "--verify", "-q", &spec])
        .ok()
        .map(|c| c.trim().to_owned());
    let head = role.head()?;
    let on_branch = match &known {
        Some(c) => git_ok(&role.top, &["merge-base", "--is-ancestor", c, &head])?,
        None => false,
    };
    let full = if on_branch {
        known.unwrap_or_default()
    } else if let Some(now) = replayed_as(role, known.as_deref().unwrap_or(commit), &head)? {
        // sync replayed the edit onto another Mac's commits: it has new ids, and the old one is in its trailer
        now
    } else if known.is_some() {
        return Err(format!("{commit} is not on {}", role.branch));
    } else {
        return Err(format!("no commit {commit} in {}'s history", role.agent));
    };
    let parents = git_at(
        &role.top,
        None,
        &["rev-list", "--parents", "-n", "1", &full],
    )?;
    let parents: Vec<&str> = parents.split_whitespace().skip(1).collect();
    let [parent] = parents[..] else {
        return Err(format!(
            "{commit} is not a single edit (it has {} parents)",
            parents.len()
        ));
    };
    let body = git_at(&role.top, None, &["log", "-1", "--format=%B", &full])?;
    if !body
        .lines()
        .any(|l| l.trim() == format!("Kith-Self-Edit: {}", role.agent))
    {
        return Err(format!(
            "{commit} is not an edit kith self made for {}: undo only takes those",
            role.agent
        ));
    }
    let mut args = vec![
        "diff-tree",
        "-r",
        "-z",
        "--no-renames",
        "--raw",
        parent,
        &full,
        "--",
    ];
    let scope = role.prefix.trim_end_matches('/').to_owned();
    if !scope.is_empty() {
        args.push(&scope);
    }
    let out = git_at(&role.top, None, &args)?;
    let mut changes = vec![];
    let mut recs = out.split('\0').filter(|r| !r.is_empty());
    while let (Some(meta), Some(path)) = (recs.next(), recs.next()) {
        let w: Vec<&str> = meta.trim_start_matches(':').split(' ').collect();
        let [old_mode, new_mode, old_oid, new_oid, ..] = w[..] else {
            continue;
        };
        let Some(rel) = path.strip_prefix(&role.prefix) else {
            continue;
        };
        let state = |mode: &str, oid: &str| {
            (mode != "000000").then(|| Blob {
                oid: oid.to_owned(),
                mode: mode.to_owned(),
            })
        };
        changes.push(Change {
            path: rel.to_owned(),
            from: state(new_mode, new_oid),
            to: state(old_mode, old_oid),
        });
    }
    if changes.is_empty() {
        return Err(format!(
            "{commit} changed nothing in {}'s package",
            role.agent
        ));
    }
    Ok((full, changes))
}

const REACH_TOP: [&str; 4] = [
    "settings.json",
    "capabilities.yaml",
    "mcp.json",
    "skills.json",
];

/// The class of one changed path (`agent.md`'s frontmatter is read from both sides).
pub fn class_of(role: &Role, c: &Change) -> Res<Class> {
    let p = c.path.as_str();
    let link = |s: &State| s.as_ref().is_some_and(|b| b.mode == "120000");
    let exec = c.to.as_ref().is_some_and(|b| b.mode == "100755");
    if p.split('/').any(|part| part.starts_with('.'))
        || REACH_TOP.contains(&p)
        || p.starts_with("services/")
        || link(&c.from)
        || link(&c.to)
    {
        return Ok(Class::Reach);
    }
    if p.starts_with("skills/learned/") {
        return Ok(Class::Learned);
    }
    if p == "agent.md" {
        let (Some(from), Some(to)) = (&c.from, &c.to) else {
            return Ok(Class::Reach);
        };
        let text = |b: &Blob| blob_bytes(&role.top, &b.oid).map(|d| String::from_utf8(d).ok());
        let (Some(a), Some(b)) = (text(from)?, text(to)?) else {
            return Ok(Class::Reach);
        };
        let (Some(fa), Some(fb)) = (launch_front(&a), launch_front(&b)) else {
            return Ok(Class::Reach);
        };
        if fa != fb || from.mode != to.mode {
            return Ok(Class::Reach);
        }
        return Ok(Class::Instructions);
    }
    // Exactly `.md`, as the skill loader reads them: any other spelling stays Code, the stricter class.
    #[allow(clippy::case_sensitive_file_extension_comparisons)]
    let words = p == "README.md" || (p.starts_with("skills/") && p.ends_with(".md"));
    Ok(if words && !exec {
        Class::Instructions
    } else {
        Class::Code
    })
}

/// `agent.md`'s frontmatter lines as every reader of it at launch sees them (none when there is none), or `None` when they
/// could disagree on where it starts or ends. The readers: `launch/assemble.rs` `field()` and `launch/prompt.rs` `body()`
/// (first line exactly `---`, up to the next line exactly `---`, else to the end), `launch/facets.rs` `split_frontmatter`
/// (lines that trim to `---`, the end within 60 lines) and `pkg/text.rs` `split` (up to the first line that starts with
/// `---`). They agree when no line before the end starts with `---` or trims to it without being exactly `---`, and the
/// end exists.
fn launch_front(text: &str) -> Option<Vec<&str>> {
    let fence = |l: &str| l.starts_with("---") || l.trim() == "---";
    let lines: Vec<&str> = text.split('\n').collect();
    if lines[0] != "---" {
        return (!fence(lines[0])).then(Vec::new);
    }
    let end = lines.iter().skip(1).position(|l| fence(l))? + 1;
    (lines[end] == "---").then(|| lines[1..end].to_vec())
}

/// The class of a whole edit: its most-reaching path, and the paths of that class.
pub fn class_of_edit(role: &Role, changes: &[Change]) -> Res<(Class, Vec<String>)> {
    let mut top = Class::Learned;
    let mut by: BTreeMap<Class, Vec<String>> = BTreeMap::new();
    for c in changes {
        let k = class_of(role, c)?;
        top = top.max(k);
        by.entry(k).or_default().push(c.path.clone());
    }
    Ok((top, by.remove(&top).unwrap_or_default()))
}

// ---------------------------------------------------------------------------------------------------------------------
// The lock and the journal.

/// The role's lock, held while this lives. The file is opened close-on-exec (as Rust opens every file), so no child keeps it.
pub struct Lock {
    _file: fs::File,
}

fn open_lock(life: &Path) -> std::io::Result<fs::File> {
    fs::create_dir_all(life)?;
    fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(life.join(LOCK))
}

/// Takes the lock, waiting at most `wait`.
pub fn lock(life: &Path, wait: Duration) -> Res<Lock> {
    let file = open_lock(life).map_err(|e| format!("{}: {e}", life.join(LOCK).display()))?;
    let started = Instant::now();
    loop {
        if file.try_lock_exclusive().is_ok() {
            return Ok(Lock { _file: file });
        }
        if started.elapsed() >= wait {
            return Err(format!(
                "another change to this role is in progress (waited {} s): try again",
                wait.as_secs()
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The lock if it is free now, else `None` (busy, or no lock file can be made: either way nothing may commit).
pub fn try_lock(life: &Path) -> Option<Lock> {
    let file = open_lock(life).ok()?;
    file.try_lock_exclusive().ok()?;
    Some(Lock { _file: file })
}

/// An apply in progress: the commit it makes, the one it was made on, and its paths' two sides.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Journal {
    pub old: String,
    pub new: String,
    pub branch: String,
    pub changes: Vec<Change>,
    /// The apply was given up and told its run nothing was applied, but its put back did not finish: recovery only puts
    /// back, never rolls forward.
    #[serde(default)]
    pub back: bool,
}

/// Whether an apply left its journal (it crashed, or is running).
pub fn journal_present(life: &Path) -> bool {
    life.join(JOURNAL).exists()
}

/// Why the last resolve could not recover the journal, for `kith doctor`; it goes with the journal.
pub const STUCK: &str = ".self.stuck";

/// Notes for `kith doctor` that a journal is left because recovery failed with `why`.
pub fn note_stuck(life: &Path, why: &str) {
    let _ = fs::write(life.join(STUCK), format!("{why}\n"));
}

fn sync_dir(dir: &Path) {
    if let Ok(d) = fs::File::open(dir) {
        let _ = d.sync_all();
    }
}

fn write_journal(role: &Role, j: &Journal) -> Res<()> {
    let path = role.journal_path();
    let tmp = scratch_file(&role.life, "journal");
    let text = serde_json::to_string(j).map_err(|e| e.to_string())?;
    let done = fs::File::create(&tmp)
        .and_then(|mut f| {
            f.write_all(text.as_bytes())?;
            f.sync_all()
        })
        .and_then(|()| fs::rename(&tmp, &path));
    if let Err(e) = done {
        let _ = fs::remove_file(&tmp);
        return Err(format!("{}: {e}", path.display()));
    }
    sync_dir(&role.life);
    Ok(())
}

fn read_journal(role: &Role) -> Res<Option<Journal>> {
    match fs::read_to_string(role.journal_path()) {
        Ok(t) => serde_json::from_str(&t)
            .map(Some)
            .map_err(|e| format!("{}: {e}", role.journal_path().display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", role.journal_path().display())),
    }
}

fn clear_journal(role: &Role) -> Res<()> {
    match fs::remove_file(role.journal_path()) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: {e}", role.journal_path().display())),
    }
    let _ = fs::remove_file(role.life.join(STUCK));
    sync_dir(&role.life);
    Ok(())
}

/// Ends an abort: the journal goes once every written path is back; else it stays, marked `back`, for the next lock holder.
fn end_abort(role: &Role, j: &Journal, left: &[String]) -> Res<()> {
    if left.is_empty() {
        return clear_journal(role);
    }
    write_journal(
        role,
        &Journal {
            back: true,
            ..j.clone()
        },
    )
}

// ---------------------------------------------------------------------------------------------------------------------
// Apply and recovery.

/// Writes each change whose file still holds `from` (compare, then write); one that already holds `to` is left. A file
/// that holds anything else stops it: what was written is put back and the path is named, with the paths the put back
/// could not restore.
fn write_files(role: &Role, changes: &[Change]) -> Result<(), (String, Vec<String>)> {
    let mut written: Vec<&Change> = vec![];
    for c in changes {
        let now = role.work_state(&c.path);
        let step = match now {
            Ok(s) if s == c.to => continue,
            Ok(s) if s == c.from => role.put(&role.home, &c.path, &c.to),
            Ok(_) => Err(format!("{} changed while the edit was applied", c.path)),
            Err(e) => Err(e),
        };
        if let Err(e) = step {
            return Err((e, put_back(role, &written)));
        }
        written.push(c);
    }
    Ok(())
}

/// Puts `from` back on every path of `changes` that still holds `to`; a path holding anything else (Kai's) is left alone.
/// Returns the paths it could not restore (the write failed, or the file could not be read).
fn put_back(role: &Role, changes: &[&Change]) -> Vec<String> {
    let mut left = vec![];
    for c in changes.iter().rev() {
        let restored = match role.work_state(&c.path) {
            Ok(s) if s == c.to => role.put(&role.home, &c.path, &c.from).is_ok(),
            Ok(_) => true,
            Err(_) => false,
        };
        if !restored {
            left.push(c.path.clone());
        }
    }
    left
}

/// Moves the branch from `old` to `new`, only if it is still at `old`.
fn move_ref(role: &Role, new: &str, old: &str, why: &str) -> bool {
    let msg = format!("kith self: {why}");
    git_ok(
        &role.top,
        &["update-ref", "-m", &msg, &role.branch, new, old],
    )
    .unwrap_or(false)
}

/// Brings the repo's own index to `to` on each path that still holds `from` there (one Kai staged is left alone), so a
/// later `git commit` of Kai's never puts the old content back.
fn sync_index(role: &Role, changes: &[Change]) -> Res<()> {
    let paths: Vec<&str> = changes.iter().map(|c| c.path.as_str()).collect();
    let now = role.index_states(&paths)?;
    let mut add: Vec<String> = vec!["update-index".to_owned(), "--add".to_owned()];
    let mut gone: Vec<String> = vec![
        "update-index".to_owned(),
        "--force-remove".to_owned(),
        "--".to_owned(),
    ];
    for c in changes {
        if now.get(&c.path) != Some(&c.from) {
            continue;
        }
        match &c.to {
            Some(b) => {
                add.push("--cacheinfo".to_owned());
                add.push(format!("{},{},{}", b.mode, b.oid, role.full(&c.path)));
            }
            None => gone.push(role.full(&c.path)),
        }
    }
    if add.len() > 2 {
        git_at(&role.top, None, &as_strs(&add))?;
    }
    if gone.len() > 3 {
        git_at(&role.top, None, &as_strs(&gone))?;
    }
    Ok(())
}

/// What recovery did with a journal it found.
#[derive(Debug, PartialEq, Eq)]
pub enum Recovered {
    /// No journal.
    Nothing,
    /// The crashed edit was finished: files, then the branch.
    Forward(String),
    /// A journal path held someone else's content: the edit's files went back, theirs stayed, the branch stayed.
    Back(String),
    /// The branch had moved already: the files still holding the old content were finished.
    Finished(String),
    /// The branch is at neither side (someone committed since): nothing was touched.
    Left(String),
}

/// Puts the journal's edit back where it is still the agent's alone, and ends the journal when nothing of it is left.
fn roll_back(role: &Role, j: &Journal, only: &[&Change]) -> Res<Recovered> {
    let left = put_back(role, only);
    end_abort(role, j, &left)?;
    if left.is_empty() {
        Ok(Recovered::Back(j.new.clone()))
    } else {
        Err(format!(
            "could not put back {} (the next kith self run tries again)",
            left.join(", ")
        ))
    }
}

/// Design step 6, by the holder of the lock: finish or roll back an apply that crashed.
pub fn recover(role: &Role, _lock: &Lock) -> Res<Recovered> {
    let Some(j) = read_journal(role)? else {
        return Ok(Recovered::Nothing);
    };
    let head = role.head()?;
    if j.back {
        // its run was told nothing was applied: never forward, whatever HEAD is. A path HEAD no longer holds `from` at
        // was committed since (Kai's, even if it is the agent's value): it stays
        let paths: Vec<&str> = j.changes.iter().map(|c| c.path.as_str()).collect();
        let at_head = role.states_at(&head, &paths)?;
        let ours: Vec<&Change> = j
            .changes
            .iter()
            .filter(|c| at_head.get(&c.path) == Some(&c.from))
            .collect();
        return roll_back(role, &j, &ours);
    }
    let all: Vec<&Change> = j.changes.iter().collect();
    let out = if head == j.old {
        let mut foreign = false;
        for c in &j.changes {
            let s = role.work_state(&c.path)?;
            if s != c.from && s != c.to {
                foreign = true;
            }
        }
        if foreign {
            return roll_back(role, &j, &all);
        }
        write_files(role, &j.changes).map_err(|(e, _)| e)?;
        if !move_ref(role, &j.new, &j.old, "recover an apply") {
            return roll_back(role, &j, &all);
        }
        sync_index(role, &j.changes)?;
        Recovered::Forward(j.new.clone())
    } else if head == j.new {
        for c in &j.changes {
            if role.work_state(&c.path)? == c.from {
                role.put(&role.home, &c.path, &c.to)?;
            }
        }
        sync_index(role, &j.changes)?;
        Recovered::Finished(j.new.clone())
    } else {
        Recovered::Left(j.new.clone())
    };
    clear_journal(role)?;
    Ok(out)
}

/// Checks (a), (b) and (c) under the lock; then the commit, the journal, the files, the branch and the index.
pub fn apply_locked(
    ctx: &Ctx,
    role: &Role,
    lock: &Lock,
    changes: &[Change],
    message: &str,
) -> Res<Applied> {
    recover(role, lock)?;
    let head = role.head()?;
    let paths: Vec<&str> = changes.iter().map(|c| c.path.as_str()).collect();
    // (a) the edit lands only on what it was made from
    let at_head = role.states_at(&head, &paths)?;
    let moved: Vec<&str> = changes
        .iter()
        .filter(|c| at_head.get(&c.path) != Some(&c.from))
        .map(|c| c.path.as_str())
        .collect();
    if !moved.is_empty() {
        return Err(format!(
            "changed in the role since this edit was made: {} (start again from kith self begin)",
            moved.join(", ")
        ));
    }
    // (b) Kai isn't mid-edit on these paths: the working tree and the index hold what HEAD does
    let index = role.index_states(&paths)?;
    let mut dirty = vec![];
    for c in changes {
        if role.work_state(&c.path)? != c.from || index.get(&c.path) != Some(&c.from) {
            dirty.push(c.path.as_str());
        }
    }
    if !dirty.is_empty() {
        return Err(format!(
            "uncommitted changes in the role on {}: nothing was applied",
            dirty.join(", ")
        ));
    }
    // (c) the package passes its checks with the edit on HEAD
    let bad = role.problems_with(ctx, &head, changes)?;
    if !bad.is_empty() {
        return Err(format!(
            "the package would fail its checks: {}",
            bad.join("; ")
        ));
    }
    let tree = role.tree_with(&head, changes)?;
    let new = commit_tree(role, &tree, &head, message, None)?;
    let note = land(
        role,
        &head,
        &new,
        changes,
        message.lines().next().unwrap_or_default(),
    )?;
    Ok(Applied {
        commit: new,
        parent: head,
        note,
    })
}

/// Moves the role from `old` to the commit `new`, which differs from it on exactly `changes`: the journal, the files (each
/// one only if it still holds `old`'s content), the branch (only if still at `old`), the index. Any miss puts back what was
/// written and moves nothing. Answers a note when the index was left for the next lock holder.
fn land(role: &Role, old: &str, new: &str, changes: &[Change], why: &str) -> Res<String> {
    let journal = Journal {
        old: old.to_owned(),
        new: new.to_owned(),
        branch: role.branch.clone(),
        changes: changes.to_vec(),
        back: false,
    };
    write_journal(role, &journal)?;
    // an abort whose put back did not finish keeps the journal, marked back: cleared, the agent's value would sit
    // uncommitted at HEAD and the next resolve's add -A would commit it as Kai's
    if let Err((e, left)) = write_files(role, changes) {
        end_abort(role, &journal, &left)?;
        return Err(format!("{e}: nothing was applied"));
    }
    if !move_ref(role, new, old, why) {
        let all: Vec<&Change> = changes.iter().collect();
        end_abort(role, &journal, &put_back(role, &all))?;
        return Err("the role moved while the edit was applied: nothing was applied".to_owned());
    }
    Ok(match sync_index(role, changes) {
        Ok(()) => {
            clear_journal(role)?;
            String::new()
        }
        // the journal stays: the next lock holder brings the index along (recovery, HEAD == new)
        Err(e) => {
            format!("the index was not updated yet ({e}); the next kith self run finishes it")
        }
    })
}

/// Who wrote a commit, kept when it is replayed: name, address, date (git's raw form).
pub struct Author {
    pub name: String,
    pub email: String,
    pub date: String,
}

/// A commit of `tree` on `parent` with `message` (and `author`'s name and date, when replaying one). A repo with no name
/// and address set (a role made by a script) gets the kernel's, so the edit is not lost to git's identity check; the
/// trailers name the agent and the run either way.
fn commit_tree(
    role: &Role,
    tree: &str,
    parent: &str,
    message: &str,
    author: Option<&Author>,
) -> Res<String> {
    let msg_file = scratch_file(&role.life, "msg");
    fs::write(&msg_file, message).map_err(|e| format!("{}: {e}", msg_file.display()))?;
    let made = commit_tree_from(role, tree, parent, &msg_file, author);
    let _ = fs::remove_file(&msg_file);
    made
}

fn commit_tree_from(
    role: &Role,
    tree: &str,
    parent: &str,
    msg_file: &Path,
    author: Option<&Author>,
) -> Res<String> {
    let mut c = git_cmd(&role.top, None);
    c.args(["commit-tree", tree, "-p", parent, "-F"])
        .arg(msg_file);
    if !git_ok(&role.top, &["var", "GIT_COMMITTER_IDENT"])? {
        for k in ["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"] {
            c.env(k, "kith self");
        }
        for k in ["GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"] {
            c.env(k, "kith-self@localhost");
        }
    }
    if let Some(a) = author {
        c.env("GIT_AUTHOR_NAME", &a.name)
            .env("GIT_AUTHOR_EMAIL", &a.email)
            .env("GIT_AUTHOR_DATE", &a.date);
    }
    let ran = run(c, GIT_LIMIT).map_err(|e| format!("git commit-tree: {e}"))?;
    if ran.code != 0 {
        return Err(format!("git commit-tree failed: {}", ran.stderr.trim()));
    }
    Ok(ran.stdout.trim().to_owned())
}

/// [`apply_locked`] after taking the lock.
pub fn apply(ctx: &Ctx, role: &Role, changes: &[Change], message: &str) -> Res<Applied> {
    let lock = lock(&role.life, LOCK_WAIT)?;
    apply_locked(ctx, role, &lock, changes, message)
}
