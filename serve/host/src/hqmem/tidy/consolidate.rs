//! Consolidating what an agent wrote in its MEMORY.md files: a model proposes, code decides. [`consolidate`] is pure
//! (material and plan in, the text of each file before and after out), so the preview prints exactly what a writer
//! would write.
//!
//! Two steps only. `drop`: a unit another unit already states is archived verbatim in `archive/MEMORY.md` beside its
//! file. `move`: a long unit of the owner's `memory/MEMORY.md` goes verbatim into a topic file and a short line that
//! links it takes its place. The audit refuses whatever could lose a fact or change who reads it; age and size are
//! never a reason, and a file being gone is not evidence (an unmounted disk looks the same).

pub mod preview;
pub mod units;

use kith_mem::check;
use kith_mem::tidy::split_frontmatter;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;
use units::Unit;

/// Shorter units are left in place: moving one saves nothing.
const LONG_CHARS: usize = 240;

/// Which of the two inputs a unit is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// `memory/MEMORY.md`, the owner's.
    Index,
    /// `memory/shared/MEMORY.md`, which guests read too.
    Shared,
}

impl Source {
    pub fn file(self) -> &'static str {
        match self {
            Self::Index => "memory/MEMORY.md",
            Self::Shared => "memory/shared/MEMORY.md",
        }
    }

    pub fn archive(self) -> &'static str {
        match self {
            Self::Index => "memory/archive/MEMORY.md",
            Self::Shared => "memory/shared/archive/MEMORY.md",
        }
    }
}

/// A file at the root of `memory/`: a place a unit might move to.
#[derive(Clone, Debug)]
pub struct Note {
    /// `None` when it can't be read as a plain UTF-8 file: nothing is moved into it.
    pub content: Option<String>,
}

/// What a run read, once.
#[derive(Clone, Debug, Default)]
pub struct Material {
    pub index: Option<String>,
    pub shared: Option<String>,
    pub index_archive: Option<String>,
    pub shared_archive: Option<String>,
    /// The other entries at the root of `memory/`, by file name.
    pub notes: BTreeMap<String, Note>,
    /// The owner's names, lowercase.
    pub names: Vec<String>,
    /// The lines (trimmed) the person's own edits wrote into each file, as the file history says.
    pub index_person: HashSet<String>,
    pub shared_person: HashSet<String>,
}

/// A unit with its number in the run.
#[derive(Clone, Debug)]
pub struct Numbered {
    pub id: usize,
    pub source: Source,
    pub unit: Unit,
}

impl Material {
    fn content(&self, source: Source) -> &str {
        match source {
            Source::Index => self.index.as_deref(),
            Source::Shared => self.shared.as_deref(),
        }
        .unwrap_or_default()
    }

    /// The units of both files, numbered from 1.
    pub fn units(&self) -> Vec<Numbered> {
        [Source::Index, Source::Shared]
            .into_iter()
            .flat_map(|s| units::parse(self.content(s), &self.names).into_iter().map(move |u| (s, u)))
            .enumerate()
            .map(|(i, (source, mut unit))| {
                let person = match source {
                    Source::Index => &self.index_person,
                    Source::Shared => &self.shared_person,
                };
                // Stronger than any heading or wording: it holds in the tidy-up's own section too.
                if self.content(source)[unit.start..unit.end].lines().any(|l| person.contains(l.trim())) {
                    unit.unclear = Some("the person wrote it");
                }
                Numbered { id: i + 1, source, unit }
            })
            .collect()
    }

    pub fn text(&self, n: &Numbered) -> &str {
        &self.content(n.source)[n.unit.start..n.unit.end]
    }

    /// Whether any unit could be dropped or moved: without one there is nothing to ask a model.
    pub fn open_to_change(&self) -> bool {
        self.units().iter().any(|n| n.unit.unclear.is_none() && (n.unit.conversation || n.unit.protected.is_none()))
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Plan {
    #[serde(default)]
    pub drop: Vec<DropStep>,
    #[serde(default, rename = "move")]
    pub moves: Vec<MoveStep>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct DropStep {
    pub unit: usize,
    pub by: usize,
    /// `duplicate` or `superseded`.
    #[serde(default)]
    pub why: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct MoveStep {
    pub unit: usize,
    /// The line that stays, without its marker or link.
    pub summary: String,
    /// The topic file's name, such as `builds.md`.
    pub topic: String,
}

/// The plan in a model's reply: one JSON object with `drop` or `move`. `None` when there is none.
pub fn parse_plan(reply: &str) -> Option<Plan> {
    let json = reply.get(reply.find('{')?..=reply.rfind('}')?)?;
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    if value.get("drop").is_none() && value.get("move").is_none() {
        return None;
    }
    serde_json::from_value(value).ok()
}

/// A unit as a report names it.
#[derive(Clone, Debug)]
pub struct Place {
    pub source: Source,
    pub line: usize,
    pub text: String,
}

#[derive(Clone, Debug)]
pub enum Change {
    Drop { unit: Place, by: Place, superseded: bool },
    Move { unit: Place, topic: String, new_line: String },
}

#[derive(Clone, Debug)]
pub struct Rejected {
    /// `drop` or `move`.
    pub step: &'static str,
    /// `None` when the step names no unit.
    pub unit: Option<Place>,
    pub reason: String,
}

/// One file the plan changes, relative to the agent's folder.
#[derive(Clone, Debug)]
pub struct FileChange {
    pub file: String,
    /// `None`: it doesn't exist yet.
    pub before: Option<String>,
    pub after: String,
}

/// Units and their bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub units: usize,
    pub bytes: usize,
}

impl Tally {
    fn add(&mut self, bytes: usize) {
        self.units += 1;
        self.bytes += bytes;
    }
}

/// How much of an input file the rules hold in place, so a small result can be told from a model that found nothing.
#[derive(Clone, Debug)]
pub struct InputCount {
    pub source: Source,
    pub bytes: usize,
    pub all: Tally,
    /// By the reason that holds them. Those from conversations may still be dropped for one another.
    pub held: BTreeMap<&'static str, Tally>,
    /// Open to a drop or a move.
    pub open: Tally,
    /// The open ones a move can't take: too short to be worth it.
    pub short: Tally,
}

#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub inputs: Vec<InputCount>,
    pub changes: Vec<Change>,
    pub rejected: Vec<Rejected>,
    pub files: Vec<FileChange>,
}

fn too_short(text: &str) -> bool {
    text.trim_end().chars().count() < LONG_CHARS
}

fn count(material: &Material) -> Vec<InputCount> {
    let units = material.units();
    [Source::Index, Source::Shared]
        .into_iter()
        .filter(|s| !material.content(*s).is_empty())
        .map(|source| {
            let bytes = material.content(source).len();
            let (all, open, short) = (Tally::default(), Tally::default(), Tally::default());
            let mut c = InputCount { source, bytes, all, held: BTreeMap::new(), open, short };
            for n in units.iter().filter(|n| n.source == source) {
                let text = material.text(n);
                c.all.add(text.len());
                let held = n.unit.unclear.or(if n.unit.conversation {
                    Some("it is from conversations")
                } else {
                    n.unit.protected
                });
                if let Some(why) = held {
                    c.held.entry(why).or_default().add(text.len());
                } else {
                    c.open.add(text.len());
                    if too_short(text) {
                        c.short.add(text.len());
                    }
                }
            }
            c
        })
        .collect()
}

/// Words that turn a statement into a rule or bound it: a summary may keep them, not bring its own.
const STRONG: &[&str] = &["never", "always", "must", "only"];

fn added_strong(summary: &str, line: &str) -> Option<&'static str> {
    let has = |text: &str, word: &str| text.split(|c: char| !c.is_alphanumeric()).any(|w| w.eq_ignore_ascii_case(word));
    STRONG.iter().copied().find(|word| has(summary, word) && !has(line, word))
}

/// Numbers, dates and paths as words: what a line must not lose, and a summary must not make up.
fn tokens(text: &str) -> BTreeSet<String> {
    text.split(|c: char| c.is_whitespace() || "()[]{}<>,;\"'’“”`*|=!?，。；：（）、".contains(c))
        .map(|w| w.trim_matches(['.', ':', '-', '_', '#']))
        .filter(|w| w.chars().any(|c| c.is_ascii_digit()) || is_path(w))
        .map(str::to_owned)
        .collect()
}

fn is_path(word: &str) -> bool {
    let slash = word.contains('/') && word.chars().any(char::is_alphanumeric) && word.len() > 2;
    let file = word.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty()
            && ["md", "rs", "py", "sh", "ts", "tsx", "js", "json", "yaml", "yml", "toml", "swift", "db", "log", "txt"]
                .contains(&ext)
    });
    slash || file
}

fn backticked(text: &str) -> impl Iterator<Item = &str> {
    text.split('`').skip(1).step_by(2).filter(|s| !s.trim().is_empty())
}

/// The first of `from`'s numbers, paths or backticked tokens that `into` doesn't hold.
fn missing(from: &str, into: &str) -> Option<String> {
    let have = tokens(into);
    tokens(from)
        .into_iter()
        .find(|t| !have.contains(t))
        .or_else(|| backticked(from).find(|b| !into.contains(b)).map(str::to_owned))
}

/// The latest full date in the text: `2026-12-27`, `2026/12/27`, `27 Dec 2026` or `Dec 27, 2026`. A date without a
/// year says nothing.
fn latest_date(text: &str) -> Option<(i32, u32, u32)> {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let month = |w: &str| {
        let lower = w.to_ascii_lowercase();
        let at = MONTHS.iter().position(|m| lower.starts_with(m) && lower.chars().all(|c| c.is_ascii_alphabetic()))?;
        u32::try_from(at + 1).ok()
    };
    let year = |w: &str| w.parse::<i32>().ok().filter(|_| w.len() == 4).filter(|y| (1900..2200).contains(y));
    let day = |w: &str| {
        let digits = w.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        digits.parse::<u32>().ok().filter(|d| (1..=31).contains(d) && digits.len() <= 2)
    };
    let words: Vec<&str> =
        text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '/')).filter(|w| !w.is_empty()).collect();
    let mut found = Vec::new();
    for (i, w) in words.iter().enumerate() {
        let parts: Vec<&str> = w.split(['-', '/']).collect();
        if let Some(y) = parts.first().and_then(|p| year(p))
            && let (Some(m), Some(d)) =
                (parts.get(1).and_then(|p| p.parse::<u32>().ok()), parts.get(2).and_then(|p| day(p)))
            && (1..=12).contains(&m)
        {
            found.push((y, m, d));
        }
        if let (Some(second), Some(y)) = (words.get(i + 1), words.get(i + 2).and_then(|p| year(p))) {
            if let (Some(d), Some(m)) = (day(w), month(second)) {
                found.push((y, m, d));
            }
            if let (Some(m), Some(d)) = (month(w), day(second)) {
                found.push((y, m, d));
            }
        }
    }
    found.into_iter().max()
}

/// A topic file's name: a plain lowercase markdown name at the root of `memory/`.
fn flat_name(name: &str) -> bool {
    name.len() <= 64
        && name.strip_suffix(".md").is_some_and(|stem| {
            !stem.is_empty()
                && stem.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
                && stem.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        })
        && name != "memory.md"
}

/// What the frontmatter says about who reads a file; the root of `memory/` is otherwise the owner's alone.
fn readers(content: &str) -> (String, String, bool) {
    let (front, _) = split_frontmatter(content);
    let get = |k: &str| front.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
    (
        get("audience").unwrap_or_else(|| "owner".to_owned()),
        get("room").unwrap_or_default(),
        get("from").is_some_and(|v| v.eq_ignore_ascii_case("bot")),
    )
}

fn eol(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

/// `unit` added at the end of `file`, its own bytes unchanged but for the line ending a last line lacks.
fn append(file: &mut String, unit: &str) {
    let end = eol(if file.is_empty() { unit } else { file });
    if !file.is_empty() && !file.ends_with('\n') {
        file.push_str(end);
    }
    file.push_str(unit);
    if !file.ends_with('\n') {
        file.push_str(end);
    }
}

struct Audit<'a> {
    material: &'a Material,
    units: Vec<Numbered>,
    /// Every unit the plan would take from its place, kept or not.
    targeted: HashSet<usize>,
    forgotten: &'a dyn Fn(&str) -> bool,
}

impl Audit<'_> {
    fn get(&self, id: usize) -> Option<&Numbered> {
        id.checked_sub(1).and_then(|i| self.units.get(i))
    }

    fn place(&self, n: &Numbered) -> Place {
        Place { source: n.source, line: n.unit.line, text: self.material.text(n).to_owned() }
    }

    fn drop_step(&self, step: &DropStep) -> Result<Change, String> {
        let a = self.get(step.unit).ok_or("there is no such line")?;
        let b = self.get(step.by).ok_or("the line that is to cover it doesn't exist")?;
        if a.id == b.id {
            return Err("a line can't cover itself".into());
        }
        if let Some(why) = a.unit.unclear {
            return Err(format!("protected: {why}"));
        }
        if a.unit.conversation {
            if !b.unit.conversation || b.source != a.source {
                return Err("it came from the person's words: only another line of that section may replace it".into());
            }
        } else if let Some(why) = a.unit.protected {
            return Err(format!("protected: {why}"));
        }
        if self.targeted.contains(&b.id) {
            return Err("the line that is to cover it is itself dropped or moved".into());
        }
        if a.source == Source::Shared && b.source != Source::Shared {
            return Err("guests read shared/ and not the file that covers it, so they would lose it".into());
        }
        let (old, new) = (self.material.text(a), self.material.text(b));
        let superseded = match step.why.as_str() {
            "duplicate" => {
                if let Some(token) = missing(old, new) {
                    return Err(format!("the line that is to cover it lacks `{token}`"));
                }
                false
            }
            "superseded" => {
                if latest_date(old).zip(latest_date(new)).is_none_or(|(was, now)| now <= was) {
                    return Err("the line that is to supersede it doesn't carry a later date".into());
                }
                true
            }
            _ => return Err("it is neither a duplicate nor superseded".into()),
        };
        Ok(Change::Drop { unit: self.place(a), by: self.place(b), superseded })
    }

    fn move_step(&self, step: &MoveStep) -> Result<Change, String> {
        let a = self.get(step.unit).ok_or("there is no such line")?;
        if a.source != Source::Index {
            return Err("only lines of memory/MEMORY.md move".into());
        }
        if let Some(why) = a.unit.unclear {
            return Err(format!("protected: {why}"));
        }
        if a.unit.conversation {
            return Err("it came from the person's words: it is never moved or reworded".into());
        }
        if let Some(why) = a.unit.protected {
            return Err(format!("protected: {why}"));
        }
        let text = self.material.text(a);
        let length = text.trim_end().chars().count();
        if too_short(text) {
            return Err("the line is short enough to stay".into());
        }
        // The marker is the unit's own; a model often writes one too.
        let summary = step.summary.trim();
        let summary = ["- ", "* ", "+ "].iter().find_map(|m| summary.strip_prefix(m)).unwrap_or(summary).trim_start();
        if summary.is_empty() || summary.chars().any(char::is_control) || summary.contains("audience:") {
            return Err("the summary isn't one plain line".into());
        }
        if let Some(token) = missing(summary, text) {
            return Err(format!("the summary holds `{token}`, which the line doesn't"));
        }
        if let Some(word) = added_strong(summary, text) {
            return Err(format!("the summary says `{word}`, which the line doesn't"));
        }
        let topic = step.topic.trim();
        if !flat_name(topic) {
            return Err(format!("`{topic}` is not a plain topic file name"));
        }
        let index = self.material.index.as_deref().unwrap_or_default();
        if let Some((name, note)) = self.material.notes.iter().find(|(name, _)| name.eq_ignore_ascii_case(topic)) {
            let Some(content) = note.content.as_deref().filter(|_| name == topic) else {
                return Err(format!("`{topic}` can't be added to"));
            };
            if readers(content) != readers(index) {
                return Err(format!("`{topic}` has other readers than MEMORY.md"));
            }
        } else if readers(index) != readers("") {
            return Err("a new topic file would have other readers than MEMORY.md".into());
        }
        let new_line = format!("{} {summary} ([{topic}]({topic}))", a.unit.marker);
        if new_line.chars().count() * 3 > length * 2 {
            return Err("the summary isn't clearly shorter than the line".into());
        }
        // What the write checks would refuse never reaches the file.
        check::content(text).and_then(|()| check::content(&new_line)).map_err(check::Refusal::message)?;
        if (self.forgotten)(summary) {
            return Err("the summary states something the person told Kith to forget".into());
        }
        Ok(Change::Move { unit: self.place(a), topic: topic.to_owned(), new_line })
    }
}

/// Applies what the audit keeps of `plan` to the material. `forgotten` says whether a text holds a fact the person
/// told Kith to forget.
pub fn consolidate(material: &Material, plan: &Plan, forgotten: &dyn Fn(&str) -> bool) -> Outcome {
    let targeted = plan.drop.iter().map(|d| d.unit).chain(plan.moves.iter().map(|m| m.unit)).collect();
    let audit = Audit { material, units: material.units(), targeted, forgotten };
    let mut out = Outcome { inputs: count(material), ..Outcome::default() };
    // Which units go, and the line (if any) that takes each one's place.
    let mut edits: BTreeMap<usize, Option<String>> = BTreeMap::new();
    let steps = plan
        .drop
        .iter()
        .map(|d| ("drop", d.unit, audit.drop_step(d)))
        .chain(plan.moves.iter().map(|m| ("move", m.unit, audit.move_step(m))));
    for (step, id, verdict) in steps {
        let verdict = match verdict {
            Ok(_) if edits.contains_key(&id) => Err("the plan already takes that line".to_owned()),
            other => other,
        };
        match verdict {
            Ok(change) => {
                edits.insert(
                    id,
                    match &change {
                        Change::Drop { .. } => None,
                        Change::Move { new_line, .. } => Some(new_line.clone()),
                    },
                );
                out.changes.push(change);
            }
            Err(reason) => {
                out.rejected.push(Rejected { step, unit: audit.get(id).map(|n| audit.place(n)), reason });
            }
        }
    }

    for source in [Source::Index, Source::Shared] {
        let content = material.content(source);
        let (mut after, mut at) = (String::with_capacity(content.len()), 0);
        for (id, replacement) in &edits {
            let Some(n) = audit.get(*id).filter(|n| n.source == source) else { continue };
            after.push_str(&content[at..n.unit.start]);
            if let Some(line) = replacement {
                let old = &content[n.unit.start..n.unit.end];
                after.push_str(line);
                if old.ends_with('\n') {
                    let _ = write!(after, "{}", if old.ends_with("\r\n") { "\r\n" } else { "\n" });
                }
            }
            at = n.unit.end;
        }
        after.push_str(&content[at..]);
        if after != content {
            out.files.push(FileChange { file: source.file().into(), before: Some(content.to_owned()), after });
        }
    }

    let mut grown: BTreeMap<String, (Option<String>, String)> = BTreeMap::new();
    for change in &out.changes {
        let (file, before, unit) = match change {
            Change::Drop { unit, .. } => {
                let before = match unit.source {
                    Source::Index => &material.index_archive,
                    Source::Shared => &material.shared_archive,
                };
                (unit.source.archive().to_owned(), before.clone(), &unit.text)
            }
            Change::Move { unit, topic, .. } => {
                let before = material.notes.get(topic).and_then(|n| n.content.clone());
                (format!("memory/{topic}"), before, &unit.text)
            }
        };
        let (_, after) = grown.entry(file.clone()).or_insert_with(|| {
            let start = before.clone().unwrap_or_else(|| match change {
                Change::Move { topic, .. } => {
                    format!("# {}{end}{end}", topic.trim_end_matches(".md"), end = eol(unit))
                }
                Change::Drop { .. } => String::new(),
            });
            (before, start)
        });
        append(after, unit);
    }
    out.files.extend(grown.into_iter().map(|(file, (before, after))| FileChange { file, before, after }));
    out
}

#[cfg(test)]
mod tests;
