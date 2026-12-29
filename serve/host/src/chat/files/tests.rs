use super::*;
use crate::cards::resource::Roots;

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("kith-files-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn snapshots_preserve_binary_empty_and_hidden_files_after_source_changes() {
    let temp = Temp::new();
    for (name, data) in
        [("report.bin", vec![0, 255, 1, 128]), (".hidden", vec![]), ("no-extension", vec![42; CHUNK_SIZE + 13])]
    {
        std::fs::write(temp.0.join(name), &data).unwrap();
        let root = temp.0.join("snapshots");
        let mut saved = snapshot(&root, &temp.0, name, None, None, &AtomicBool::new(false)).unwrap();
        saved.commit();
        std::fs::remove_file(temp.0.join(name)).unwrap();
        let mut downloaded = read(&root, &saved.meta, 0).unwrap();
        if downloaded.len() < data.len() {
            downloaded.extend(read(&root, &saved.meta, CHUNK_SIZE as u64).unwrap());
        }
        assert_eq!(downloaded, data);
        assert_eq!(saved.meta.name, name);
        assert_eq!(saved.meta.size, data.len() as u64);
        assert_eq!(read(&root, &saved.meta, data.len() as u64).unwrap(), Vec::<u8>::new());
        assert!(read(&root, &saved.meta, data.len() as u64 + 1).is_err());
    }
}

#[test]
fn failures_and_unpublished_snapshots_leave_no_files() {
    let temp = Temp::new();
    let root = temp.0.join("snapshots");
    std::fs::write(temp.0.join("file"), [1]).unwrap();
    assert!(snapshot(&root, &temp.0, "missing", None, None, &AtomicBool::new(false)).is_err());
    assert!(snapshot(&root, &temp.0, ".", None, None, &AtomicBool::new(false)).is_err());
    assert!(snapshot(&root, &temp.0, "file", Some("../escape"), None, &AtomicBool::new(false)).is_err());
    assert!(snapshot(&root, &temp.0, "file", None, None, &AtomicBool::new(true)).is_err());
    let saved = snapshot(&root, &temp.0, "file", None, None, &AtomicBool::new(false)).unwrap();
    drop(saved);
    assert_eq!(std::fs::read_dir(root).unwrap().count(), 0);
}

#[test]
fn rejects_large_files_and_damaged_snapshots() {
    let temp = Temp::new();
    let root = temp.0.join("snapshots");
    let file = File::create(temp.0.join("large")).unwrap();
    file.set_len(MAX_FILE).unwrap();
    let exact = snapshot(&root, &temp.0, "large", None, None, &AtomicBool::new(false)).unwrap();
    assert_eq!(exact.meta.size, MAX_FILE);
    drop(exact);
    file.set_len(MAX_FILE + 1).unwrap();
    assert!(snapshot(&root, &temp.0, "large", None, None, &AtomicBool::new(false)).is_err());
    std::fs::write(temp.0.join("file"), [42]).unwrap();
    let saved = snapshot(&root, &temp.0, "file", None, None, &AtomicBool::new(false)).unwrap();
    std::fs::write(&saved.path, []).unwrap();
    assert!(read(&root, &saved.meta, 0).is_err());
    assert!(path(&root, "../file").is_err());
}

#[cfg(unix)]
#[test]
fn snapshot_reads_symlink_sources_but_never_symlink_storage_or_special_files() {
    use std::os::unix::fs::symlink;
    let temp = Temp::new();
    let root = temp.0.join("snapshots");
    std::fs::write(temp.0.join("file"), [42]).unwrap();
    symlink(temp.0.join("file"), temp.0.join("link")).unwrap();
    let saved = snapshot(&root, &temp.0, "link", Some("linked.dat"), None, &AtomicBool::new(false)).unwrap();
    std::fs::remove_file(&saved.path).unwrap();
    symlink(temp.0.join("file"), &saved.path).unwrap();
    assert!(read(&root, &saved.meta, 0).is_err());
    assert!(snapshot(&root, &temp.0, "/dev/null", Some("device"), None, &AtomicBool::new(false)).is_err());
}

#[test]
fn cancellation_during_copy_stops_before_reading_the_next_chunk() {
    struct CancellingReader<'a>(&'a AtomicBool, usize);
    impl std::io::Read for CancellingReader<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.1 += 1;
            self.0.store(true, Ordering::Release);
            buffer[0] = 42;
            Ok(1)
        }
    }
    let cancelled = AtomicBool::new(false);
    let mut reader = CancellingReader(&cancelled, 0);
    let mut output = Vec::new();
    assert!(copy(&mut reader, &mut output, &cancelled).is_err());
    assert_eq!(reader.1, 1);
    assert_eq!(output, [42]);
}

#[test]
fn names_never_carry_path_or_drive_syntax() {
    for bad in ["", ".", "..", "a/b", "a\\b", "C:evil.bat", "line\nbreak"] {
        assert!(name(bad).is_err(), "{bad:?}");
    }
    assert_eq!(name(".hidden").unwrap(), ".hidden");
}

#[test]
fn snapshot_all_keeps_order_and_a_bad_path_leaves_nothing() {
    let temp = Temp::new();
    let root = temp.0.join("snapshots");
    for n in ["a", "b", "c"] {
        std::fs::write(temp.0.join(n), n).unwrap();
    }
    let paths = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let cancelled = AtomicBool::new(false);
    let saved = snapshot_all(
        Layout::Flat,
        &root,
        &temp.0,
        &paths(&["c", "a", "b", "a"]),
        None,
        &Reach::new([temp.0.clone()], Roots::default()),
        &cancelled,
    )
    .unwrap();
    let names: Vec<_> = saved.iter().map(|s| s.meta.name.as_str()).collect();
    assert_eq!(names, ["c", "a", "b", "a"]);
    drop(saved);
    let error = snapshot_all(
        Layout::Flat,
        &root,
        &temp.0,
        &paths(&["a", "missing", "b"]),
        None,
        &Reach::new([temp.0.clone()], Roots::default()),
        &cancelled,
    )
    .err()
    .unwrap();
    assert!(format!("{error:#}").contains("missing"));
    assert_eq!(std::fs::read_dir(root).unwrap().count(), 0);
}

/// N1: `send_file` never copies a secret into a chat, nor anything outside the run's folders, however it is spelled.
#[cfg(unix)]
#[test]
fn send_file_reaches_only_the_runs_folders_and_never_a_secret() {
    use std::os::unix::fs::symlink;
    let temp = Temp::new();
    let base = temp.0.canonicalize().unwrap();
    let (kith, work, outside) = (base.join("kith"), base.join("work"), base.join("outside"));
    for dir in
        [kith.join("secrets"), kith.join("serve"), kith.join("agents/coder/files"), work.clone(), outside.clone()]
    {
        std::fs::create_dir_all(dir).unwrap();
    }
    for file in [
        kith.join("secrets/auth.json"),
        kith.join("serve/token"),
        kith.join("agents/coder/files/render.png"),
        work.join("out.png"),
        outside.join("notes.txt"),
    ] {
        std::fs::write(file, "x").unwrap();
    }
    symlink(kith.join("secrets/auth.json"), work.join("auth-link")).unwrap();
    symlink(outside.join("notes.txt"), work.join("notes-link")).unwrap();
    // An owner run: its working folder, and the Kith folder its launch adds (which holds the agent's files folder).
    let reach = Reach::new([work.clone(), kith.clone()], Roots::new(vec![kith.clone()]));
    let root = base.join("snapshots");
    let share = |source: &str| {
        snapshot_all(Layout::Flat, &root, &work, &[source.to_owned()], None, &reach, &AtomicBool::new(false))
    };
    let refused = |source: &str, why: &str| {
        let error = format!("{:#}", share(source).err().unwrap_or_else(|| panic!("{source} was shared")));
        assert!(error.contains(why), "{source}: {error}");
    };
    let secret = kith.join("secrets/auth.json").to_string_lossy().into_owned();
    refused(&secret, "secrets list");
    refused("../kith/secrets/auth.json", "secrets list");
    refused("../kith/serve/token", "secrets list");
    refused("auth-link", "secrets list");
    refused(&outside.join("notes.txt").to_string_lossy(), "outside this run's folders");
    refused("../outside/notes.txt", "outside this run's folders");
    refused("notes-link", "outside this run's folders");
    refused("/etc/hosts", "outside this run's folders");
    assert_eq!(std::fs::read_dir(&root).map_or(0, Iterator::count), 0, "a refused share leaves no copy");
    let sent = share("out.png").unwrap();
    assert_eq!(sent[0].meta.name, "out.png");
    let render = kith.join("agents/coder/files/render.png").to_string_lossy().into_owned();
    assert_eq!(share(&render).unwrap()[0].meta.name, "render.png");
}

/// A confined run's folders: a guest's launch adds the whole people folder and denies the others' files in it.
#[cfg(unix)]
struct Box_ {
    temp: Temp,
    base: PathBuf,
    work: PathBuf,
    confinement: Confinement,
}

#[cfg(unix)]
impl Box_ {
    fn new() -> Self {
        let temp = Temp::new();
        let base = temp.0.canonicalize().unwrap();
        for file in [
            "work/sub/out.png",
            "people/sam.md",
            "people/kim.md",
            "agents/house/files/people/sam/draw.png",
            "agents/house/files/owner.png",
            "outside/sub/out.png",
            "kith/secrets/auth.json",
        ] {
            std::fs::create_dir_all(base.join(file).parent().unwrap()).unwrap();
            std::fs::write(base.join(file), file).unwrap();
        }
        let work = base.join("work");
        let roots = [work.clone(), base.join("people"), base.join("agents/house/files/people/sam"), base.join("kith")];
        let denies = vec![PathBuf::from("/"), base.join("people/kim.md"), base.join("agents")];
        let confinement = Confinement::new(roots, Some(denies));
        Self { temp, base, work, confinement }
    }

    fn reach(&self) -> Reach {
        Reach::confined(self.confinement.clone(), Roots::new(vec![self.base.join("kith")]))
    }

    /// The refusal of `source`, without the part that names what was asked.
    fn refusal(&self, reach: &Reach, source: &str) -> Option<String> {
        let root = self.temp.0.join("snapshots");
        let result = snapshot(&root, &self.work, source, None, Some(reach), &AtomicBool::new(false));
        result.err().map(|e| format!("{e:#}"))
    }
}

#[cfg(unix)]
#[test]
fn a_confined_run_sends_only_what_its_launch_could_read_and_is_refused_in_one_wording() {
    let b = Box_::new();
    let reach = b.reach();
    let at = |p: &str| b.base.join(p).to_string_lossy().into_owned();
    assert_eq!(b.refusal(&reach, "sub/out.png"), None);
    assert_eq!(b.refusal(&reach, &at("people/sam.md")), None);
    assert_eq!(b.refusal(&reach, &at("agents/house/files/people/sam/draw.png")), None, "a root deeper than a deny");
    let refused: Vec<String> = [
        at("people/kim.md"),
        at("agents/house/files/owner.png"),
        at("outside/sub/out.png"),
        at("outside/nothing-here"),
        at("work/nothing-here"),
        at("kith/secrets/auth.json"),
        "/etc/hosts".to_owned(),
    ]
    .iter()
    .map(|source| b.refusal(&reach, source).unwrap_or_else(|| panic!("{source} was shared")))
    .collect();
    assert!(refused.iter().all(|r| r == &refused[0]), "{refused:?}");
    assert!(refused[0].contains("copy it into your files folder"), "{}", refused[0]);
    // A tie is a deny, and a launch that printed no list opens nothing.
    let roots = Roots::default();
    for confinement in [
        Confinement::new([b.work.clone()], Some(vec![b.work.clone()])),
        Confinement::new([b.work.clone()], None),
        Confinement::default(),
    ] {
        let reach = Reach::confined(confinement, roots.clone());
        assert_eq!(b.refusal(&reach, "sub/out.png").as_ref(), Some(&refused[0]));
    }
}

#[cfg(unix)]
#[test]
fn a_folder_swapped_for_a_link_after_the_check_is_caught_on_the_open_file() {
    use std::os::unix::fs::symlink;
    let b = Box_::new();
    let confined = b.reach();
    let owner = Reach::new([b.work.clone()], Roots::new(vec![b.base.join("kith")]));
    let found = confined.locate(&b.work.join("sub/out.png")).unwrap();
    assert!(confined.open(&found).is_ok());
    std::fs::rename(b.work.join("sub"), b.work.join("old")).unwrap();
    symlink(b.base.join("outside/sub"), b.work.join("sub")).unwrap();
    assert!(confined.open(&found).is_err(), "outside now");
    // The owner is held to the secrets list here, and to nothing new.
    assert!(owner.open(&found).is_ok());
    std::fs::remove_file(b.work.join("sub")).unwrap();
    symlink(b.base.join("kith/secrets"), b.work.join("sub")).unwrap();
    std::fs::write(b.base.join("kith/secrets/out.png"), "key").unwrap();
    assert!(format!("{:#}", owner.open(&found).unwrap_err()).contains("secrets list"));
    assert!(confined.open(&found).is_err());
}

#[cfg(unix)]
#[test]
fn a_confined_run_is_told_to_copy_a_hard_link_and_the_owner_sends_it() {
    let b = Box_::new();
    std::fs::hard_link(b.base.join("people/kim.md"), b.work.join("mine.md")).unwrap();
    let why = b.refusal(&b.reach(), "mine.md").expect("refused");
    assert!(why.contains("hard link") && why.contains("copy it into your files folder"), "{why}");
    assert_eq!(b.refusal(&Reach::new([b.work.clone()], Roots::default()), "mine.md"), None);
}

#[test]
fn a_room_file_is_kept_in_a_folder_of_its_own_under_its_name() {
    let temp = Temp::new();
    let root = temp.0.join("snapshots");
    std::fs::write(temp.0.join("art.png"), "drawn").unwrap();
    let reach = Reach::new([temp.0.clone()], Roots::default());
    let cancelled = AtomicBool::new(false);
    let sources = ["art.png".to_owned()];
    let send = |display: Option<&str>| {
        let mut saved =
            snapshot_all(Layout::Folder, &root, &temp.0, &sources, display, &reach, &cancelled).unwrap().remove(0);
        saved.commit();
        saved.meta.clone()
    };
    let (first, again) = (send(None), send(None));
    assert_ne!(first.id, again.id, "the same name twice is two files");
    let at = root.join(&first.id).join("art.png");
    assert_eq!(std::fs::read(&at).unwrap(), b"drawn");
    assert_eq!(folder_file(&root, &first), Some(at.clone()));
    assert_eq!(read(&root, &first, 0).unwrap(), b"drawn");
    // Hidden, and able to reorder or break the line that names it: stored otherwise, listed as sent.
    for (display, stored) in [(".env", "_env"), ("a\u{202e}gnp.exe", "a_gnp.exe"), ("a\u{2028}b\u{2066}c", "a_b_c")] {
        let meta = send(Some(display));
        assert_eq!(meta.name, display);
        assert_eq!(folder_file(&root, &meta), Some(root.join(&meta.id).join(stored)), "{display:?}");
        assert_eq!(read(&root, &meta, 0).unwrap(), b"drawn");
    }
    // A flat file still opens for people, and is no file to name to a run.
    let flat = snapshot(&root, &temp.0, "art.png", None, None, &cancelled).map(|mut s| {
        s.commit();
        s.meta.clone()
    });
    let flat = flat.unwrap();
    assert_eq!(read(&root, &flat, 0).unwrap(), b"drawn");
    assert_eq!(folder_file(&root, &flat), None);
    std::fs::remove_file(&at).unwrap();
    assert_eq!(folder_file(&root, &first), None, "gone");
    assert!(read(&root, &first, 0).is_err());
}

#[cfg(unix)]
#[test]
fn a_room_file_is_not_read_through_a_link() {
    use std::os::unix::fs::symlink;
    let temp = Temp::new();
    let root = temp.0.join("snapshots");
    std::fs::write(temp.0.join("art.png"), "drawn").unwrap();
    let reach = Reach::new([temp.0.clone()], Roots::default());
    let saved =
        snapshot_all(Layout::Folder, &root, &temp.0, &["art.png".to_owned()], None, &reach, &AtomicBool::new(false))
            .unwrap();
    let meta = saved[0].meta.clone();
    let folder = root.join(&meta.id);
    // The file, then the folder, swapped for a link to a copy of the same size.
    let other = temp.0.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("art.png"), "other").unwrap();
    std::fs::remove_file(folder.join("art.png")).unwrap();
    symlink(other.join("art.png"), folder.join("art.png")).unwrap();
    assert!(read(&root, &meta, 0).is_err());
    assert_eq!(folder_file(&root, &meta), None);
    std::fs::remove_dir_all(&folder).unwrap();
    symlink(&other, &folder).unwrap();
    assert!(read(&root, &meta, 0).is_err());
    assert_eq!(folder_file(&root, &meta), None);
}

#[test]
fn a_room_send_that_fails_leaves_no_folder_behind() {
    let temp = Temp::new();
    let root = temp.0.join("snapshots");
    std::fs::write(temp.0.join("a"), "a").unwrap();
    let reach = Reach::new([temp.0.clone()], Roots::default());
    let send = |sources: &[&str], cancelled: bool| {
        let sources: Vec<String> = sources.iter().map(|s| (*s).to_owned()).collect();
        let cancelled = AtomicBool::new(cancelled);
        snapshot_all(Layout::Folder, &root, &temp.0, &sources, None, &reach, &cancelled)
    };
    assert!(send(&["a", "missing"], false).is_err());
    assert!(send(&["a"], true).is_err());
    drop(send(&["a", "a"], false).unwrap());
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    // Between making the folder and the rename into it.
    let (partial, folder) = (root.join("x.partial"), root.join("x"));
    std::fs::write(&partial, "a").unwrap();
    std::fs::create_dir(&folder).unwrap();
    let meta = SharedFile { id: "x".into(), name: "a".into(), size: 1, sha256: String::new() };
    drop(Snapshot { meta, path: partial, folder: Some(folder), committed: false });
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
}
