//! The owner's project files: what is listed of temp folders, what a read by id gives, and through the real `dispatch`
//! that only the owner gets either.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::{Caller, Forbidden, NotAllowed};
use super::dispatch;
use super::project_files::{Env, find, item_id, read_item, scan, shape};
use super::rig::Rig;
use crate::agent::hq::Project;
use crate::cards::resource::Roots;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

/// A temp folder holding the agents folder, a state folder and a project's home.
struct Disk {
    dir: PathBuf,
    env: Env,
}

impl Disk {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("kith project files {}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("agents")).unwrap();
        let dir = dir.canonicalize().unwrap();
        let env = Env {
            agents: vec![("house".into(), "bot-house".into()), ("money".into(), "bot-money".into())],
            agents_dir: dir.join("agents"),
            notes_dir: dir.join("state/projects"),
            user_home: dir.clone(),
            secrets: Roots::new(vec![dir.join("shared/kithstate")]),
        };
        Self { dir, env }
    }

    /// A file at `rel` under the temp folder, last changed `at` ms.
    fn file(&self, rel: &str, at: u64) -> PathBuf {
        let path = self.dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "hello").unwrap();
        touch(&path, at);
        path
    }

    fn list(&self, projects: &[Project], only: Option<&str>, limit: Option<i64>) -> anyhow::Result<Value> {
        Ok(shape(&scan(projects, &self.env, only)?, only, limit))
    }

    fn names(&self, project: &Project) -> Vec<String> {
        let v = self.list(std::slice::from_ref(project), Some(&project.id), None).unwrap();
        names(&v["projects"][0])
    }

    /// Reading by the id the entry at `rel` would have, listed or not.
    #[cfg(unix)]
    fn open(&self, project: &Project, rel: &str) -> anyhow::Result<(Vec<u8>, u64)> {
        let id = item_id(&project.id, self.dir.join(rel).to_str().unwrap());
        let item = find(std::slice::from_ref(project), &self.env, &project.id, &id)?;
        read_item(&item, &self.env, 0)
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn touch(path: &Path, at: u64) {
    let f = std::fs::File::options().write(true).open(path).unwrap();
    f.set_modified(UNIX_EPOCH + Duration::from_millis(at)).unwrap();
}

fn project(id: &str, home: Option<&str>) -> Project {
    Project { id: id.into(), home: home.map(str::to_owned), ..Project::default() }
}

fn names(listing: &Value) -> Vec<String> {
    listing["files"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap().to_owned()).collect()
}

fn entry<'a>(listing: &'a Value, name: &str) -> &'a Value {
    listing["files"].as_array().unwrap().iter().find(|f| f["name"] == name).unwrap()
}

const GONE: &str = "That file is no longer on the host computer.";

fn gone<T: std::fmt::Debug>(r: anyhow::Result<T>) {
    assert_eq!(r.unwrap_err().to_string(), GONE);
}

#[test]
fn entries_are_newest_first_with_who_made_them_and_the_limit_says_what_it_cut() {
    let d = Disk::new();
    d.file("agents/house/files/site/b.md", 2_000);
    d.file("agents/money/files/site/a.md", 2_000);
    d.file("agents/money/files/site/old.md", 1_000);
    d.file("site home/drafts/one.md", 3_000);
    d.file("site home/drafts/deep/two.md", 5_000);
    d.file("site home/中文 報告.md", 4_000);
    let long = format!("{}.md", "n".repeat(200));
    d.file(&format!("site home/{long}"), 500);
    // An agent this host has no bot for.
    d.file("agents/stranger/files/site/theirs.md", 9_000);
    d.file("agents/house/files/other/x.md", 100);
    let projects = [project("site", Some("~/site home")), project("empty", None), project("other", None)];

    let v = d.list(&projects, None, None).unwrap();
    let ids: Vec<&str> =
        v["projects"].as_array().unwrap().iter().map(|p| p["project"]["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["site", "other"], "the newest first, and none without a file: {v}");
    let site = &v["projects"][0];
    assert_eq!(names(site), ["drafts", "中文 報告.md", "a.md", "b.md", "old.md", long.as_str()]);
    assert_eq!((&site["total"], &site["more"]), (&json!(6), &json!(false)));
    let drafts = entry(site, "drafts");
    assert_eq!((&drafts["kind"], &drafts["count"], &drafts["changedAt"]), (&json!("folder"), &json!(2), &json!(5_000)));
    assert!(drafts.get("size").is_none() && drafts.get("countMore").is_none() && drafts.get("agent").is_none());
    let a = entry(site, "a.md");
    assert_eq!((&a["kind"], &a["size"], &a["agent"]), (&json!("file"), &json!(5), &json!("bot-money")));
    assert_eq!(entry(site, "b.md")["agent"], "bot-house");
    assert!(a["path"].as_str().unwrap().ends_with("agents/money/files/site/a.md"));

    let cut = d.list(&projects, Some("site"), Some(2)).unwrap();
    assert_eq!(names(&cut["projects"][0]), ["drafts", "中文 報告.md"]);
    assert_eq!((&cut["projects"][0]["total"], &cut["projects"][0]["more"]), (&json!(6), &json!(true)));

    let none = d.list(&projects, Some("empty"), None).unwrap();
    assert_eq!(none["projects"][0]["files"], json!([]));
    let e = d.list(&projects, Some("nope"), None).unwrap_err().to_string();
    assert_eq!(e, "There is no project with that id on this computer.");
}

#[test]
fn a_home_that_is_missing_a_checkout_or_the_agents_notes_lists_nothing() {
    let d = Disk::new();
    d.file("repo/readme.md", 1);
    std::fs::create_dir_all(d.dir.join("repo/.git")).unwrap();
    d.file("state/projects/notes/decisions.md", 1);
    for home in ["repo", "gone", "state/projects/notes"] {
        let p = project("p", Some(d.dir.join(home).to_str().unwrap()));
        assert_eq!(d.names(&p), [""; 0], "{home}");
    }
    assert_eq!(d.names(&project("p", Some("relative/path"))), [""; 0]);
    // A registered code path is never listed.
    let mut p = project("p", None);
    d.file("code/main.rs", 1);
    p.paths = vec![d.dir.join("code").to_string_lossy().into_owned()];
    assert_eq!(d.names(&p), [""; 0]);
}

#[test]
fn people_is_never_a_project_even_if_registered() {
    let d = Disk::new();
    d.file("agents/house/files/people/sam/theirs.md", 1);
    for id in ["people", "People", "..", "a/b"] {
        let p = project(id, None);
        assert!(d.list(std::slice::from_ref(&p), Some(id), None).is_err(), "{id}");
        assert_eq!(d.list(std::slice::from_ref(&p), None, None).unwrap(), json!({"projects": []}), "{id}");
        assert!(find(std::slice::from_ref(&p), &d.env, id, "x").is_err(), "{id}");
    }
}

#[cfg(unix)]
#[test]
fn hidden_secret_linked_checkout_build_and_empty_things_are_left_out_and_cannot_be_read() {
    use std::os::unix::fs::symlink;
    let d = Disk::new();
    // The home holds the Kith state folder of this Env, so its secrets are on the list.
    let p = project("p", Some(d.dir.join("shared").to_str().unwrap()));
    d.file("shared/kept.md", 1);
    d.file("shared/.env", 1);
    d.file("shared/kithstate/auth.json", 1);
    d.file("shared/kithstate/secrets/key.txt", 1);
    d.file("outside/private.txt", 1);
    symlink(d.dir.join("outside/private.txt"), d.dir.join("shared/link.txt")).unwrap();
    symlink(d.dir.join("outside"), d.dir.join("shared/linkdir")).unwrap();
    d.file("shared/checkout/.git/config", 1);
    d.file("shared/checkout/a.rs", 1);
    d.file("shared/tree/.git", 1);
    d.file("shared/tree/a.rs", 1);
    for skipped in ["worktrees", "node_modules", "target"] {
        d.file(&format!("shared/{skipped}/a.txt"), 1);
    }
    std::fs::create_dir_all(d.dir.join("shared/empty/inner")).unwrap();
    d.file("shared/dots/.only", 1);
    // Inside a listed folder the same things don't count.
    d.file("shared/mixed/real.md", 10);
    d.file("shared/mixed/.hidden", 900);
    d.file("shared/mixed/node_modules/dep.js", 900);
    d.file("shared/mixed/repo/.git/x", 900);
    d.file("shared/mixed/repo/y", 900);
    symlink(d.dir.join("outside"), d.dir.join("shared/mixed/out")).unwrap();

    assert_eq!(d.names(&p), ["mixed", "kept.md"]);
    let v = d.list(std::slice::from_ref(&p), Some("p"), None).unwrap();
    let mixed = entry(&v["projects"][0], "mixed");
    assert_eq!((&mixed["count"], &mixed["changedAt"]), (&json!(1), &json!(10)));

    assert!(d.open(&p, "shared/kept.md").is_ok(), "the id rule the refusals below rely on");
    for rel in ["shared/.env", "shared/kithstate", "shared/link.txt", "shared/linkdir", "shared/kithstate/auth.json"] {
        gone(d.open(&p, rel));
    }
}

#[cfg(unix)]
#[test]
fn a_link_in_place_of_an_agents_project_folder_is_not_followed() {
    use std::os::unix::fs::symlink;
    let d = Disk::new();
    d.file("outside/private.txt", 1);
    std::fs::create_dir_all(d.dir.join("agents/house/files")).unwrap();
    symlink(d.dir.join("outside"), d.dir.join("agents/house/files/p")).unwrap();
    std::fs::create_dir_all(d.dir.join("agents/money")).unwrap();
    d.file("elsewhere/p/private.txt", 1);
    symlink(d.dir.join("elsewhere"), d.dir.join("agents/money/files")).unwrap();
    assert_eq!(d.names(&project("p", None)), [""; 0]);
}

#[test]
fn an_id_reads_only_its_own_projects_file_in_chunks() {
    let d = Disk::new();
    let big = vec![7u8; crate::chat::files::CHUNK_SIZE + 3];
    std::fs::write(d.file("agents/house/files/a/big.bin", 1), &big).unwrap();
    d.file("agents/house/files/b/b.md", 1);
    d.file("agents/house/files/a/dir/inner.md", 1);
    let projects = [project("a", None), project("b", None)];
    let v = d.list(&projects, Some("a"), None).unwrap();
    let id = entry(&v["projects"][0], "big.bin")["id"].as_str().unwrap().to_owned();
    let dir = entry(&v["projects"][0], "dir")["id"].as_str().unwrap().to_owned();

    let item = find(&projects, &d.env, "a", &id).unwrap();
    let (first, size) = read_item(&item, &d.env, 0).unwrap();
    assert_eq!((first.len(), size), (crate::chat::files::CHUNK_SIZE, big.len() as u64));
    assert_eq!(read_item(&item, &d.env, first.len() as u64).unwrap().0, [7, 7, 7]);
    assert_eq!(read_item(&item, &d.env, size).unwrap().0, [0_u8; 0]);
    assert!(read_item(&item, &d.env, size + 1).is_err());

    gone(find(&projects, &d.env, "b", &id));
    for made_up in ["../a/big.bin", "../../b.md", "big.bin", ""] {
        gone(find(&projects, &d.env, "a", made_up));
    }
    let folder = find(&projects, &d.env, "a", &dir).unwrap();
    assert_eq!(read_item(&folder, &d.env, 0).unwrap_err().to_string(), "Only a file can be opened here.");

    std::fs::File::options().write(true).open(&item.path).unwrap().set_len(crate::chat::uploads::MAX_FILE + 1).unwrap();
    let e = read_item(&item, &d.env, 0).unwrap_err().to_string();
    assert_eq!(e, "That file is too large to open here (over 100 MB).");

    std::fs::remove_file(&item.path).unwrap();
    gone(read_item(&item, &d.env, 0));
    gone(find(&projects, &d.env, "a", &id));
}

#[cfg(unix)]
#[test]
fn a_file_replaced_by_a_link_after_it_was_listed_is_not_read() {
    let d = Disk::new();
    let path = d.file("agents/house/files/p/note.md", 1);
    d.file("outside/private.txt", 1);
    let projects = [project("p", None)];
    let id = item_id("p", path.to_str().unwrap());
    let item = find(&projects, &d.env, "p", &id).unwrap();
    std::fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(d.dir.join("outside/private.txt"), &path).unwrap();
    gone(read_item(&item, &d.env, 0));
    gone(find(&projects, &d.env, "p", &id));
    // Nor a link to another file of the same folder.
    std::fs::remove_file(&path).unwrap();
    let other = d.file("agents/house/files/p/other.md", 1);
    std::os::unix::fs::symlink(&other, &path).unwrap();
    gone(read_item(&item, &d.env, 0));
}

#[test]
fn a_folder_past_the_walks_bound_says_there_is_more() {
    let d = Disk::new();
    for n in 0..2_005 {
        d.file(&format!("agents/house/files/p/many/{n}"), 1);
    }
    d.file("agents/house/files/p/deep/1/2/3/4/5/6/7/8/9/bottom.md", 1);
    d.file("agents/house/files/p/deep/top.md", 1);
    let v = d.list(&[project("p", None)], Some("p"), None).unwrap();
    let many = entry(&v["projects"][0], "many");
    assert_eq!((&many["count"], &many["countMore"]), (&json!(2_000), &json!(true)));
    let deep = entry(&v["projects"][0], "deep");
    assert_eq!((&deep["count"], &deep["countMore"]), (&json!(1), &json!(true)));
}

// This Mac's disk refuses such a name.
#[cfg(target_os = "linux")]
#[test]
fn a_name_that_is_not_utf8_is_passed_over() {
    use std::os::unix::ffi::OsStrExt as _;
    let d = Disk::new();
    d.file("agents/house/files/p/ok.md", 1);
    std::fs::write(d.dir.join("agents/house/files/p").join(std::ffi::OsStr::from_bytes(b"bad\xff")), "x").unwrap();
    assert_eq!(d.names(&project("p", None)), ["ok.md"]);
}

async fn call(r: &Rig, who: &Caller, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, who, method, b).await
}

/// A registered project of its own with one file of the agent `house`, in the unit tests' own agents folder.
fn real_project() -> (String, PathBuf) {
    let id = format!("files-{}", uuid::Uuid::new_v4().simple());
    let agents = crate::kernel::folders(&dirs::home_dir().unwrap()).agents;
    assert!(agents.starts_with(std::env::temp_dir()), "never this computer's agents: {}", agents.display());
    let folder = agents.join("house/files").join(&id);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("quarterly-numbers.md"), "hi").unwrap();
    crate::agent::hq::remember_projects(&[project(&id, None)]);
    (id, folder)
}

async fn refused(r: &Rig, who: &Caller, project: &str, file: &str) {
    for (method, body) in [
        ("projectFiles", json!({})),
        ("projectFiles", json!({"project": project})),
        ("projectFileRead", json!({"project": project, "id": file, "offset": 0})),
    ] {
        let e = call(r, who, method, body).await.unwrap_err();
        assert!(e.is::<NotAllowed>() || e.is::<Forbidden>(), "{method}: {e:#}");
        let said = format!("{e:#}");
        assert!(!said.contains("quarterly") && !said.contains(project), "{said}");
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_owner_reads_them_and_no_member_or_room_person_does() {
    use crate::remote::members::{self, Listed};
    let r = Rig::new().await;
    r.hub.store.kv_set(crate::chat::room_people::FLAG, "on").unwrap();
    let house = r.owner_bot("house");
    let (id, folder) = real_project();

    let v = call(&r, &Caller::Local, "projectFiles", json!({"project": id})).await.unwrap();
    let file = entry(&v["projects"][0], "quarterly-numbers.md").clone();
    assert_eq!(file["agent"], json!(house));
    let body = json!({"project": id, "id": file["id"], "offset": 0});
    let read = call(&r, &Caller::Local, "projectFileRead", body).await.unwrap();
    assert_eq!(read, json!({"data": "aGk=", "size": 2}));
    let file = file["id"].as_str().unwrap();

    let made =
        call(&r, &Caller::Local, "createInvite", json!({"name": "Sam", "agents": {"house": "member"}})).await.unwrap();
    let listed = [Listed {
        membership_id: "mem_sam".into(),
        user_id: "user_sam".into(),
        invite_id: made["inviteId"].as_str().unwrap().to_owned(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    let phone = r.device("sam-phone", Some("sam"));
    refused(&r, &phone, &id, file).await;
    refused(&r, &r.unproven_device("sam-new", Some("sam")), &id, file).await;

    // With that very project shared with her.
    r.hub.store.set_person_projects("sam", std::slice::from_ref(&id)).unwrap();
    refused(&r, &phone, &id, file).await;

    // And seated in a room of the agent.
    let room = json!({"id": "", "kind": "group", "name": "Crew", "members": [house]});
    let room = r.hub.create_bot(serde_json::from_value(room).unwrap()).unwrap()["id"].as_str().unwrap().to_owned();
    call(&r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    refused(&r, &phone, &id, file).await;
    std::fs::remove_dir_all(folder).unwrap();
}

// The rig's bot guest joins through `bot_guests_tests`, which is Unix-only.
#[cfg(unix)]
#[tokio::test]
async fn a_bot_guest_gets_neither() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let rex = super::bot_guests_tests::active_bot(&r).await;
    let (id, folder) = real_project();
    refused(&r, &rex.caller, &id, "anything").await;
    std::fs::remove_dir_all(folder).unwrap();
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_deleted_agents_folder_is_not_listed() {
    let r = Rig::new().await;
    let house = r.owner_bot("house");
    let (id, folder) = real_project();
    r.hub.delete_bot(&house).unwrap();
    let v = call(&r, &Caller::Local, "projectFiles", json!({"project": id})).await.unwrap();
    assert_eq!(v["projects"][0]["files"], json!([]));
    std::fs::remove_dir_all(folder).unwrap();
}
