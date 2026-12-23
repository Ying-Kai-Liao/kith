//! Files sent with a message. A client uploads each file in chunks (the channel caps a
//! message at 1 MiB), then names the uploads in `send`; the agent gets their paths.

use crate::agent::workspace;
use crate::api::UserError;
use crate::service;
use crate::store::BotConfig;
use anyhow::{Context as _, Result, bail};
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Largest file accepted.
pub const MAX_FILE: u64 = 100 * 1024 * 1024;

/// Inside a personal workspace, so reading an upload needs no extra approval.
/// A group (no workspace) keeps its members' shared files in its data folder.
pub fn root(cfg: &BotConfig) -> PathBuf {
    if workspace::is_managed(cfg) {
        Path::new(&cfg.cwd).join("uploads")
    } else {
        service::data_dir().join("bots").join(&cfg.id).join("uploads")
    }
}

/// `uploads/<upload id>/`, the id checked so it can't leave the folder.
fn dir(root: &Path, upload: &str) -> Result<PathBuf> {
    uuid::Uuid::parse_str(upload).context("invalid upload id")?;
    Ok(root.join(upload.to_ascii_lowercase()))
}

/// The file's own name only: no folders, no hidden or empty names.
fn clean_name(name: &str) -> Result<String> {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default().trim();
    if name.len() > 200 {
        return Err(UserError("That file's name is too long. Shorten it and send the file again.".into()).into());
    }
    if name.is_empty() || name.starts_with('.') {
        return Err(UserError(
            "A file with that name can't be sent here. Rename it and send it again.".into(),
        )
        .into());
    }
    Ok(name.to_owned())
}

/// Most bytes one invited person may keep in uploads (all chats, all files), so a guest can't fill the disk.
/// The owner has no limit. A guest already over it keeps their files but can't add more. Checked per chunk against what
/// is on disk, so two chunks racing can overshoot by about a chunk (1 MiB each); that is accepted.
pub const GUEST_QUOTA: u64 = 1024 * 1024 * 1024;

/// Who is uploading: the owner (no limit) or an invited person, whose bytes count against [`GUEST_QUOTA`].
#[derive(Clone, Copy)]
pub enum Uploader<'a> {
    Owner,
    Guest(&'a str),
}

/// Marks who an upload folder belongs to (a hidden file, so `resolve` and file names never meet it).
const OWNER_MARK: &str = ".by";

/// Who the upload `upload` under `root` belongs to: the invited person that began it, `None` for the owner's (no mark) and
/// for an upload that isn't there.
pub fn uploaded_by(root: &Path, upload: &str) -> Option<String> {
    let dir = dir(root, upload).ok()?;
    // A mark read through a link would be another folder's, so neither the folders nor the mark may be one.
    real_dir(root, &dir).ok()?;
    let mut mark = open_file(root, &dir, OsStr::new(OWNER_MARK)).ok()?;
    if !mark.metadata().ok()?.is_file() {
        return None;
    }
    let mut by = String::new();
    std::io::Read::read_to_string(&mut mark, &mut by).ok()?;
    Some(by)
}

/// Bytes the guest keeps under `root`: the files of every upload folder marked as theirs.
fn used_by(root: &Path, person: &str) -> u64 {
    let Ok(dirs) = std::fs::read_dir(root) else { return 0 };
    dirs.filter_map(Result::ok)
        .filter(|d| d.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|d| std::fs::read_to_string(d.path().join(OWNER_MARK)).is_ok_and(|by| by == person))
        .filter_map(|d| std::fs::read_dir(d.path()).ok())
        .flat_map(|files| files.filter_map(Result::ok))
        .filter(|f| !f.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|f| f.metadata().ok().filter(std::fs::Metadata::is_file).map(|m| m.len()))
        .sum()
}

fn not_link(folder: &Path) -> Result<()> {
    if std::fs::symlink_metadata(folder).context("checking the upload folder")?.file_type().is_symlink() {
        bail!("the upload folder is a symlink");
    }
    Ok(())
}

/// The rule for an upload folder, read or written: the root and the folder are real folders and the folder resolves to a
/// direct child of the root, so a link planted there can't send the host elsewhere. Links above the root are fine.
fn real_dir(root: &Path, dir: &Path) -> Result<()> {
    not_link(root)?;
    not_link(dir)?;
    let (real_root, real_dir) = (root.canonicalize()?, dir.canonicalize()?);
    if real_dir.parent() != Some(real_root.as_path()) {
        bail!("the upload folder is outside the uploads folder");
    }
    Ok(())
}

/// `uploads/<id>/`, made without following a symlink ([`real_dir`]).
fn safe_dir(root: &Path, dir: &Path) -> Result<bool> {
    std::fs::create_dir_all(root).context("creating the upload folder")?;
    // Before the folder is made, so nothing is made through a linked root.
    not_link(root)?;
    let fresh = match std::fs::create_dir(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e).context("creating the upload folder"),
        made => made.is_ok(),
    };
    real_dir(root, dir)?;
    Ok(fresh)
}

/// Appends one chunk at `offset`. A repeated chunk (a retry) is accepted as is.
/// Returns the attachment once `done`.
pub fn append(
    root: &Path,
    upload: &str,
    name: &str,
    offset: u64,
    data: &[u8],
    done: bool,
    who: Uploader,
) -> Result<Option<Value>> {
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt as _;
    let dir = dir(root, upload)?;
    let path = dir.join(clean_name(name)?);
    let fresh = safe_dir(root, &dir)?;
    // An invited person starts an upload folder or goes on with their own, never someone else's or the owner's (an unmarked one):
    // the id of a file is shown to everyone who sees its message, so it is no proof that the file is theirs. The folder's mark is
    // written as the folder is made, so two people naming one new id can't both win it.
    if let Uploader::Guest(person) = who {
        if fresh {
            if let Err(e) = std::fs::write(dir.join(OWNER_MARK), person) {
                let _ = std::fs::remove_dir(&dir);
                return Err(e).context("marking the upload");
            }
        } else if std::fs::read_to_string(dir.join(OWNER_MARK)).ok().as_deref() != Some(person) {
            return Err(UserError("That file isn't yours to add to.".into()).into());
        }
    }
    // A link in the file's place is refused, whatever it points at.
    let (len, exists) = match std::fs::symlink_metadata(&path) {
        Ok(m) if !m.is_file() => bail!("the upload is not a regular file"),
        Ok(m) => (m.len(), true),
        Err(_) => (0, false),
    };
    let end = offset + data.len() as u64;
    if end > MAX_FILE {
        return Err(UserError(format!("That file is too big. The most is {} MB.", MAX_FILE / 1024 / 1024)).into());
    }
    if offset == len {
        if let Uploader::Guest(person) = who
            && used_by(root, person) + data.len() as u64 > GUEST_QUOTA
        {
            // Nothing was kept: the folder this refusal made is not left marked as theirs.
            if fresh {
                let _ = std::fs::remove_dir_all(&dir);
            }
            return Err(UserError(format!(
                "Upload limit reached: you can keep up to {} MB of files here.",
                GUEST_QUOTA / 1024 / 1024
            ))
            .into());
        }
        let mut opts = std::fs::OpenOptions::new();
        #[cfg(unix)]
        opts.custom_flags(libc::O_NOFOLLOW);
        // Windows has no O_NOFOLLOW: a link is opened itself and refused on the open handle (no check-then-open gap).
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            opts.custom_flags(crate::hqmem::FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let created = !exists;
        let mut file = if created { opts.write(true).create_new(true) } else { opts.append(true) }
            .open(&path)
            .context("opening the upload")?;
        #[cfg(windows)]
        // Fails closed: metadata that can't be read is refused like a reparse point.
        if !file.metadata().is_ok_and(|m| !crate::hqmem::is_reparse_point(&m)) {
            bail!(
                "the upload is a link or a cloud or placeholder file (reparse point), or can't be inspected; kith won't write to it"
            );
        }
        if let Err(e) = file.write_all(data) {
            // Roll back the partial chunk so it isn't counted or half-kept.
            if created {
                let _ = std::fs::remove_file(&path);
            } else {
                let _ = file.set_len(len);
            }
            return Err(e).context("writing the upload");
        }
    } else if end != len {
        bail!("upload out of order: at {len}, got {offset}");
    }
    Ok(done.then(|| json!({"id": upload, "name": path.file_name().map(|n| n.to_string_lossy()), "size": end})))
}

/// A finished upload: its path and chat metadata.
pub fn resolve(root: &Path, upload: &str) -> Result<(PathBuf, Value)> {
    let dir = dir(root, upload)?;
    real_dir(root, &dir).context("unknown upload")?;
    let file = std::fs::read_dir(&dir)
        .context("unknown upload")?
        .filter_map(Result::ok)
        .find(|e| e.file_type().is_ok_and(|t| t.is_file()) && !e.file_name().to_string_lossy().starts_with('.'))
        .context("empty upload")?;
    let size = file.metadata().map_or(0, |m| m.len());
    let name = file.file_name().to_string_lossy().into_owned();
    Ok((file.path(), json!({"id": upload, "name": name, "size": size})))
}

/// Where a sent attachment (`{id, name}` chat metadata) lives, without touching the disk.
pub fn path_of(root: &Path, meta: &Value) -> Option<PathBuf> {
    let name = clean_name(meta["name"].as_str()?).ok()?;
    Some(dir(root, meta["id"].as_str()?).ok()?.join(name))
}

/// Up to `len` bytes of a finished upload from `offset`, and its full size.
pub fn read(root: &Path, upload: &str, offset: u64, len: usize) -> Result<(Vec<u8>, u64)> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let (path, _) = resolve(root, upload)?;
    let name = path.file_name().context("empty upload")?;
    let mut file = open_file(root, &dir(root, upload)?, name).context("opening the upload")?;
    // Asked of the open handle: what `resolve` saw may have been swapped since.
    let meta = file.metadata().context("reading the upload")?;
    if !meta.is_file() {
        bail!("the upload is not a regular file");
    }
    let size = meta.len();
    file.seek(SeekFrom::Start(offset)).context("reading the upload")?;
    let mut data = Vec::with_capacity(len);
    file.take(len as u64).read_to_end(&mut data).context("reading the upload")?;
    Ok((data, size))
}

/// Opens `dir/name` for reading, `dir` being a folder directly in `root`, following no link in any of the three: each is
/// opened relative to the one before it, so a link swapped in after [`resolve`] looked is refused too.
#[cfg(unix)]
fn open_file(root: &Path, dir: &Path, name: &OsStr) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let root = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY).open(root)?;
    let dir = open_at(&root, dir.file_name().unwrap_or_default(), libc::O_DIRECTORY)?;
    // Without O_NONBLOCK a pipe put in the file's place would hold the open forever.
    open_at(&dir, name, libc::O_NONBLOCK)
}

/// `openat` for reading the entry `name` of the open folder `dir`, a link refused.
#[cfg(unix)]
fn open_at(dir: &File, name: &OsStr, flags: libc::c_int) -> std::io::Result<File> {
    use std::os::fd::{AsRawFd as _, FromRawFd as _};
    use std::os::unix::ffi::OsStrExt as _;
    let name = std::ffi::CString::new(name.as_bytes())?;
    let flags = flags | libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // SAFETY: `name` is NUL-terminated and `dir` stays open for the call.
    let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: a descriptor just opened, owned by nothing else.
    Ok(unsafe { File::from_raw_fd(fd) })
}

/// Windows has no `openat`: the file is opened itself if it is a link and refused on the open handle, as `append` does.
/// The folders are as [`resolve`] checked them.
#[cfg(windows)]
fn open_file(_root: &Path, dir: &Path, name: &OsStr) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt as _;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(crate::hqmem::FILE_FLAG_OPEN_REPARSE_POINT)
        .open(dir.join(name))?;
    if crate::hqmem::is_reparse_point(&file.metadata()?) {
        return Err(std::io::Error::other("the upload is a link or a placeholder file (reparse point)"));
    }
    Ok(file)
}

/// What the agent reads after the message text.
pub fn prompt_suffix(paths: &[PathBuf]) -> String {
    let list: Vec<String> = paths.iter().map(|p| format!("- {}", p.display())).collect();
    format!("\n\n[Attached files — read them from these paths]\n{}", list.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_inside_the_folder() {
        assert_eq!(clean_name("../../etc/passwd").expect("last component"), "passwd");
        assert_eq!(clean_name("C:\\x\\photo.jpg").expect("last component"), "photo.jpg");
        assert!(clean_name("..").is_err());
        assert!(clean_name(".ssh").is_err());
        assert!(clean_name("dir/").is_err());
    }

    #[test]
    fn chunks_append_and_retries_are_idempotent() {
        let root = std::env::temp_dir().join(format!("kith-uploads-{}", uuid::Uuid::new_v4()));
        let root = root.as_path();
        let id = uuid::Uuid::new_v4().to_string();
        assert!(dir(root, "../x").is_err());
        assert!(append(root, &id, "a.txt", 0, b"hello ", false, Uploader::Owner).expect("first").is_none());
        assert!(append(root, &id, "a.txt", 0, b"hello ", false, Uploader::Owner).is_ok(), "retry of the first chunk");
        assert!(append(root, &id, "a.txt", 3, b"xx", false, Uploader::Owner).is_err(), "out of order");
        let done = append(root, &id, "a.txt", 6, b"world", true, Uploader::Owner).expect("last").expect("done");
        assert_eq!(done["size"], 11);
        let (path, meta) = resolve(root, &id).expect("resolve");
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "hello world");
        assert_eq!(meta["name"], "a.txt");
        assert_eq!(read(root, &id, 6, 100).expect("read"), (b"world".to_vec(), 11));
        assert!(path.starts_with(root));
        assert_eq!(path_of(root, &done), Some(path));
        let _ = std::fs::remove_dir_all(root);
    }

    fn tmp() -> PathBuf {
        std::env::temp_dir().join(format!("kith-uploads-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn a_guest_over_quota_is_refused_and_the_owner_is_not() {
        let root = tmp();
        let id = uuid::Uuid::new_v4().to_string();
        // Fill the guest's quota with a sparse file, as if a past upload had kept that much.
        append(&root, &id, "big.bin", 0, b"x", false, Uploader::Guest("p1")).expect("first");
        let f = std::fs::OpenOptions::new().write(true).open(root.join(&id).join("big.bin")).expect("open");
        f.set_len(GUEST_QUOTA).expect("size");
        let other = uuid::Uuid::new_v4().to_string();
        let err = append(&root, &other, "a.txt", 0, b"hi", true, Uploader::Guest("p1")).expect_err("over");
        assert!(err.to_string().starts_with("Upload limit reached"), "{err}");
        assert!(append(&root, &other, "a.txt", 0, b"hi", true, Uploader::Guest("p2")).is_ok(), "another person");
        let third = uuid::Uuid::new_v4().to_string();
        assert!(append(&root, &third, "a.txt", 0, b"hi", true, Uploader::Owner).is_ok(), "owner has no quota");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_person_goes_on_only_with_their_own_upload() {
        let root = tmp();
        let (owners, theirs) = (uuid::Uuid::new_v4().to_string(), uuid::Uuid::new_v4().to_string());
        append(&root, &owners, "o.txt", 0, b"kai", true, Uploader::Owner).unwrap();
        append(&root, &theirs, "t.txt", 0, b"ann", false, Uploader::Guest("ann")).unwrap();
        for who in ["sam", "ann"] {
            // Another name or the same one, at the end of the file: nothing is added to the owner's.
            assert!(append(&root, &owners, "o.txt", 3, b"x", true, Uploader::Guest(who)).is_err(), "{who}");
            assert!(append(&root, &owners, "evil.txt", 0, b"x", true, Uploader::Guest(who)).is_err(), "{who}");
        }
        assert!(append(&root, &theirs, "t.txt", 3, b"x", true, Uploader::Guest("sam")).is_err(), "another person's");
        assert!(append(&root, &theirs, "t.txt", 3, b"yz", true, Uploader::Guest("ann")).is_ok(), "their own goes on");
        assert_eq!(read(&root, &owners, 0, 10).unwrap().0, b"kai");
        assert_eq!(read(&root, &theirs, 0, 10).unwrap().0, b"annyz");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A finished upload of `secret.txt` in a folder of its own, which the tests then point a link at.
    #[cfg(unix)]
    fn elsewhere() -> (PathBuf, String) {
        let root = tmp();
        let id = uuid::Uuid::new_v4().to_string();
        append(&root, &id, "secret.txt", 0, b"secret", true, Uploader::Guest("ann")).expect("upload");
        (root, id)
    }

    #[cfg(unix)]
    fn refused(root: &Path, id: &str) {
        assert!(resolve(root, id).is_err(), "resolve");
        assert!(read(root, id, 0, 100).is_err(), "read");
        assert_eq!(uploaded_by(root, id), None, "a mark read through a link");
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_upload_folder_is_not_read() {
        let (other, theirs) = elsewhere();
        let root = tmp();
        std::fs::create_dir_all(&root).expect("root");
        let id = uuid::Uuid::new_v4().to_string();
        std::os::unix::fs::symlink(other.join(&theirs), root.join(&id)).expect("link");
        refused(&root, &id);
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&other);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_uploads_folder_is_not_read() {
        let (other, theirs) = elsewhere();
        let root = tmp();
        std::os::unix::fs::symlink(&other, &root).expect("link");
        refused(&root, &theirs);
        let _ = std::fs::remove_file(&root);
        let _ = std::fs::remove_dir_all(&other);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_file_is_not_read() {
        let (other, theirs) = elsewhere();
        let root = tmp();
        let id = uuid::Uuid::new_v4().to_string();
        std::fs::create_dir_all(root.join(&id)).expect("dir");
        std::os::unix::fs::symlink(other.join(&theirs).join("secret.txt"), root.join(&id).join("a.txt")).expect("link");
        assert!(resolve(&root, &id).is_err(), "resolve");
        assert!(read(&root, &id, 0, 100).is_err(), "read");
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&other);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_owner_mark_is_not_read() {
        let (other, theirs) = elsewhere();
        let root = tmp();
        let id = uuid::Uuid::new_v4().to_string();
        std::fs::create_dir_all(root.join(&id)).expect("dir");
        std::os::unix::fs::symlink(other.join(&theirs).join(OWNER_MARK), root.join(&id).join(OWNER_MARK))
            .expect("link");
        assert_eq!(uploaded_by(&root, &id), None);
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&other);
    }

    /// What `read` opens with: a link that appears after `resolve` has looked is refused by the open itself.
    #[cfg(unix)]
    #[test]
    fn the_open_follows_no_link() {
        let (other, theirs) = elsewhere();
        let secret = OsStr::new("secret.txt");
        assert!(open_file(&other, &other.join(&theirs), secret).is_ok(), "a normal file opens");
        let root = tmp();
        std::os::unix::fs::symlink(&other, &root).expect("root link");
        assert!(open_file(&root, &root.join(&theirs), secret).is_err(), "linked root");
        std::fs::remove_file(&root).expect("unlink");
        std::fs::create_dir_all(root.join("real")).expect("dir");
        std::os::unix::fs::symlink(other.join(&theirs), root.join("linked")).expect("folder link");
        assert!(open_file(&root, &root.join("linked"), secret).is_err(), "linked folder");
        std::os::unix::fs::symlink(other.join(&theirs).join("secret.txt"), root.join("real").join("a.txt"))
            .expect("file link");
        assert!(open_file(&root, &root.join("real"), OsStr::new("a.txt")).is_err(), "linked file");
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&other);
    }

    /// The data folder itself may sit behind a link (macOS's /var).
    #[cfg(unix)]
    #[test]
    fn a_link_above_the_uploads_folder_is_fine() {
        let (real, link) = (tmp(), tmp());
        std::fs::create_dir_all(&real).expect("real");
        std::os::unix::fs::symlink(&real, &link).expect("link");
        let root = link.join("uploads");
        let id = uuid::Uuid::new_v4().to_string().to_uppercase();
        append(&root, &id, "a.txt", 0, b"hi", true, Uploader::Guest("ann")).expect("upload");
        assert_eq!(read(&root, &id, 0, 100).expect("read"), (b"hi".to_vec(), 2));
        assert_eq!(uploaded_by(&root, &id).as_deref(), Some("ann"));
        let _ = std::fs::remove_file(&link);
        let _ = std::fs::remove_dir_all(&real);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_file_or_folder_is_refused() {
        let root = tmp();
        let outside = tmp();
        std::fs::create_dir_all(&outside).expect("outside");
        std::fs::create_dir_all(&root).expect("root");
        // A link where the upload folder goes.
        let id = uuid::Uuid::new_v4().to_string();
        std::os::unix::fs::symlink(&outside, root.join(&id)).expect("link");
        assert!(append(&root, &id, "a.txt", 0, b"x", true, Uploader::Owner).is_err());
        // A link where the file goes, dangling or not.
        let id = uuid::Uuid::new_v4().to_string();
        std::fs::create_dir_all(root.join(&id)).expect("dir");
        let target = outside.join("victim");
        std::os::unix::fs::symlink(&target, root.join(&id).join("a.txt")).expect("link");
        assert!(append(&root, &id, "a.txt", 0, b"x", true, Uploader::Owner).is_err());
        assert!(!target.exists(), "nothing was written through the link");
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);
    }
}
