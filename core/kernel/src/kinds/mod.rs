//! Work kinds as files (design p2/architect-p2-design.md section 1): a kind is a folder `kernel/kinds/<name>/` with
//! `kind.json`, and optionally `flow.md`, `sample.json` and `fill/<script>`. This module loads one, checks it and
//! hashes it. It reads bytes and never runs anything: only an agent's run executes a fill script.
//!
//! * [`load`] reads `kith/<name>` from a kernel folder (`<kernel>/kinds`, see [`dir`]); [`load_path`] reads any folder
//!   (`kith kind check <path>`).
//! * [`Kind::schema`] is what a section's stored data is held to (design 0.2): data is shown only while the schema it
//!   was validated under equals the current one.
//! * [`Section::validate`] holds a fill to the section's rules.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use kith_blocks::{Block, Limit, Place, Refusal, Rules, validate_with};

mod check;
mod hash;
mod load;
mod section;
#[cfg(test)]
mod tests;

pub use hash::canonical;
pub use load::{KIND_JSON_MAX, MAX_FILES, SAMPLE_MAX};

/// The most bytes of a fill's blocks (the JSON text). One const for the CLI, the host and the core.
pub const FILL_MAX_BYTES: usize = 32 * 1024;

/// The prefix of every kind this kernel ships.
pub const PREFIX: &str = "kith/";

/// Why a kind is not usable. Never a panic.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// No such folder (the text names it).
    Missing(String),
    /// `format` is above what this kith reads.
    Newer(u64),
    /// It fails a rule; one line each.
    Refused(Vec<String>),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(what) => write!(f, "no such kind ({what})"),
            Self::Newer(n) => write!(f, "made for a newer kith (format {n})"),
            Self::Refused(lines) => f.write_str(&lines.join("; ")),
        }
    }
}

impl std::error::Error for Error {}

/// A closed list of input patterns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    /// `owner/name`.
    Repo,
}

impl Pattern {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Repo => "repo",
        }
    }

    pub fn matches(self, text: &str) -> bool {
        let word = |s: &str| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
        };
        match self {
            Self::Repo => text
                .split_once('/')
                .is_some_and(|(a, b)| word(a) && word(b)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    pub id: String,
    pub label: String,
    pub required: bool,
    pub max_chars: usize,
    pub pattern: Option<Pattern>,
    /// Used when the person gives none.
    pub default: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Refresh {
    pub on_open: bool,
    pub on_change: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Audience {
    Owner,
    Shared,
}

impl Audience {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Shared => "shared",
        }
    }
}

/// One section of a kind. Its filler is always `@owner` in P2: the agent is given at bind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub id: String,
    pub title: String,
    pub place: Place,
    /// The types it takes, after defaults, in the place's own order.
    pub types: Vec<&'static str>,
    /// Blocks it takes, after defaults.
    pub max: usize,
    /// Limit key to its narrowed maximum.
    pub narrow: BTreeMap<&'static str, usize>,
    /// The file in `fill/` the agent runs, if any.
    pub script: Option<String>,
    pub refresh: Refresh,
    pub cron: Option<String>,
    /// Seconds.
    pub fresh_for: u64,
    pub audience: Audience,
    pub empty: Option<String>,
}

impl Section {
    /// What the validator holds this section's blocks to.
    pub fn rules(&self) -> Rules {
        Rules {
            place: self.place,
            types: Some(self.types.clone()),
            narrow: self
                .narrow
                .iter()
                .map(|(k, max)| {
                    (
                        *k,
                        Limit {
                            min: None,
                            max: Some(*max),
                        },
                    )
                })
                .collect(),
        }
    }

    /// `raw` held to the section's rules, `max` included (the validator knows only the place's maximum).
    pub fn validate(&self, raw: &serde_json::Value) -> Result<Vec<Block>, Vec<Refusal>> {
        let blocks = validate_with(&self.rules(), raw)?;
        if blocks.len() > self.max {
            return Err(vec![Refusal {
                index: None,
                path: String::new(),
                code: kith_blocks::Code::TooManyBlocks,
                message: format!("at most {} blocks in this section", self.max),
            }]);
        }
        Ok(blocks)
    }
}

/// A kind that loaded and checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kind {
    /// The folder name; the full name is `kith/<name>`.
    pub name: String,
    pub title: String,
    pub when: Option<String>,
    pub about: Option<String>,
    pub inputs: Vec<Input>,
    pub sections: Vec<Section>,
    /// Informational (design 1, Hashes): nothing decides what is shown from it.
    pub hash: String,
    pub dir: PathBuf,
    /// Whether `flow.md` is there.
    pub flow: bool,
}

impl Kind {
    pub fn full_name(&self) -> String {
        format!("{PREFIX}{}", self.name)
    }

    pub fn section(&self, id: &str) -> Option<&Section> {
        self.sections.iter().find(|s| s.id == id)
    }

    /// The schema of a section for the resolved filler `agent` (the name that replaced `@owner`; a kind with no agent
    /// section has no use for one). None when the kind has no such section.
    pub fn schema(&self, section: &str, agent: &str) -> Option<String> {
        let s = self.section(section)?;
        Some(
            hash::SchemaOf {
                kind: &self.full_name(),
                section: &s.id,
                place: s.place.as_str(),
                types: &s.types,
                max: s.max,
                narrow: &s.narrow,
                script: s.script.as_deref(),
            }
            .hash(agent),
        )
    }

    /// Where a fill script of this kind is.
    pub fn script_path(&self, script: &str) -> PathBuf {
        self.dir.join("fill").join(script)
    }
}

/// `<kernel>/kinds`: the one folder kinds are read from.
pub fn dir(kernel: &Path) -> PathBuf {
    kernel.join("kinds")
}

/// The folder name of a full kind name (`kith/release` is `release`). Agent kinds (P3) are not loaded here.
pub fn short_name(full: &str) -> Result<&str, Error> {
    let name = full.strip_prefix(PREFIX).ok_or_else(|| {
        Error::Refused(vec![format!(
            "{full}: only kinds named {PREFIX}<name> are read here"
        )])
    })?;
    if !check::name_ok(name) {
        return Err(Error::Refused(vec![format!("{full}: not a kind name")]));
    }
    Ok(name)
}

/// The kind `kith/<name>` of a kernel folder.
pub fn load(kernel: &Path, full: &str) -> Result<Kind, Error> {
    load_path(&dir(kernel).join(short_name(full)?))
}

/// The kind in a folder; the folder's name must be the kind's `name`.
pub fn load_path(path: &Path) -> Result<Kind, Error> {
    let folder = load::read(path)?;
    // `.` has no name of its own.
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let name = abs
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| Error::Refused(vec!["the folder has no name".into()]))?;
    check::check(&folder, name, path)
}

/// Every kind folder of a kernel, by name, each loaded or the reason it is not.
pub fn list(kernel: &Path) -> Vec<(String, Result<Kind, Error>)> {
    let Ok(entries) = std::fs::read_dir(dir(kernel)) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| check::name_ok(n))
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|n| {
            let kind = load_path(&dir(kernel).join(&n));
            (n, kind)
        })
        .collect()
}
