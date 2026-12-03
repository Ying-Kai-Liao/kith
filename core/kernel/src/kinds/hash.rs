//! The two hashes of a kind. Both are the first 16 lowercase hex characters of a SHA-256.
//!
//! The canonical JSON is built through `BTreeMap` on purpose: kith-kernel turns on `serde_json`'s `preserve_order`, and
//! cargo unifies features workspace-wide, so a `serde_json::Map` keeps insertion order and two machines could hash
//! the same rules differently.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// A JSON value with every object's keys sorted, no whitespace.
pub fn canonical(v: &Value) -> String {
    let mut out = String::new();
    write_canonical(v, &mut out);
    out
}

fn write_canonical(v: &Value, out: &mut String) {
    match v {
        Value::Object(m) => {
            let sorted: BTreeMap<&String, &Value> = m.iter().collect();
            out.push('{');
            for (i, (k, v)) in sorted.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(k.clone()).to_string());
                out.push(':');
                write_canonical(v, out);
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for (i, v) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(v, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

fn hex16(digest: &[u8]) -> String {
    let mut s = String::with_capacity(16);
    for b in digest.iter().take(8) {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// Every file of the folder in sorted relative-path order, each as `path \0 len \0 bytes`. Informational only: nothing
/// decides what is shown from it. `files` need not be sorted.
pub fn kind_hash(files: &[(String, Vec<u8>)]) -> String {
    let mut sorted: Vec<&(String, Vec<u8>)> = files.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut h = Sha256::new();
    for (path, bytes) in sorted {
        h.update(path.as_bytes());
        h.update([0]);
        h.update(bytes.len().to_string().as_bytes());
        h.update([0]);
        h.update(bytes);
    }
    hex16(&h.finalize())
}

/// The rules one section's data was validated under, hashed. `types` is sorted, after defaults; the title, `empty`,
/// `refresh`, `freshFor` and `audience` stay out so renaming a title or changing a refresh keeps the data.
pub struct SchemaOf<'a> {
    pub kind: &'a str,
    pub section: &'a str,
    pub place: &'a str,
    pub types: &'a [&'static str],
    pub max: usize,
    pub narrow: &'a BTreeMap<&'static str, usize>,
    pub script: Option<&'a str>,
}

impl SchemaOf<'_> {
    /// `agent` is the resolved filler (`@owner` replaced at bind).
    pub fn hash(&self, agent: &str) -> String {
        let mut types: Vec<&str> = self.types.to_vec();
        types.sort_unstable();
        let narrow: BTreeMap<&str, Value> = self
            .narrow
            .iter()
            .map(|(k, n)| (*k, json!({"max": n})))
            .collect();
        let v = json!({
            "v": 1,
            "kind": self.kind,
            "section": self.section,
            "place": self.place,
            "types": types,
            "max": self.max,
            "narrow": narrow,
            "fill": {"agent": agent, "script": self.script},
        });
        hex16(&Sha256::digest(canonical(&v).as_bytes()))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn canonical_sorts_keys_at_every_depth() {
        // Insertion order is kept by preserve_order; the canonical form must not depend on it.
        let a: Value =
            serde_json::from_str(r#"{"b":1,"a":{"z":[{"y":1,"x":2}],"c":null}}"#).unwrap();
        assert_eq!(
            canonical(&a),
            r#"{"a":{"c":null,"z":[{"x":2,"y":1}]},"b":1}"#
        );
    }

    #[test]
    fn kind_hash_ignores_the_order_files_are_given_in() {
        let f = vec![
            ("b".to_owned(), b"2".to_vec()),
            ("a".to_owned(), b"1".to_vec()),
        ];
        let g = vec![f[1].clone(), f[0].clone()];
        assert_eq!(kind_hash(&f), kind_hash(&g));
        assert_eq!(kind_hash(&f).len(), 16);
    }

    #[test]
    fn kind_hash_separates_path_from_bytes() {
        let a = vec![("ab".to_owned(), b"c".to_vec())];
        let b = vec![("a".to_owned(), b"bc".to_vec())];
        assert_ne!(kind_hash(&a), kind_hash(&b));
    }
}
