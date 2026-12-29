//! What a run's `send_file` may read (I8). An MCP tool is outside both the Read deny rules that keep a run off the
//! secrets and the sandbox that boxes a run that isn't the owner's, so the host holds the same limits itself.

use super::open_regular;
use crate::agent::hq::Launch;
use crate::cards::resource::{self, Roots};
use anyhow::{Context as _, Result, anyhow, ensure};
use std::fs::File;
use std::path::{Path, PathBuf};

/// A confined run's one refusal, so it doesn't show what exists. It names no path: the caller adds the one asked for.
const CANT_SEND: &str = "this chat can't send that file; copy it into your files folder and send that copy";
const HARD_LINK: &str =
    "this file has more than one name (a hard link); copy it into your files folder and send that copy";

/// What a confined run may read, as its launch said it: taken when the process starts, before the run can put a link
/// where one of these folders is.
#[derive(Clone, Debug, Default)]
pub struct Confinement {
    roots: Vec<PathBuf>,
    /// The sandbox's `denyRead`. `None` when the launch printed no such list, which opens nothing.
    denies: Option<Vec<PathBuf>>,
}

impl Confinement {
    /// `cwd`: where the process starts. Beside it, the folders the launch added and the run's temporary folder. Not
    /// `KITH_WORK`: it is inside one of these already, and the run can replace it (its parent is writable).
    pub fn of(launch: &Launch, cwd: &str) -> Self {
        let roots = std::iter::once(cwd)
            .chain(launch.add_dirs.iter().map(String::as_str))
            .chain(launch.env.get("CLAUDE_CODE_TMPDIR").map(String::as_str))
            .map(PathBuf::from);
        // One entry that can't be read as a path leaves the list unknown.
        let denies = launch
            .settings
            .as_ref()
            .and_then(|s| s["sandbox"]["filesystem"]["denyRead"].as_array())
            .and_then(|list| list.iter().map(|d| d.as_str().and_then(resource::resolve)).collect());
        Self::new(roots, denies)
    }

    pub(super) fn new(roots: impl IntoIterator<Item = PathBuf>, denies: Option<Vec<PathBuf>>) -> Self {
        Self { roots: canonical(roots), denies }
    }

    /// The longest of the folders and the denies that holds `real` decides, and a tie is a deny.
    fn allows(&self, real: &Path) -> bool {
        let Some(denies) = &self.denies else { return false };
        let at = resource::fold(real);
        let deepest = |list: &[PathBuf]| {
            list.iter().map(|p| resource::fold(p)).filter(|p| at.starts_with(p)).map(|p| p.components().count()).max()
        };
        deepest(&self.roots).is_some_and(|root| deepest(denies).is_none_or(|deny| root > deny))
    }
}

fn canonical(folders: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    folders.into_iter().filter(|f| f.is_absolute()).filter_map(|f| f.canonicalize().ok()).collect()
}

enum Within {
    /// The owner's run: a file below one of these.
    Folders(Vec<PathBuf>),
    /// Anyone else's: what the run could read itself.
    Confined(Confinement),
}

/// A file within the run's reach, never one on the secrets list.
pub struct Reach {
    within: Within,
    secrets: Roots,
}

impl Reach {
    /// `folders`: the run's working folder and the folders its launch added. `secrets`: [`resource::roots`].
    pub fn new(folders: impl IntoIterator<Item = PathBuf>, secrets: Roots) -> Self {
        Self { within: Within::Folders(canonical(folders)), secrets }
    }

    pub fn confined(confinement: Confinement, secrets: Roots) -> Self {
        Self { within: Within::Confined(confinement), secrets }
    }

    /// The real path of `source`, checked.
    pub(super) fn locate(&self, source: &Path) -> Result<PathBuf> {
        let found = source.canonicalize();
        let real = match self.within {
            Within::Folders(_) => found.context("finding the file")?,
            Within::Confined(_) => found.map_err(|_| anyhow!(CANT_SEND))?,
        };
        self.check(&real)?;
        Ok(real)
    }

    fn is_secret(&self, real: &Path) -> bool {
        resource::is_sensitive(real, &self.secrets) || resource::touches_secret_dirs(real, &self.secrets)
    }

    fn check_secret(&self, real: &Path) -> Result<()> {
        ensure!(!self.is_secret(real), "{} is on Kith's secrets list and can't be shared", real.display());
        Ok(())
    }

    /// `real`: the source with every link and `..` resolved.
    fn check(&self, real: &Path) -> Result<()> {
        match &self.within {
            Within::Folders(folders) => {
                self.check_secret(real)?;
                let at = resource::fold(real);
                ensure!(
                    folders.iter().any(|f| at.starts_with(resource::fold(f))),
                    "{} is outside this run's folders; copy it into your working folder or files folder first",
                    real.display()
                );
            }
            Within::Confined(confinement) => ensure!(!self.is_secret(real) && confinement.allows(real), CANT_SEND),
        }
        Ok(())
    }

    /// Opens what [`Self::locate`] answered and checks the open file's own path: a folder on the way to it may have been
    /// swapped for a link since. The copy is made from this same descriptor.
    pub(super) fn open(&self, real: &Path) -> Result<File> {
        match self.within {
            Within::Folders(_) => {
                let file = open_regular(real)?;
                // The secrets list alone: the folders were checked above, and another spelling of them here would
                // refuse what the owner could send before.
                if let Some(at) = descriptor_path(&file) {
                    self.check_secret(&at)?;
                }
                Ok(file)
            }
            Within::Confined(_) => {
                let file = open_regular(real).map_err(|_| anyhow!(CANT_SEND))?;
                // Its other names may be anywhere, a denied folder included.
                ensure!(single_name(&file)?, HARD_LINK);
                self.check(&descriptor_path(&file).ok_or_else(|| anyhow!(CANT_SEND))?)?;
                Ok(file)
            }
        }
    }
}

#[cfg(unix)]
fn single_name(file: &File) -> Result<bool> {
    use std::os::unix::fs::MetadataExt as _;
    Ok(file.metadata()?.nlink() <= 1)
}

/// Guests are parked on Windows, so no confined run gets here.
#[cfg(not(unix))]
fn single_name(_file: &File) -> Result<bool> {
    Ok(false)
}

/// The path the system has for an open file; `None` when it can't say.
#[cfg(target_os = "macos")]
fn descriptor_path(file: &File) -> Option<PathBuf> {
    use std::os::fd::AsRawFd as _;
    use std::os::unix::ffi::OsStringExt as _;
    let mut buffer = vec![0u8; usize::try_from(libc::PATH_MAX).ok()?];
    // SAFETY: F_GETPATH writes a NUL-terminated path of at most PATH_MAX bytes into the buffer, which is that long.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, buffer.as_mut_ptr()) } == -1 {
        return None;
    }
    buffer.truncate(buffer.iter().position(|&b| b == 0)?);
    Some(std::ffi::OsString::from_vec(buffer).into())
}

#[cfg(target_os = "linux")]
fn descriptor_path(file: &File) -> Option<PathBuf> {
    use std::os::fd::AsRawFd as _;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).ok()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn descriptor_path(_file: &File) -> Option<PathBuf> {
    None
}
