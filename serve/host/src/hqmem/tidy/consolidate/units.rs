//! A memory file as units (a bullet with its wrapped lines and nested bullets) and, for each, whether code protects it
//! from being dropped or moved. Units are byte ranges of the file, so everything outside them is never rewritten.

use super::super::SECTION;

/// Heading words that put a section under protection, beside the owner's name.
const HEADING_WORDS: &[&str] =
    &["user", "user's", "users", "owner", "owner's", "rule", "rules", "preference", "preferences", "prefs", "person"];
/// The same in Chinese, matched anywhere in a heading.
const HEADING_CJK: &[&str] = &["用户", "使用者", "主人", "偏好", "规则", "規則"];
/// After "user", these make it a report of what the person did ("user asked").
const SAID: &[&str] = &[
    "said",
    "says",
    "asked",
    "asks",
    "wants",
    "wanted",
    "told",
    "prefers",
    "preferred",
    "decided",
    "decides",
    "approved",
    "rejected",
    "requires",
    "likes",
    "dislikes",
    "hates",
    "ok",
    "okayed",
    "confirmed",
    "chose",
    "ruled",
];

/// One unit of a file.
#[derive(Clone, Debug)]
pub struct Unit {
    /// Its bytes in the file, the last line's ending included.
    pub start: usize,
    pub end: usize,
    /// The 1-based number of its first line.
    pub line: usize,
    /// `- `, `* ` or `+ `.
    pub marker: char,
    /// The headings above it, outermost first.
    pub headings: Vec<String>,
    /// Under the tidy-up's own heading: what the person's words put there.
    pub conversation: bool,
    /// Why nothing at all may drop or move it: its shape makes it unclear what it belongs to, or the person wrote it.
    pub unclear: Option<&'static str>,
    /// Why it speaks for the person or is a learned skill. Lifted only for the tidy-up's section.
    pub protected: Option<&'static str>,
}

/// Words, lowercased, with `-`, `_` and apostrophes kept inside them: "owner-only" is not "owner".
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '\'' | '’')))
        .map(|w| w.trim_matches(['-', '_', '\'', '’']).replace('’', "'").to_lowercase())
        .filter(|w| !w.is_empty())
        .collect()
}

/// The owner's names as `user.md` gives them: "goes by X", "Name: X", a first line starting with the full name, and
/// headings such as "X's presence".
pub fn owner_names(user_md: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut add = |word: &str| {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
        let common = ["the", "user", "name", "his", "her", "their", "your", "agent", "owner"];
        if word.chars().count() >= 3 && !common.contains(&word.as_str()) && !names.contains(&word) {
            names.push(word);
        }
    };
    let mut first_bullet = true;
    for line in user_md.lines() {
        let t = line.trim();
        let lower = t.to_ascii_lowercase();
        for lead in ["goes by ", "name:", "called "] {
            if let Some(at) = lower.find(lead)
                && let Some(word) = t[at + lead.len()..].split_whitespace().next()
            {
                add(word);
            }
        }
        if let Some(rest) = t.strip_prefix('#') {
            for word in rest.split_whitespace() {
                if let Some(base) = word.strip_suffix("'s").or_else(|| word.strip_suffix("’s")) {
                    add(base);
                }
            }
        } else if let Some(rest) = t.strip_prefix("- ")
            && std::mem::take(&mut first_bullet)
        {
            let head = rest.split([',', '(', '.', ':']).next().unwrap_or_default();
            let parts: Vec<&str> = head.split_whitespace().collect();
            if (2..=4).contains(&parts.len()) && parts.iter().all(|p| p.starts_with(char::is_uppercase)) {
                for part in parts {
                    add(part);
                }
            }
        }
    }
    names
}

fn protected_heading(heading: &str, names: &[String]) -> bool {
    HEADING_CJK.iter().any(|w| heading.contains(w))
        || words(heading).iter().any(|w| {
            HEADING_WORDS.contains(&w.as_str()) || names.iter().any(|n| w == n || w.strip_suffix("'s") == Some(n))
        })
}

fn cites_person(text: &str, names: &[String]) -> bool {
    if ["用户", "使用者", "主人"].iter().any(|w| text.contains(w)) {
        return true;
    }
    let words = words(text);
    words.iter().enumerate().any(|(i, w)| {
        let before = i.checked_sub(1).map_or("", |j| words[j].as_str());
        let after = words.get(i + 1).map_or("", String::as_str);
        names.iter().any(|n| w == n || w.strip_suffix("'s") == Some(n))
            || matches!(w.as_str(), "owner" | "owner's" | "user's")
            || (w == "user" && (matches!(before, "the" | "per" | "by" | "from") || SAID.contains(&after)))
            || (matches!(w.as_str(), "me" | "my") && matches!(before, "told" | "asked" | "wants"))
    })
}

fn indent(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ' || *c == '\t').map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

fn bullet(trimmed: &str) -> Option<char> {
    let mut chars = trimmed.chars();
    let marker = chars.next().filter(|c| matches!(c, '-' | '*' | '+'))?;
    (matches!(chars.next(), Some(' ' | '\t')) && !rule_line(trimmed) && !chars.as_str().trim().is_empty())
        .then_some(marker)
}

/// A thematic break ("---", "* * *") or a setext underline ("===").
fn rule_line(trimmed: &str) -> bool {
    let mut marks = trimmed.chars().filter(|c| !c.is_whitespace());
    let Some(first) = marks.next().filter(|c| matches!(c, '-' | '*' | '_' | '=')) else { return false };
    let mut n = 1;
    for c in marks {
        if c != first {
            return false;
        }
        n += 1;
    }
    n >= 3 || matches!(first, '=' | '-')
}

fn heading(line: &str) -> Option<(usize, &str)> {
    if indent(line) > 3 {
        return None;
    }
    let t = line.trim();
    let level = t.chars().take_while(|c| *c == '#').count();
    let rest = &t[level..];
    ((1..=6).contains(&level) && (rest.is_empty() || rest.starts_with([' ', '\t']))).then(|| (level, rest.trim()))
}

fn numbered(trimmed: &str) -> bool {
    let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && (trimmed[digits..].starts_with(". ") || trimmed[digits..].starts_with(") "))
}

fn fence(trimmed: &str) -> bool {
    trimmed.starts_with("```") || trimmed.starts_with("~~~")
}

/// Whether an HTML comment is open after `line`, given whether one was before it.
fn comment_after(line: &str, mut open: bool) -> bool {
    let mut rest = line;
    loop {
        let mark = if open { "-->" } else { "<!--" };
        let Some(at) = rest.find(mark) else { return open };
        rest = &rest[at + mark.len()..];
        open = !open;
    }
}

/// The units of `content`, in file order. `names` are the owner's.
pub fn parse(content: &str, names: &[String]) -> Vec<Unit> {
    let lines: Vec<&str> = content.split_inclusive('\n').collect();
    let mut offsets = Vec::with_capacity(lines.len() + 1);
    let mut at = 0;
    for line in &lines {
        offsets.push(at);
        at += line.len();
    }
    offsets.push(at);
    let bare = |i: usize| lines[i].trim_end_matches(['\n', '\r']).trim_start_matches('\u{feff}');

    let mut out = Vec::new();
    let (mut fenced, mut comment) = (false, false);
    let mut stack: Vec<(usize, String)> = Vec::new();
    // A line such as "Rules from the user:" that introduces the list under it.
    let mut lead: Option<String> = None;
    let mut paragraph: Option<String> = None;
    let mut i = 0;
    // Frontmatter that never closes swallows the file: nothing in it is touched.
    if !lines.is_empty() && bare(0).trim() == "---" {
        i = (1..lines.len()).find(|&j| bare(j).trim() == "---").map_or(lines.len(), |j| j + 1);
    }
    while i < lines.len() {
        let line = bare(i);
        let t = line.trim();
        let previous = paragraph.take();
        if fenced {
            fenced = !fence(t);
        } else if comment {
            comment = comment_after(t, true);
        } else if fence(t) {
            fenced = true;
        } else if t.starts_with("<!--") {
            comment = comment_after(t, false);
        } else if let Some((level, text)) = heading(line) {
            stack.retain(|(l, _)| *l < level);
            stack.push((level, text.to_owned()));
            lead = None;
        } else if let Some(text) = previous.filter(|_| rule_line(t) && !t.starts_with(['*', '_'])) {
            let level = if t.starts_with('=') { 1 } else { 2 };
            stack.retain(|(l, _)| *l < level);
            stack.push((level, text));
            lead = None;
        } else if let Some(marker) = bullet(t) {
            let own = indent(line);
            let (mut end, mut j, mut blank, mut lazy) = (i + 1, i + 1, false, false);
            while j < lines.len() {
                let next = bare(j);
                let n = next.trim();
                if n.is_empty() {
                    blank = true;
                } else if indent(next) > own {
                    (end, blank) = (j + 1, false);
                } else if blank
                    || bullet(n).is_some()
                    || numbered(n)
                    || rule_line(n)
                    || heading(next).is_some()
                    || fence(n)
                    || n.starts_with("<!--")
                {
                    break;
                } else {
                    // A line that carries the sentence on without indentation: where the bullet ends is a guess.
                    (end, lazy) = (j + 1, true);
                }
                j += 1;
            }
            let marks = (i..end).filter(|&k| fence(bare(k).trim())).count();
            let open_comment = (i..end).fold(false, |open, k| comment_after(bare(k), open));
            (fenced, comment) = (marks % 2 == 1, open_comment);
            let text = &content[offsets[i]..offsets[end]];
            let headings: Vec<String> = stack.iter().map(|(_, h)| h.clone()).collect();
            let conversation = headings.iter().any(|h| h == SECTION);
            let unclear = if own > 0 {
                Some("it is nested under something else")
            } else if lazy {
                Some("it runs on into an unindented line")
            } else if fenced || comment {
                Some("it leaves a code block or comment open")
            } else {
                None
            };
            let under: Vec<&String> = headings.iter().chain(lead.iter()).collect();
            let protected = if under.iter().any(|h| h.to_lowercase().contains("learned skills")) {
                Some("it is under Learned skills")
            } else if under.iter().any(|h| protected_heading(h, names)) {
                Some("its heading is about the person, rules or preferences")
            } else if cites_person(text, names) {
                Some("it cites the person")
            } else {
                None
            };
            out.push(Unit {
                start: offsets[i],
                end: offsets[end],
                line: i + 1,
                marker,
                headings,
                conversation,
                unclear,
                protected,
            });
            i = end;
            continue;
        } else if !t.is_empty() {
            lead = (t.ends_with(':') || t.starts_with("**")).then(|| t.to_owned());
            paragraph = Some(t.to_owned());
        }
        i += 1;
    }
    out
}
