//! The owner's project files: `projectFiles` lists what a project's folders hold, `projectFileRead` reads one of them.
//! Both are the owner's alone: neither is on the member or bot lists, so `guard` and `bot_call` never reach this file.
//! Reads only.
//!
//! A project's folders are `agents/<agent>/files/<PROJECT>/` of each live agent of this host and the project's own
//! `home`. Its registered `paths` (code repos) and the agents' notes (`<state>/projects/<ID>/`) are never listed. Each
//! entry is one item at the top of such a folder; dot names, links, secrets, checkouts and build folders are left out.

use super::{UserError, str_arg};
use crate::agent::hq::Project;
use crate::cards::resource::{self, Roots};
use crate::chat::files;
use crate::chat::uploads::MAX_FILE;
use crate::hub::Hub;
use anyhow::Result;
use base64::Engine as _;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::cmp::Reverse;
use std::collections::{HashMap, VecDeque};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant, UNIX_EPOCH};

/// The most files a project answers with, and how many when asked for no number.
const MAX_LIMIT: usize = 500;
/// The most entries read at the top of one source folder.
const TOP_MAX: usize = 2000;
/// The bounds of the walk inside one folder of a source folder.
const FOLDER_MAX: usize = 2000;
const DEPTH_MAX: usize = 8;
/// The most entries all the walks of one call read, however many projects and folders there are: Work asks every 30 s.
const CALL_MAX: usize = 40_000;
/// How long a listing is reused. Reading a file never uses it.
const FRESH: Duration = Duration::from_secs(10);
/// Folders that hold checkouts or build output, never anything someone made for the project.
const SKIPPED: [&str; 3] = ["worktrees", "node_modules", "target"];

const GONE: &str = "That file is no longer on the host computer.";

/// Where this computer's project folders are, and what is never shown of them.
#[derive(Clone)]
pub(super) struct Env {
    /// (agent name, its bot id here), of the live agents.
    pub(super) agents: Vec<(String, String)>,
    pub(super) agents_dir: PathBuf,
    /// The agents' notes on projects, never listed even if a project's `home` points there.
    pub(super) notes_dir: PathBuf,
    /// What `~` in a project's `home` stands for.
    pub(super) user_home: PathBuf,
    pub(super) secrets: Roots,
}

impl Env {
    /// Whether a real (link-free) path is on the secrets list: the checks `chat::files::Reach` makes, and a grant's.
    fn secret(&self, real: &Path) -> bool {
        resource::is_sensitive(real, &self.secrets)
            || resource::touches_secret_dirs(real, &self.secrets)
            || resource::holds_secrets_folder(real, &self.secrets)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    File,
    Folder,
}

#[derive(Clone, Debug)]
pub(super) struct Item {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) kind: Kind,
    size: Option<u64>,
    count: Option<usize>,
    count_more: bool,
    changed_at: i64,
    agent: Option<String>,
    pub(super) path: PathBuf,
    /// The source folder it is in, links resolved.
    source: PathBuf,
}

impl Item {
    fn json(&self) -> Value {
        let kind = match self.kind {
            Kind::File => "file",
            Kind::Folder => "folder",
        };
        let mut out = json!({"id": self.id, "name": self.name, "kind": kind, "changedAt": self.changed_at});
        if let Some(size) = self.size {
            out["size"] = size.into();
        }
        if let Some(count) = self.count {
            out["count"] = count.into();
        }
        if self.count_more {
            out["countMore"] = true.into();
        }
        if let Some(agent) = &self.agent {
            out["agent"] = agent.as_str().into();
        }
        if let Some(path) = self.path.to_str() {
            out["path"] = path.into();
        }
        out
    }
}

/// One project's items, newest first; `cut` when a source folder held more than was read.
#[derive(Debug)]
pub(super) struct Listing {
    project: String,
    pub(super) items: Vec<Item>,
    cut: bool,
}

/// A project id is used as a folder name. `people` is where guests' folders are (`files/people/<person>`), so it is
/// never a project, whoever registers it (case aside: this Mac's disk ignores it).
fn listable(id: &str) -> bool {
    !id.is_empty() && !id.starts_with('.') && !id.contains(['/', '\\', '\0']) && !id.eq_ignore_ascii_case("people")
}

fn real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

fn checkout(dir: &Path) -> bool {
    dir.join(".git").symlink_metadata().is_ok()
}

fn skipped_folder(name: &str, dir: &Path) -> bool {
    SKIPPED.iter().any(|s| name.eq_ignore_ascii_case(s)) || checkout(dir)
}

fn mtime(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// The project's source folders with the bot of each (none for `home`: we don't know who wrote there).
fn sources(project: &Project, env: &Env) -> Vec<(PathBuf, Option<String>)> {
    let mut out: Vec<(PathBuf, Option<String>)> = vec![];
    for (agent, bot) in &env.agents {
        let files = env.agents_dir.join(agent).join("files");
        let dir = files.join(&project.id);
        // An agent's runs can write these, so a link in their place could point anywhere.
        if real_dir(&files)
            && real_dir(&dir)
            && let Ok(real) = dir.canonicalize()
        {
            out.push((real, Some(bot.clone())));
        }
    }
    let home = project.home.as_deref().map(|h| match h.strip_prefix("~/") {
        Some(rest) => env.user_home.join(rest),
        None if h == "~" => env.user_home.clone(),
        None => PathBuf::from(h),
    });
    let notes = env.notes_dir.canonicalize().unwrap_or_else(|_| env.notes_dir.clone());
    if let Some(real) = home.filter(|h| h.is_absolute()).and_then(|h| h.canonicalize().ok())
        && real.is_dir()
        && !checkout(&real)
        && !resource::fold(&real).starts_with(resource::fold(&notes))
        && !resource::is_sensitive(&real, &env.secrets)
        && !out.iter().any(|(dir, _)| *dir == real)
    {
        out.push((real, None));
    }
    out
}

struct Walk {
    files: usize,
    newest: i64,
    more: bool,
}

/// The files inside a folder, breadth first, up to the bounds and what is left of the call's `budget`. What can't be
/// read is passed over.
fn walk(root: &Path, env: &Env, budget: &mut usize) -> Walk {
    let mut out = Walk { files: 0, newest: 0, more: false };
    let mut seen = 0;
    let mut queue = VecDeque::from([(root.to_path_buf(), 1)]);
    while let Some((dir, depth)) = queue.pop_front() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            if seen >= FOLDER_MAX || *budget == 0 {
                out.more = true;
                return out;
            }
            seen += 1;
            *budget -= 1;
            let name = entry.file_name();
            let Some(name) = name.to_str().filter(|n| !n.starts_with('.')) else { continue };
            // `file_type` and `metadata` of an entry don't follow a link.
            let Ok(kind) = entry.file_type() else { continue };
            let path = entry.path();
            if kind.is_symlink() || env.secret(&path) {
                continue;
            }
            if kind.is_file() {
                if let Ok(meta) = entry.metadata() {
                    out.files += 1;
                    out.newest = out.newest.max(mtime(&meta));
                }
            } else if kind.is_dir() && !skipped_folder(name, &path) {
                if depth < DEPTH_MAX {
                    queue.push_back((path, depth + 1));
                } else {
                    out.more = true;
                }
            }
        }
    }
    out
}

/// An entry's opaque id: the same for as long as the project has something of that name in that folder.
pub(super) fn item_id(project: &str, path: &str) -> String {
    files::digest_hex(&Sha256::digest(format!("{project}\0{path}")))[..32].to_owned()
}

/// One project's items. Without a `budget` folders are not walked (a read needs only to find a file).
fn list(project: &Project, env: &Env, mut budget: Option<&mut usize>) -> Listing {
    let mut out = Listing { project: project.id.clone(), items: vec![], cut: false };
    for (source, agent) in sources(project, env) {
        let Ok(entries) = std::fs::read_dir(&source) else { continue };
        for (n, entry) in entries.flatten().enumerate() {
            if n >= TOP_MAX {
                out.cut = true;
                break;
            }
            let file_name = entry.file_name();
            let Some(name) = file_name.to_str().filter(|n| !n.starts_with('.')) else { continue };
            let Ok(meta) = entry.metadata() else { continue };
            let path = source.join(name);
            if meta.is_symlink() || env.secret(&path) {
                continue;
            }
            let Some(at) = path.to_str() else { continue };
            let mut item = Item {
                id: item_id(&project.id, at),
                name: name.to_owned(),
                kind: Kind::File,
                size: None,
                count: None,
                count_more: false,
                changed_at: mtime(&meta),
                agent: agent.clone(),
                path: path.clone(),
                source: source.clone(),
            };
            if meta.is_file() {
                item.size = Some(meta.len());
            } else if meta.is_dir() && !skipped_folder(name, &path) {
                item.kind = Kind::Folder;
                if let Some(budget) = budget.as_deref_mut() {
                    let inside = walk(&path, env, budget);
                    if inside.files == 0 && !inside.more {
                        continue;
                    }
                    // Cut before any file was met: the folder's own time is all there is.
                    if inside.files > 0 {
                        item.changed_at = inside.newest;
                    }
                    item.count = Some(inside.files);
                    item.count_more = inside.more;
                }
            } else {
                continue;
            }
            out.items.push(item);
        }
    }
    out.items
        .sort_by(|a, b| (Reverse(a.changed_at), &a.name, &a.agent).cmp(&(Reverse(b.changed_at), &b.name, &b.agent)));
    out
}

/// The listings of `projectFiles`: of the one project `only` names, else of every project.
pub(super) fn scan(projects: &[Project], env: &Env, only: Option<&str>) -> Result<Vec<Listing>> {
    let mut budget = CALL_MAX;
    let mut out: Vec<Listing> = vec![];
    for p in projects.iter().filter(|p| listable(&p.id) && only.is_none_or(|id| p.id == id)) {
        if !out.iter().any(|l| l.project == p.id) {
            out.push(list(p, env, Some(&mut budget)));
        }
    }
    if only.is_some() && out.is_empty() {
        return Err(unknown_project());
    }
    Ok(out)
}

fn unknown_project() -> anyhow::Error {
    UserError("There is no project with that id on this computer.".into()).into()
}

/// The answer of `projectFiles`.
pub(super) fn shape(listings: &[Listing], only: Option<&str>, limit: Option<i64>) -> Value {
    let limit = limit.map_or(MAX_LIMIT, |n| usize::try_from(n).unwrap_or(0).min(MAX_LIMIT));
    let mut shown: Vec<&Listing> = listings.iter().filter(|l| only.is_some() || !l.items.is_empty()).collect();
    // The project that changed last first.
    shown.sort_by_key(|l| (Reverse(l.items.first().map(|i| i.changed_at)), l.project.clone()));
    let projects: Vec<Value> = shown
        .iter()
        .map(|l| {
            json!({
                // hq names its projects by id.
                "project": {"id": l.project, "name": l.project},
                "files": l.items.iter().take(limit).map(Item::json).collect::<Vec<_>>(),
                "total": l.items.len(),
                "more": l.cut || l.items.len() > limit,
            })
        })
        .collect();
    json!({"projects": projects})
}

type Scans = HashMap<String, (Instant, Arc<Vec<Listing>>)>;
static SCANS: LazyLock<Mutex<Scans>> = LazyLock::new(Default::default);

/// [`scan`], one at a time and reused for [`FRESH`]: reads that come together share one walk of the disk.
fn scan_shared(projects: &[Project], env: &Env, only: Option<&str>) -> Result<Arc<Vec<Listing>>> {
    let homes: Vec<_> = projects.iter().map(|p| (&p.id, &p.home)).collect();
    let key = format!("{only:?} {homes:?} {:?} {}", env.agents, env.agents_dir.display());
    let mut scans = SCANS.lock().unwrap_or_else(PoisonError::into_inner);
    scans.retain(|_, (at, _)| at.elapsed() < FRESH);
    if let Some((_, found)) = scans.get(&key) {
        return Ok(found.clone());
    }
    let found = Arc::new(scan(projects, env, only)?);
    scans.insert(key, (Instant::now(), found.clone()));
    Ok(found)
}

/// The item `id` names, found by listing the project again: an id is never turned into a path.
pub(super) fn find(projects: &[Project], env: &Env, project: &str, id: &str) -> Result<Item> {
    let p = projects.iter().find(|p| p.id == project && listable(&p.id)).ok_or_else(unknown_project)?;
    let item = list(p, env, None).items.into_iter().find(|i| i.id == id);
    item.ok_or_else(|| UserError(GONE.into()).into())
}

/// The chunk at `offset` of a listed file, and the file's size. The disk may have changed since it was listed.
pub(super) fn read_item(item: &Item, env: &Env, offset: u64) -> Result<(Vec<u8>, u64)> {
    let refused = |text: &str| anyhow::Error::from(UserError(text.into()));
    if item.kind != Kind::File {
        return Err(refused("Only a file can be opened here."));
    }
    // The reason stays in the log: it can hold a path on this computer.
    let gone = |why: &dyn std::fmt::Display| {
        tracing::warn!(method = "projectFileRead", reason = %why, "a listed file can't be read");
        refused(GONE)
    };
    let real = item.path.canonicalize().map_err(|e| gone(&e))?;
    if !real.starts_with(&item.source) || env.secret(&real) {
        return Err(gone(&"it now resolves outside its folder"));
    }
    // Opens the name itself, not what a link put there since would lead to.
    let mut file = files::open_regular(&item.path).map_err(|e| gone(&e))?;
    let size = file.metadata().map_err(|e| gone(&e))?.len();
    if size > MAX_FILE {
        return Err(refused("That file is too large to open here (over 100 MB)."));
    }
    if offset > size {
        return Err(refused("That part of the file isn't there any more."));
    }
    let data = files::chunk(&mut file, size, offset).map_err(|e| gone(&e))?;
    Ok((data, size))
}

/// The agents of this host's own chats: not rooms, not a person's chats, not deleted or merged ones.
fn agents_of(hub: &Hub) -> Result<Vec<(String, String)>> {
    let mut out: Vec<(String, String)> = vec![];
    for row in hub.store.bots()? {
        if !row.is_hq_live() || row.config.person.is_some() || row.config.is_group() {
            continue;
        }
        let Some(agent) = row.config.hq_agent.as_ref() else { continue };
        if !out.iter().any(|(a, _)| *a == agent.to_string()) {
            out.push((agent.to_string(), row.config.id.clone()));
        }
    }
    Ok(out)
}

async fn inputs(hub: &Hub) -> Result<(Vec<Project>, Env)> {
    let projects = crate::agent::hq::projects(false).await.map_err(|e| {
        tracing::warn!("couldn't list projects: {e:#}");
        UserError("The host couldn't read its projects. Try again.".into())
    })?;
    let user_home = dirs::home_dir().unwrap_or_default();
    let folders = crate::kernel::folders(&user_home);
    let env = Env {
        agents: agents_of(hub)?,
        agents_dir: folders.agents,
        notes_dir: folders.state.join("projects"),
        user_home,
        secrets: resource::roots(),
    };
    Ok((projects, env))
}

pub(super) async fn call(hub: &Arc<Hub>, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    Ok(ControlFlow::Break(match method {
        "projectFiles" => project_files(hub, &b).await?,
        "projectFileRead" => project_file_read(hub, &b).await?,
        _ => return Ok(ControlFlow::Continue(b)),
    }))
}

async fn project_files(hub: &Hub, b: &Value) -> Result<Value> {
    let only = b["project"].as_str().map(str::to_owned);
    let limit = b["limit"].as_i64();
    let (projects, env) = inputs(hub).await?;
    crate::watchdog::blocking("project-files", move || {
        let listings = scan_shared(&projects, &env, only.as_deref())?;
        Ok(shape(&listings, only.as_deref(), limit))
    })
    .await?
}

async fn project_file_read(hub: &Hub, b: &Value) -> Result<Value> {
    let project = str_arg(b, "project")?.to_owned();
    let id = str_arg(b, "id")?.to_owned();
    let offset = b["offset"].as_u64().ok_or_else(|| UserError("offset must be a nonnegative integer".into()))?;
    let (projects, env) = inputs(hub).await?;
    let (data, size) = crate::watchdog::blocking("project-file-read", move || {
        read_item(&find(&projects, &env, &project, &id)?, &env, offset)
    })
    .await??;
    Ok(json!({"data": base64::engine::general_purpose::STANDARD.encode(data), "size": size}))
}
