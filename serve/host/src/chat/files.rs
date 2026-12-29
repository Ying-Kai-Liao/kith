//! Immutable snapshots explicitly published by a bot, independent of its workspace.
//!
//! Kept as `bots/<chat>/files/<id>`, except a file sent in a group room ([`Layout::Folder`]):
//! `bots/<room>/files/<id>/<stored name>`, a folder of its own that a confined run of the room can be given to read
//! (core/kernel launch settings, `room_files_dirs`), with the file under a name its tools know the kind of.
use crate::chat::uploads::MAX_FILE;
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

mod reach;
pub use reach::{Confinement, Reach};

pub const CHUNK_SIZE: usize = 384 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SharedFile {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

/// Removes an unpublished snapshot on every failure, including a dropped actor.
pub struct Snapshot {
    pub meta: SharedFile,
    path: PathBuf,
    /// The file's own folder ([`Layout::Folder`]), once it is made.
    folder: Option<PathBuf>,
    committed: bool,
}

/// Where in the files root a snapshot is kept.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// `<id>`: a chat's own sends, the run outbox, the Feed's pages and pictures. No run is given one to read.
    Flat,
    /// `<id>/<stored name>` ([`stored_name`]): a file sent in a group room.
    Folder,
}

impl Snapshot {
    pub fn commit(&mut self) {
        self.committed = true;
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        if !self.committed {
            let _ = std::fs::remove_file(&self.path);
            if let Some(folder) = &self.folder {
                let _ = std::fs::remove_dir(folder);
            }
        }
    }
}

pub fn root(bot: &str) -> PathBuf {
    crate::service::data_dir().join("bots").join(bot).join("files")
}

pub(crate) fn path(root: &Path, id: &str) -> Result<PathBuf> {
    let id = uuid::Uuid::parse_str(id).context("invalid file id")?;
    Ok(root.join(id.to_string()))
}

/// Display names never control storage paths; hidden and extensionless files are valid.
pub fn name(value: &str) -> Result<String> {
    ensure!(!value.is_empty() && value.len() <= 200, "file name must be 1–200 bytes");
    ensure!(
        value != "." && value != ".." && !value.contains(['/', '\\', ':']) && !value.chars().any(char::is_control),
        "invalid file name"
    );
    Ok(value.to_owned())
}

/// The name a [`Layout::Folder`] file is stored under: the display name, so that what it ends in says what it is, but
/// never a hidden file, and never one that breaks or reorders the prompt line naming its path.
pub fn stored_name(display: &str) -> String {
    let odd = |c| matches!(c, '\u{2028}' | '\u{2029}' | '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    display.chars().enumerate().map(|(i, c)| if odd(c) || (i == 0 && c == '.') { '_' } else { c }).collect()
}

/// Where `meta`'s bytes are in `root`: in its own folder when there is one, else flat.
pub(crate) fn stored_path(root: &Path, meta: &SharedFile) -> Result<PathBuf> {
    let at = path(root, &meta.id)?;
    if std::fs::symlink_metadata(&at).is_ok_and(|m| m.is_dir()) {
        return Ok(at.join(stored_name(&name(&meta.name)?)));
    }
    Ok(at)
}

/// Also how the owner's project files are read (`api::project_files`).
pub(crate) fn open_regular(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    ensure!(std::fs::symlink_metadata(path)?.file_type().is_file(), "only regular files can be shared");
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options.open(path).context("opening the file")?;
    ensure!(file.metadata()?.is_file(), "only regular files can be shared");
    Ok(file)
}

/// Blocking, bounded-memory copy. Call on a blocking worker, never the bot actor. `reach`: where an agent's own
/// `send_file` may read; `None` for the host's own folders (the run outbox). Kept [`Layout::Flat`].
pub fn snapshot(
    root: &Path,
    cwd: &Path,
    source: &str,
    display: Option<&str>,
    reach: Option<&Reach>,
    cancelled: &AtomicBool,
) -> Result<Snapshot> {
    snapshot_in(Layout::Flat, root, cwd, source, display, reach, cancelled)
}

fn snapshot_in(
    layout: Layout,
    root: &Path,
    cwd: &Path,
    source: &str,
    display: Option<&str>,
    reach: Option<&Reach>,
    cancelled: &AtomicBool,
) -> Result<Snapshot> {
    let original = cwd.join(source);
    let source = match reach {
        Some(reach) => reach.locate(&original)?,
        None => original.canonicalize().context("finding the file")?,
    };
    let display = match display {
        Some(value) => name(value)?,
        None => name(original.file_name().and_then(|v| v.to_str()).context("file name is not UTF-8; provide name")?)?,
    };
    let mut input = match reach {
        Some(reach) => reach.open(&source)?,
        None => open_regular(&source)?,
    };
    let before = input.metadata()?;
    ensure!(before.len() <= MAX_FILE, "file exceeds 100 MiB");
    std::fs::create_dir_all(root).context("creating the shared file folder")?;
    let id = uuid::Uuid::new_v4().to_string();
    let final_path = path(root, &id)?;
    let partial = final_path.with_extension("partial");
    let mut owned = Snapshot {
        meta: SharedFile { id, name: display, size: 0, sha256: String::new() },
        path: partial.clone(),
        folder: None,
        committed: false,
    };
    let mut output = OpenOptions::new().write(true).create_new(true).open(&partial)?;
    let (size, digest) = copy(&mut input, &mut output, cancelled)?;
    owned.meta.size = size;
    let after = input.metadata()?;
    ensure!(
        owned.meta.size == before.len() && after.len() == before.len() && after.modified()? == before.modified()?,
        "source file changed while sharing; retry"
    );
    output.sync_all()?;
    drop(output);
    ensure!(!cancelled.load(Ordering::Acquire), "file sharing cancelled");
    let kept = match layout {
        Layout::Flat => final_path,
        Layout::Folder => {
            std::fs::create_dir(&final_path).context("creating the shared file folder")?;
            let kept = final_path.join(stored_name(&owned.meta.name));
            owned.folder = Some(final_path);
            kept
        }
    };
    std::fs::rename(&partial, &kept)?;
    owned.path = kept;
    owned.meta.sha256 = digest;
    Ok(owned)
}

/// Most files one `send_file` call may carry.
pub const MAX_BATCH: usize = 10;

/// Snapshots `sources` in order, all or nothing: the first failure names its path, and the copies already made
/// are dropped uncommitted (so removed). `display` renames a single source only.
pub fn snapshot_all(
    layout: Layout,
    root: &Path,
    cwd: &Path,
    sources: &[String],
    display: Option<&str>,
    reach: &Reach,
    cancelled: &AtomicBool,
) -> Result<Vec<Snapshot>> {
    let mut saved = Vec::with_capacity(sources.len());
    for source in sources {
        saved.push(
            snapshot_in(layout, root, cwd, source, display, Some(reach), cancelled)
                .with_context(|| format!("sharing {source}"))?,
        );
    }
    Ok(saved)
}

fn copy(
    input: &mut impl std::io::Read,
    output: &mut impl std::io::Write,
    cancelled: &AtomicBool,
) -> Result<(u64, String)> {
    let mut hash = Sha256::new();
    let mut size = 0;
    let mut buffer = vec![0; CHUNK_SIZE];
    loop {
        ensure!(!cancelled.load(Ordering::Acquire), "file sharing cancelled");
        let count = input.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        size += count as u64;
        ensure!(size <= MAX_FILE, "file exceeds 100 MiB");
        output.write_all(&buffer[..count])?;
        hash.update(&buffer[..count]);
    }
    Ok((size, digest_hex(&hash.finalize())))
}

pub fn digest_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut value = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // Formatting into a String cannot fail.
        let _ = write!(value, "{byte:02x}");
    }
    value
}

pub fn read(root: &Path, meta: &SharedFile, offset: u64) -> Result<Vec<u8>> {
    ensure!(meta.size <= MAX_FILE && offset <= meta.size, "invalid file offset or size");
    let mut file = open_stored(root, meta)?;
    let found = file.metadata()?;
    ensure!(found.is_file() && found.len() == meta.size, "shared file is missing or damaged");
    chunk(&mut file, meta.size, offset)
}

/// Opens `meta`'s bytes, following no link: in the folder form, at none of the three steps ([`stored_path`]).
fn open_stored(root: &Path, meta: &SharedFile) -> Result<File> {
    let at = stored_path(root, meta)?;
    match (at.parent(), at.file_name()) {
        (Some(folder), Some(file)) if folder != root => {
            crate::chat::uploads::open_file(root, folder, file).context("opening the file")
        }
        _ => open_regular(&at),
    }
}

/// The path a room run is told for the file `meta` of the files root `root`; `None` for one it is never given to read:
/// a flat file, or one that is no longer there.
pub(crate) fn folder_file(root: &Path, meta: &SharedFile) -> Option<PathBuf> {
    let at = stored_path(root, meta).ok()?;
    let inside = at.parent().is_some_and(|folder| folder != root);
    (inside && std::fs::symlink_metadata(&at).is_ok_and(|m| m.is_file())).then_some(at)
}

/// The chunk of an open file of `size` bytes that starts at `offset`, which must not be past its end.
pub(crate) fn chunk(file: &mut File, size: u64, offset: u64) -> Result<Vec<u8>> {
    ensure!(offset <= size, "invalid file offset or size");
    file.seek(SeekFrom::Start(offset))?;
    let length = usize::try_from((size - offset).min(CHUNK_SIZE as u64))?;
    let mut data = vec![0; length];
    file.read_exact(&mut data)?;
    Ok(data)
}

#[cfg(test)]
mod tests;
