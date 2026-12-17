//! What every block's check is made of: reading a string, a whole number, a list or a word of an enum out of JSON,
//! holding it to its limit and noting a refusal. The limits themselves are the generated consts; this file holds none.

use std::collections::BTreeSet;

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::r#gen::{
    BLOCK_ID_MAX_CHARS, FILE_REF_MAX_CHARS, FILE_REF_MIN_CHARS, PlaceRules, TARGET_HREF_MAX_CHARS,
};
use crate::validate::{Code, Limit, Refusal, Rules};
use crate::words;

pub type M = Map<String, Value>;

/// How a string is held beyond its length.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plain,
    /// A label or title: it may not start with an emoji.
    Label,
    /// The text of a text block: it may hold newlines, and no markup.
    Md,
}

/// A string field: its key, the limit key the place may narrow, and its bounds in characters.
pub struct Str<'a> {
    pub key: &'a str,
    pub lim: &'a str,
    pub min: usize,
    pub max: usize,
    pub kind: Kind,
    pub req: bool,
}

impl<'a> Str<'a> {
    pub const fn new(key: &'a str, lim: &'a str, min: usize, max: usize, req: bool) -> Self {
        Self {
            key,
            lim,
            min,
            max,
            kind: Kind::Plain,
            req,
        }
    }
    pub const fn label(mut self) -> Self {
        self.kind = Kind::Label;
        self
    }
    pub const fn md(mut self) -> Self {
        self.kind = Kind::Md;
        self
    }
}

/// A list field: its key, the limit key and its bounds in items.
pub struct Lst {
    pub key: &'static str,
    pub lim: &'static str,
    pub min: usize,
    pub max: usize,
    pub req: bool,
}

pub fn at(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_string()
    } else {
        format!("{path}.{key}")
    }
}

pub fn nth(path: &str, i: usize) -> String {
    format!("{path}[{i}]")
}

pub fn present<'v>(m: &'v M, key: &str) -> Option<&'v Value> {
    m.get(key).filter(|v| !v.is_null())
}

/// A limit as a whole number, which is what JSON numbers are compared as.
pub fn n(x: usize) -> i64 {
    i64::try_from(x).unwrap_or(i64::MAX)
}

/// `^[A-Za-z0-9:_.-]{1,max}$`: an id, a ref, an agent or a service name.
pub fn ident_ok(s: &str, max: usize) -> bool {
    (1..=max).contains(&s.chars().count())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '_' | '.' | '-'))
}

pub struct Cx {
    narrow: Vec<(String, Limit)>,
    pub index: Option<usize>,
    pub out: Vec<Refusal>,
}

impl Cx {
    pub fn new(rules: &Rules, place: PlaceRules) -> Self {
        let mut narrow: Vec<(String, Limit)> = place
            .narrow
            .iter()
            .map(|&(key, prop, v)| {
                let limit = if prop.starts_with("min") {
                    Limit {
                        min: Some(v),
                        max: None,
                    }
                } else {
                    Limit {
                        min: None,
                        max: Some(v),
                    }
                };
                (key.to_string(), limit)
            })
            .collect();
        narrow.extend(rules.narrow.iter().map(|(k, l)| ((*k).to_string(), *l)));
        Self {
            narrow,
            index: None,
            out: Vec::new(),
        }
    }

    pub fn refuse(&mut self, path: &str, code: Code, message: impl Into<String>) {
        if self.out.len() >= REFUSALS_MAX {
            return;
        }
        self.out.push(Refusal {
            index: self.index,
            path: path.to_string(),
            code,
            message: message.into(),
        });
    }

    /// A limit as the place leaves it: a place may only narrow.
    fn bounds(&self, key: &str, min: usize, max: usize) -> (usize, usize) {
        let (mut lo, mut hi) = (min, max);
        for (k, l) in &self.narrow {
            if k == key {
                lo = lo.max(l.min.unwrap_or(0));
                hi = hi.min(l.max.unwrap_or(usize::MAX));
            }
        }
        (lo, hi)
    }

    /// An object, or a refusal; its keys that the contract doesn't have are refused.
    pub fn object<'v>(&mut self, path: &str, v: &'v Value, known: &[&str]) -> Option<&'v M> {
        let Some(m) = v.as_object() else {
            self.refuse(path, Code::WrongType, "an object is expected");
            return None;
        };
        for key in m.keys().filter(|k| !known.contains(&k.as_str())) {
            self.refuse(
                &at(path, key),
                Code::UnknownField,
                "the contract has no such field",
            );
        }
        Some(m)
    }

    fn missing(&mut self, path: &str, key: &str) {
        self.refuse(&at(path, key), Code::Missing, "required");
    }

    pub fn string(&mut self, path: &str, m: &M, s: &Str) -> Option<String> {
        let here = at(path, s.key);
        let Some(v) = present(m, s.key) else {
            if s.req {
                self.missing(path, s.key);
            }
            return None;
        };
        let Some(raw) = v.as_str() else {
            self.refuse(&here, Code::WrongType, "a string is expected");
            return None;
        };
        let text = raw.trim();
        if text.chars().any(|c| words::control(c, s.kind == Kind::Md)) {
            self.refuse(&here, Code::BadChars, "control characters are refused");
            return None;
        }
        if text.chars().any(words::refused_char) {
            self.refuse(
                &here,
                Code::BadChars,
                "bidi controls and lock, key and shield emoji are refused",
            );
            return None;
        }
        if s.kind == Kind::Label && words::starts_with_emoji(text) {
            self.refuse(
                &here,
                Code::BadChars,
                "a label starts with words, not an emoji",
            );
            return None;
        }
        if s.kind == Kind::Md && words::markup(text) {
            self.refuse(
                &here,
                Code::Markup,
                "plain text, bold, italic and - bullets only",
            );
            return None;
        }
        let (lo, hi) = self.bounds(s.lim, s.min, s.max);
        let len = text.chars().count();
        if len < lo {
            self.refuse(&here, Code::TooShort, format!("at least {lo} characters"));
            return None;
        }
        if len > hi {
            self.refuse(&here, Code::TooLong, format!("at most {hi} characters"));
            return None;
        }
        // An optional string with nothing in it is none: one way to say it, so validating the output changes nothing.
        (s.req || !text.is_empty()).then(|| text.to_string())
    }

    pub fn int(
        &mut self,
        path: &str,
        m: &M,
        key: &str,
        req: bool,
        lo: i64,
        hi: i64,
    ) -> Option<i64> {
        let here = at(path, key);
        let Some(v) = present(m, key) else {
            if req {
                self.missing(path, key);
            }
            return None;
        };
        let Some(x) = v.as_i64() else {
            self.refuse(&here, Code::BadNumber, "a whole number is expected");
            return None;
        };
        if x < lo || x > hi {
            self.refuse(&here, Code::BadNumber, format!("between {lo} and {hi}"));
            return None;
        }
        Some(x)
    }

    pub fn boolean(&mut self, path: &str, m: &M, key: &str) -> Option<bool> {
        let v = present(m, key)?;
        let b = v.as_bool();
        if b.is_none() {
            self.refuse(&at(path, key), Code::WrongType, "true or false is expected");
        }
        b
    }

    /// A word of a contract enum. A word the contract doesn't have, and `unknown` itself, are refused.
    pub fn word<T: Copy + DeserializeOwned>(
        &mut self,
        path: &str,
        m: &M,
        key: &str,
        req: bool,
        as_str: fn(T) -> &'static str,
    ) -> Option<T> {
        let here = at(path, key);
        let Some(v) = present(m, key) else {
            if req {
                self.missing(path, key);
            }
            return None;
        };
        let known = v.as_str().filter(|s| *s != "unknown").and_then(|s| {
            serde_json::from_value::<T>(v.clone())
                .ok()
                .filter(|t| as_str(*t) == s)
        });
        if known.is_none() {
            self.refuse(&here, Code::BadEnum, "not a word of the contract");
        }
        known
    }

    /// A list, held to its count.
    pub fn list<'v>(&mut self, path: &str, m: &'v M, l: &Lst) -> Option<&'v [Value]> {
        let here = at(path, l.key);
        let Some(v) = present(m, l.key) else {
            if l.req {
                self.missing(path, l.key);
            }
            return None;
        };
        let Some(items) = v.as_array() else {
            self.refuse(&here, Code::WrongType, "a list is expected");
            return None;
        };
        let (lo, hi) = self.bounds(l.lim, l.min, l.max);
        if items.len() < lo {
            self.refuse(&here, Code::TooFew, format!("at least {lo} items"));
        } else if items.len() > hi {
            self.refuse(&here, Code::TooMany, format!("at most {hi} items"));
        }
        // Past the limit the rest is not looked at: one more than it allows is proof enough.
        Some(&items[..items.len().min(hi.saturating_add(1))])
    }

    /// An id the host issued for a file: never a path or an address.
    pub fn file(&mut self, path: &str, m: &M, key: &str, req: bool) -> Option<String> {
        let s = self.string(path, m, &Str::new(key, "", 0, usize::MAX, req))?;
        let here = at(path, key);
        let lower = s.to_lowercase();
        if s.contains("://")
            || lower.starts_with("data:")
            || s.starts_with('/')
            || s.starts_with('~')
        {
            self.refuse(
                &here,
                Code::RemoteImage,
                "a file is an id the host issued, never an address or a path",
            );
            return None;
        }
        let ok = (FILE_REF_MIN_CHARS..=FILE_REF_MAX_CHARS).contains(&s.chars().count())
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !ok {
            self.refuse(&here, Code::BadFile, "not a file id");
            return None;
        }
        Some(s)
    }

    /// A name of something Kith holds: an agent, a service, a ref.
    pub fn ident(
        &mut self,
        path: &str,
        m: &M,
        key: &str,
        req: bool,
        code: Code,
        max: usize,
    ) -> Option<String> {
        let s = self.string(path, m, &Str::new(key, "", 0, usize::MAX, req))?;
        if !ident_ok(&s, max) {
            self.refuse(&at(path, key), code, "letters, digits and : _ . - only");
            return None;
        }
        Some(s)
    }

    pub fn id(
        &mut self,
        path: &str,
        m: &M,
        fill: &str,
        max: usize,
        seen: &mut BTreeSet<String>,
    ) -> String {
        let here = at(path, "id");
        let given = self.string(path, m, &Str::new("id", "", 0, usize::MAX, false));
        let id = given.clone().unwrap_or_else(|| fill.to_string());
        if given.is_some() && !ident_ok(&id, max.min(BLOCK_ID_MAX_CHARS)) {
            self.refuse(
                &here,
                Code::BadId,
                "letters, digits and : _ . - only, within the limit",
            );
        } else if !seen.insert(id.clone()) {
            self.refuse(&here, Code::DuplicateId, "ids are unique");
        }
        id
    }

    /// An https address a person may be sent to: a named host with a dot, no userinfo, no IP, no localhost.
    pub fn href(
        &mut self,
        path: &str,
        m: &M,
        key: &str,
        req: bool,
        lim: &'static str,
        max: usize,
    ) -> Option<String> {
        let s = self.string(
            path,
            m,
            &Str::new(key, lim, 0, max.min(TARGET_HREF_MAX_CHARS), req),
        )?;
        if !href_ok(&s) {
            self.refuse(
                &at(path, key),
                Code::BadHref,
                "an https address with a named host",
            );
            return None;
        }
        Some(s)
    }

    /// A name a person reads: no look-alike spelling. Card words are fine in it (a sender named Grant, a place
    /// called Key West): nothing here is tapped as a host card's own ask.
    pub fn name(&mut self, path: &str, key: &str, s: Option<&String>) {
        if s.is_some_and(|s| words::mixed_script(s)) {
            self.refuse(
                &at(path, key),
                Code::BadChars,
                "a word mixes Latin with Cyrillic or Greek letters",
            );
        }
    }

    /// Text a person may tap: no look-alike spelling, and none of a host card's words.
    pub fn tappable(&mut self, path: &str, key: &str, s: Option<&String>) {
        let before = self.out.len();
        self.name(path, key, s);
        if self.out.len() == before && s.is_some_and(|s| words::host_card(s)) {
            self.refuse(
                &at(path, key),
                Code::HostCardWords,
                "a card of its own says that, not a block",
            );
        }
    }

    pub fn secret(&mut self, path: &str, key: &str, s: Option<&String>) -> bool {
        let hit = s.is_some_and(|s| words::secret(s));
        if hit {
            self.refuse(
                &at(path, key),
                Code::SecretField,
                "never ask for a password, key or secret",
            );
        }
        hit
    }
}

/// The most refusals one validation reports: a flood of them says nothing more.
const REFUSALS_MAX: usize = 50;

fn href_ok(s: &str) -> bool {
    if s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let Some(rest) = s.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') || authority.starts_with('[') {
        return false;
    }
    let (host, port) = authority
        .split_once(':')
        .map_or((authority, None), |(h, p)| (h, Some(p)));
    if port.is_some_and(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit())) {
        return false;
    }
    let host = host.to_ascii_lowercase();
    if !host.contains('.')
        || host == "localhost"
        || [".localhost", ".local", ".internal", ".lan", ".home.arpa"]
            .iter()
            .any(|s| host.ends_with(s))
    {
        return false;
    }
    if !host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
    {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    // An IP literal (dotted or not) ends in a number; a name ends in a label that starts with a letter.
    labels
        .iter()
        .all(|l| !l.is_empty() && !l.starts_with('-') && !l.ends_with('-'))
        && labels
            .last()
            .is_some_and(|l| l.starts_with(|c: char| c.is_ascii_alphabetic()))
}

#[cfg(test)]
mod tests {
    use super::href_ok;

    #[test]
    fn hrefs() {
        assert!(href_ok("https://claude.ai/artifact/x?y=1"));
        assert!(href_ok("https://a.example.com:8443/p"));
        for bad in [
            "http://a.com",
            "https://user@a.com",
            "https://127.0.0.1/",
            "https://[::1]/",
            "https://localhost/",
            "https://a.localhost/",
            "https://a b.com/",
            "https://nodot/",
            "https://1.2.3.4",
            "ftp://a.com",
            "https://a.com:/",
        ] {
            assert!(!href_ok(bad), "{bad}");
        }
    }
}
