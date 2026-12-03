//! Reading a kind folder: bytes only, nothing is run (A3). Symlinks, too many files and oversize files are refusals, so a
//! folder a run could have edited cannot make the loader read outside it or take a lot of memory.

use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::Path;

use super::Error;

/// Files in a kind folder, all levels together.
pub const MAX_FILES: usize = 32;
/// `kind.json`.
pub const KIND_JSON_MAX: u64 = 64 * 1024;
/// `sample.json`.
pub const SAMPLE_MAX: u64 = 256 * 1024;
/// Any other file (`flow.md`, a fill script): the hash reads it whole, so it is capped too.
pub const OTHER_MAX: u64 = 1024 * 1024;
/// Folders deeper than this are refused (`fill/` is one level).
const MAX_DEPTH: usize = 3;

/// What a folder holds: every file with its `/`-separated relative path, and which of them are executable.
pub struct Folder {
    pub files: Vec<(String, Vec<u8>)>,
    pub executable: BTreeSet<String>,
}

impl Folder {
    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.files
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, b)| b.as_slice())
    }
}

fn refuse(msg: impl Into<String>) -> Error {
    Error::Refused(vec![msg.into()])
}

/// The folder at `dir`, files sorted by path.
pub fn read(dir: &Path) -> Result<Folder, Error> {
    let meta = match fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(Error::Missing(dir.display().to_string()));
        }
        Err(e) => return Err(refuse(format!("{}: {e}", dir.display()))),
    };
    if meta.file_type().is_symlink() {
        return Err(refuse("the kind folder is a symlink"));
    }
    if !meta.is_dir() {
        return Err(refuse(format!("{} is not a folder", dir.display())));
    }
    let mut folder = Folder {
        files: Vec::new(),
        executable: BTreeSet::new(),
    };
    walk(dir, "", 0, &mut folder)?;
    folder.files.sort_by(|a, b| a.0.cmp(&b.0));
    if folder.get("kind.json").is_none() {
        return Err(refuse("no kind.json"));
    }
    Ok(folder)
}

// TODO(P3, agent-writable snapshots): open with O_NOFOLLOW instead of symlink_metadata-then-read (a swap between the
// two), and count folders toward MAX_FILES. Today the folder is the kernel's own, which a run cannot write.
fn walk(dir: &Path, rel: &str, depth: usize, out: &mut Folder) -> Result<(), Error> {
    if depth > MAX_DEPTH {
        return Err(refuse("folders nest too deep"));
    }
    let entries = fs::read_dir(dir).map_err(|e| refuse(format!("{}: {e}", dir.display())))?;
    for entry in entries {
        let entry = entry.map_err(|e| refuse(e.to_string()))?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            return Err(refuse("a file name is not text"));
        };
        let path = if rel.is_empty() {
            name
        } else {
            format!("{rel}/{name}")
        };
        let meta =
            fs::symlink_metadata(entry.path()).map_err(|e| refuse(format!("{path}: {e}")))?;
        let kind = meta.file_type();
        if kind.is_symlink() {
            return Err(refuse(format!("{path} is a symlink")));
        }
        if kind.is_dir() {
            walk(&entry.path(), &path, depth + 1, out)?;
            continue;
        }
        if !kind.is_file() {
            return Err(refuse(format!("{path} is not a regular file")));
        }
        if out.files.len() >= MAX_FILES {
            return Err(refuse(format!("more than {MAX_FILES} files")));
        }
        let cap = match path.as_str() {
            "kind.json" => KIND_JSON_MAX,
            "sample.json" => SAMPLE_MAX,
            _ => OTHER_MAX,
        };
        if meta.len() > cap {
            return Err(refuse(format!("{path} is over {} KiB", cap / 1024)));
        }
        // Read at most cap+1 bytes, so a file that grew after the size check is still refused.
        let mut bytes = Vec::new();
        fs::File::open(entry.path())
            .and_then(|f| f.take(cap + 1).read_to_end(&mut bytes))
            .map_err(|e| refuse(format!("{path}: {e}")))?;
        if bytes.len() as u64 > cap {
            return Err(refuse(format!("{path} is over {} KiB", cap / 1024)));
        }
        if is_executable(&meta) {
            out.executable.insert(path.clone());
        }
        out.files.push((path, bytes));
    }
    Ok(())
}

#[cfg(unix)]
fn is_executable(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

/// A Windows file has no execute bit; the script runs through its shebang's interpreter on a Mac only.
#[cfg(not(unix))]
fn is_executable(_: &fs::Metadata) -> bool {
    true
}
