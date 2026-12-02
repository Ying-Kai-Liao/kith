//! How a migrated key connector starts (plan 7.3, option B): the mirror file holds its real command with `${VAR}` where
//! a secret goes, `kith-auth exec` fills those from the agent's account at spawn, and the host is not asked for a value.
//!
//! `Launch` is what the mirror needs and nothing else: argument words with the secrets cut out, and variable names. It is
//! built from the vault row when the catalog is written and kept in the catalog (no value: the secret part of a word is
//! replaced here, before anything is stored). The same cut tells the migration (O5) which values to copy into an account
//! and under what name (`arg_secrets`), so the file and the account can't drift apart.
//!
//! Names are stable on purpose: the mirror is rewritten on every catalog write and must not churn. A positional secret
//! is `ARG_<index>` (its place in the command, which F4 updates keep), a header is `HEADER_<NAME>`, an env key is itself.

use super::Connector;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Launch {
    /// stdio: the arguments with each secret part as `${ARG_<i>}` and every other `${` escaped as `$${`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// remote: header name to the variable `--header-env` reads it from, for each header that has a value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    /// The names the service declares in `secrets`: env keys with a value, then the argument variables, or the header
    /// variables.
    #[serde(default)]
    pub secrets: Vec<String>,
}

/// What kith-auth accepts as a secret name (`VAR_RE` in kernel/bin/kith-auth).
fn valid_var(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.len() <= 64
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub fn arg_var(index: usize) -> String {
    format!("ARG_{index}")
}

/// `Authorization` -> `HEADER_AUTHORIZATION`, `X-Api-Key` -> `HEADER_X_API_KEY`.
pub fn header_var(header: &str) -> String {
    let name: String =
        header.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' }).collect();
    format!("HEADER_{name}")
}

/// The secret part of argument `i`, as (what stays in front of it, the value): `-e NAME=value` and `--env NAME=value`
/// keep `NAME=`, a marked `--flag=value` keeps `--flag=`, a marked word is all value. None: nothing secret in it (or an
/// empty value, which has nothing to hide and no account could hold).
fn secret_part(args: &[String], i: usize, marked: bool) -> Option<(String, String)> {
    let a = &args[i];
    let env_pair = |prefix: &str, rest: &str| {
        let (name, value) = rest.split_once('=')?;
        Some((format!("{prefix}{name}="), value.to_owned()))
    };
    let inline = a.strip_prefix("--env=").map(|r| ("--env=", r)).or_else(|| a.strip_prefix("-e=").map(|r| ("-e=", r)));
    let found = if let Some((prefix, rest)) = inline {
        env_pair(prefix, rest)
    } else if i > 0 && matches!(args[i - 1].as_str(), "-e" | "--env") {
        env_pair("", a)
    } else {
        None
    };
    let found = found.or_else(|| {
        marked.then(|| match a.split_once('=') {
            Some((flag, v)) if flag.starts_with('-') => (format!("{flag}="), v.to_owned()),
            _ => (String::new(), a.clone()),
        })
    });
    found.filter(|(_, value)| !value.is_empty())
}

/// Every secret in the arguments as (variable, value), in argument order. None when a mark points outside them (a row
/// that can't be trusted to say where its secrets are). For the mirror and for the migration's copy.
pub fn arg_secrets(c: &Connector) -> Option<Vec<(String, String)>> {
    let marks = c.secret_args.as_deref()?;
    if marks.iter().any(|i| *i >= c.args.len()) {
        return None;
    }
    Some(
        (0..c.args.len())
            .filter_map(|i| secret_part(&c.args, i, marks.contains(&i)).map(|(_, value)| (arg_var(i), value)))
            .collect(),
    )
}

fn escaped(s: &str) -> String {
    s.replace("${", "$${")
}

/// Whether the host serves no value for `c`: it is migrated and the mirror can start it through kith-auth. A migrated row
/// that can't be cut (the mirror keeps its proxy form, which needs the host's values) is not one: it must not go dark.
pub fn through_auth(c: &Connector) -> bool {
    Launch::of(c).is_some()
}

/// One value the migration copies into the account: the text itself, or a 1Password reference kept as a pointer.
pub enum Item {
    Value(zeroize::Zeroizing<String>),
    /// An `op://` reference: kith-auth stores the pointer, the value is never read here.
    Op(String),
}

/// Whether the host may serve the vault's values of a migrated row to this caller: the check found the account the keys
/// were copied to (`<id>/default`) at the incarnation the copy named (`migrated_inc`). Any other account, or the same name
/// re-made since, has no right to what the vault holds (R-incRefs): its session must start again through kith-auth.
pub fn fallback_ok(c: &Connector, held: &super::access::Held) -> anyhow::Result<()> {
    let inc = held.inc.as_deref().unwrap_or("0");
    if held.profile.is_none() {
        anyhow::bail!("{} now runs only through an agent's account", c.name);
    }
    if held.profile.as_deref() == Some(format!("{}/default", c.id).as_str()) && c.migrated_inc.as_deref() == Some(inc) {
        return Ok(());
    }
    anyhow::bail!(
        "{} now starts through kith-auth with its account's keys; start the agent again to pick them up",
        c.name
    )
}

impl Launch {
    /// The launch the row would have once migrated; None when it could never be (the migration then leaves it alone).
    pub fn would_be(c: &Connector) -> Option<Self> {
        if c.migrated {
            return Self::of(c);
        }
        Self::of(&Connector { migrated: true, ..c.clone() })
    }

    /// Every value the account must hold for this launch, under the names `Launch` gave them: the env values, then the
    /// positional and flag secrets of the arguments (copied literally: the old path never resolved an argument), then the
    /// header values. A value the old path resolved with `op read` (an env or header value starting `op://`) is kept as the
    /// pointer it is. None when the names don't match `self.secrets` (a row this module can't account for).
    pub fn copies(&self, c: &Connector) -> Option<Vec<(String, Item)>> {
        let of = |v: &str| {
            if v.starts_with("op://") {
                Item::Op(v.to_owned())
            } else {
                Item::Value(zeroize::Zeroizing::new(v.to_owned()))
            }
        };
        let mut out: Vec<(String, Item)> = vec![];
        if c.command.is_some() {
            out.extend(c.env.iter().filter(|(_, v)| !v.trim().is_empty()).map(|(k, v)| (k.clone(), of(v))));
            out.extend(arg_secrets(c)?.into_iter().map(|(var, v)| (var, Item::Value(zeroize::Zeroizing::new(v)))));
        } else {
            for (header, var) in &self.headers {
                out.push((var.clone(), of(c.headers.get(header)?)));
            }
        }
        let mut names: Vec<&String> = out.iter().map(|(n, _)| n).collect();
        let mut declared: Vec<&String> = self.secrets.iter().collect();
        names.sort();
        declared.sort();
        (names == declared).then_some(out)
    }

    /// The launch of a migrated key connector; None for one that is not migrated, signs in, or whose row can't be cut
    /// safely (no marks, a mark out of range, a name kith-auth would refuse, two secrets under one name): the mirror then
    /// keeps the proxy form, which still works from the vault.
    pub fn of(c: &Connector) -> Option<Self> {
        if !c.migrated || c.oauth.is_some() {
            return None;
        }
        let mut secrets: Vec<String> = vec![];
        let mut launch = Self::default();
        if c.command.is_some() {
            let marks = c.secret_args.as_deref()?;
            arg_secrets(c)?;
            for (k, v) in &c.env {
                if !v.trim().is_empty() {
                    secrets.push(k.clone());
                }
            }
            for (i, a) in c.args.iter().enumerate() {
                launch.args.push(match secret_part(&c.args, i, marks.contains(&i)) {
                    Some((prefix, _)) => {
                        let var = arg_var(i);
                        secrets.push(var.clone());
                        format!("{}${{{var}}}", escaped(&prefix))
                    }
                    None => escaped(a),
                });
            }
        } else if c.url.is_some() {
            for (k, v) in &c.headers {
                if !v.trim().is_empty() {
                    let var = header_var(k);
                    launch.headers.insert(k.clone(), var.clone());
                    secrets.push(var);
                }
            }
        } else {
            return None;
        }
        let mut seen = HashSet::new();
        if !secrets.iter().all(|s| valid_var(s) && seen.insert(s.clone())) {
            return None;
        }
        launch.secrets = secrets;
        Some(launch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(args: &[&str], marks: Option<Vec<usize>>) -> Connector {
        Connector {
            id: "files".into(),
            name: "Files".into(),
            description: String::new(),
            registry_name: None,
            command: Some("npx".into()),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            env: BTreeMap::from([("API_KEY".into(), "ENVSECRET".into()), ("UNSET".into(), String::new())]),
            url: None,
            headers: BTreeMap::new(),
            oauth: None,
            secret_args: marks,
            migrated: true,
            migrated_inc: None,
            track: super::super::Track::default(),
        }
    }

    #[test]
    fn secrets_are_cut_out_by_mark_by_flag_and_by_env_pair() {
        let c = local(
            &["-y", "pkg@1.4.2", "POSITIONAL", "--token=FLAGVALUE", "-e", "NAME=PAIRVALUE", "--note", "a${b}"],
            Some(vec![2, 3]),
        );
        let l = Launch::of(&c).unwrap();
        assert_eq!(
            l.args,
            ["-y", "pkg@1.4.2", "${ARG_2}", "--token=${ARG_3}", "-e", "NAME=${ARG_5}", "--note", "a$${b}"]
        );
        assert_eq!(l.secrets, ["API_KEY", "ARG_2", "ARG_3", "ARG_5"], "an unset env key is not declared");
        assert_eq!(
            arg_secrets(&c).unwrap(),
            [
                ("ARG_2".into(), "POSITIONAL".into()),
                ("ARG_3".into(), "FLAGVALUE".into()),
                ("ARG_5".into(), "PAIRVALUE".into())
            ]
        );
        let text = serde_json::to_string(&l).unwrap();
        for value in ["POSITIONAL", "FLAGVALUE", "PAIRVALUE", "ENVSECRET"] {
            assert!(!text.contains(value), "{value} leaked");
        }
    }

    #[test]
    fn a_remote_connector_reads_each_header_from_a_variable() {
        let mut c = local(&[], None);
        c.command = None;
        c.url = Some("https://example.com/mcp".into());
        c.env.clear();
        c.headers = BTreeMap::from([("X-Api-Key".into(), "K".into()), ("Authorization".into(), "Bearer t".into())]);
        let l = Launch::of(&c).unwrap();
        assert_eq!(l.headers["Authorization"], "HEADER_AUTHORIZATION");
        assert_eq!(l.headers["X-Api-Key"], "HEADER_X_API_KEY");
        assert_eq!(l.secrets, ["HEADER_AUTHORIZATION", "HEADER_X_API_KEY"]);
        c.oauth = Some(super::super::oauth::OAuth::default());
        assert_eq!(Launch::of(&c), None, "a sign-in connector keeps the proxy form");
    }

    #[test]
    fn a_row_that_cannot_be_cut_safely_has_no_launch() {
        assert_eq!(Launch::of(&local(&["a"], None)), None, "no marks");
        assert_eq!(Launch::of(&local(&["a"], Some(vec![3]))), None, "a mark out of range");
        let mut c = local(&["a"], Some(vec![]));
        c.env.insert("BAD-NAME".into(), "x".into());
        assert_eq!(Launch::of(&c), None, "a name kith-auth refuses");
        let mut c = local(&["a"], Some(vec![]));
        c.migrated = false;
        assert_eq!(Launch::of(&c), None, "not migrated");
    }
}
