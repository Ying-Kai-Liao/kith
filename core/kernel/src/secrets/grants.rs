//! Which profile an agent uses for a service, and what the profile's secrets resolve to (`granted`, `grant_for`, `secrets`,
//! `resolve_ref`, `browser_profile` of `kernel/bin/kith-auth`). A value is read from where its profile says (Keychain, a
//! variable, a file) when it is asked for and goes to the caller only: never to argv, a file or a log.

use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

use super::session::Session;
use super::{
    Die, R, arr, canonical, cut_off, die, get, is_owner, owner, run_command_with_timeout, truthy,
};

/// A locked Keychain or an access prompt must not hang a headless run.
const KEYCHAIN_LIMIT: Duration = Duration::from_secs(10);
/// `op read` may go to the network.
const OP_LIMIT: Duration = Duration::from_secs(30);
/// The profile that holds the 1Password service-account token (`OP_PROFILE` in `kith-auth`).
const OP_PROFILE: &str = "onepassword/default";
const OP_TOKEN: &str = "OP_SERVICE_ACCOUNT_TOKEN";
/// The profile's person that means "shared on purpose", even for a service whose profiles are personal.
const SHARED: &str = "*";

/// `(profile, why not, refused)` of `granted`.
pub(super) type Granted = (Option<String>, String, bool);

impl Session<'_> {
    /// Whether a service's profiles belong to someone unless marked shared: logins (a Chrome profile, a `ChatGPT` login) and
    /// browser profiles are; API keys and bots aren't. A service json can say `"personal": true` or `false`.
    fn personal(&self, svc: &str) -> R<bool> {
        let spec = match self.service_file(svc, None) {
            Some(f) => super::session::read_spec(&f)?,
            None => return Ok(false),
        };
        Ok(match spec.get("personal") {
            Some(p) => truthy(p),
            None => matches!(get(&spec, "kind").as_str(), Some("login" | "browser")),
        })
    }

    /// Whether a service is a connector: an MCP server (the host's mirror writes these with `"kind": "mcp"` and a `connector`
    /// block). A service with no file counts as one too: a non-owner run can't tell it from a connector, so it fails closed.
    pub(super) fn connector(&self, svc: &str, agent: &str) -> R<bool> {
        let Some(f) = self.service_file(svc, Some(agent)) else {
            return Ok(true);
        };
        let spec = super::session::read_spec(&f)?;
        Ok(get(&spec, "kind").as_str() == Some("mcp") || truthy(get(&spec, "connector")))
    }

    /// `owner_of(auth, profile)`: whose a profile is: its `person`, else the owner's when its service is personal, else no
    /// one's (shared). With no owner named yet "the owner" still owns it, so other people's runs are refused all the same.
    fn owner_of(&self, profile: &str) -> R<Option<String>> {
        let belongs = get(get(get(self.auth, "profiles"), profile), "person");
        if belongs.as_str() == Some(SHARED) {
            return Ok(None);
        }
        if truthy(belongs) {
            return Ok(Some(
                belongs.as_str().map_or_else(String::new, str::to_owned),
            ));
        }
        let svc = profile.split('/').next().unwrap_or_default();
        Ok(if self.personal(svc)? {
            Some(owner(self.auth).unwrap_or_else(|| "the owner".to_owned()))
        } else {
            None
        })
    }

    /// `granted(auth, agent, svc, person)`: the person's own grant (`<agent>@<person>`) first, then the agent's. A profile that
    /// belongs to someone else is never handed over, so a missing personal grant can't fall back to another person's account.
    pub fn granted(&self, agent: &str, svc: &str, person: Option<&str>) -> R<Granted> {
        // a run's own read (mcp-config, exec) as against a listing for some person
        let run = person.is_none();
        let person = person.map_or_else(|| self.acting(), str::to_owned);
        if run && !person.is_empty() && !is_owner(self.auth, &person) && cut_off(self.auth, &person)
        {
            // the person's revoke or suspend, checked in this same read of their grant: nothing of theirs starts
            return Ok((None, format!("{person}'s access was removed"), true));
        }
        let grants = get(self.auth, "grants");
        // a connector is the person's own account or nothing: never the agent's own row (the owner's account), because a
        // key-injected server starts without asking the host (guest-own-connectors I2)
        let own_only = !is_owner(self.auth, &person) && self.connector(svc, agent)?;
        let pick = |v: &Value| -> Option<Value> { truthy(v).then(|| v.clone()) };
        let mut found = if person.is_empty() {
            None
        } else {
            // the row is the person's current id's: after a rename a run may still carry the first one
            pick(get(
                get(
                    grants,
                    &format!("{agent}@{}", canonical(self.auth, &person)),
                ),
                svc,
            ))
        }
        .or_else(|| {
            if own_only {
                None
            } else {
                pick(get(get(grants, agent), svc))
            }
        });
        // several (the channels' bots): the first, unless the caller picks one (KITH_AUTH_PROFILE)
        if let Some(Value::Array(list)) = &found {
            let want = self.env.get("KITH_AUTH_PROFILE").filter(|p| !p.is_empty());
            found = match want {
                Some(w) => list.iter().find(|p| p.as_str() == Some(w)).cloned(),
                None => list.first().cloned(),
            };
        }
        let Some(profile) = found
            .filter(truthy)
            .map(|p| p.as_str().map_or_else(|| p.to_string(), str::to_owned))
        else {
            if own_only {
                return Ok((
                    None,
                    format!("{person} has no account of their own for {svc} on {agent}"),
                    true,
                ));
            }
            return Ok((
                None,
                format!("{agent} has no grant for {svc} (kith-auth grant {agent} {svc} <profile>)"),
                false,
            ));
        };
        if own_only {
            // the profile must be this person's own (their id now or an old one); shared ("*"), lent and unowned are not
            let mine = get(get(get(self.auth, "profiles"), &profile), "person")
                .as_str()
                .is_some_and(|p| canonical(self.auth, p) == canonical(self.auth, &person));
            if !mine {
                return Ok((
                    None,
                    format!("{profile} is not {person}'s own account for {svc}"),
                    true,
                ));
            }
        }
        // G6: an owner run never holds an account that is a guest's (not empty, not the owner's, not shared "*")
        if !own_only && is_owner(self.auth, &person) {
            let theirs = get(get(get(self.auth, "profiles"), &profile), "person")
                .as_str()
                .filter(|p| !p.is_empty() && *p != SHARED)
                .map(|p| canonical(self.auth, p))
                .filter(|p| !is_owner(self.auth, p));
            if let Some(theirs) = theirs {
                return Ok((
                    None,
                    format!(
                        "{profile} is {theirs}'s account, not the owner's, so {agent} can't use it for {svc} in an owner run"
                    ),
                    true,
                ));
            }
        }
        let belongs = self.owner_of(&profile)?;
        let lent = arr(get(get(get(self.auth, "profiles"), &profile), "with"));
        // owner runs: never refused
        // (an own-only run already proved the profile is theirs above, by canonical id)
        if let Some(belongs) =
            belongs.filter(|b| !own_only && !b.is_empty() && !person.is_empty() && *b != person)
            && !lent
                .iter()
                .any(|l| l.as_str() == Some(canonical(self.auth, &person).as_str()))
        {
            return Ok((
                None,
                format!(
                    "{profile} is {belongs}'s and this run is for {person} \
                     (kith-auth grant {agent}@{person} {svc} <their profile>)"
                ),
                true,
            ));
        }
        Ok((Some(profile), String::new(), false))
    }

    /// `grant_for`: the profile name this agent may use for svc, or the refusal.
    pub fn grant_for(&self, agent: &str, svc: &str) -> R<String> {
        if agent.is_empty() {
            return die(format!(
                "who is asking for {svc}? (KITH_AGENT is not set; tools pass --for <agent>)"
            ));
        }
        match self.granted(agent, svc, None)? {
            (Some(p), _, _) => Ok(p),
            (None, why, _) => die(why),
        }
    }

    /// `resolve_ref(ref)`: the value a profile's reference names, or `None` when it does not resolve.
    pub fn resolve_ref(&self, reference: &str) -> Option<String> {
        let (kind, rest) = reference.split_once(':').unwrap_or((reference, ""));
        match kind {
            "env" => self.env.get(rest).cloned(),
            "env-file" => {
                let (path, var) = rest.split_once('#').unwrap_or((rest, ""));
                let file = super::session::expanduser(&self.env, path);
                let text = std::fs::read_to_string(file).ok()?;
                text.lines().find_map(|line| {
                    let line = line.trim();
                    let line = match line.strip_prefix("export") {
                        Some(r) if r.starts_with(char::is_whitespace) => r.trim_start(),
                        _ => line,
                    };
                    let (k, v) = line.split_once('=')?;
                    (k.trim() == var).then(|| v.trim().trim_matches(['"', '\'']).to_owned())
                })
            }
            "keychain" => {
                let (svc, account) = rest.split_once('#').unwrap_or((rest, ""));
                // `security` writes the item and so trusts only itself: never a read through the Keychain API, which would ask
                // the owner to allow it on every server start
                let mut cmd = std::process::Command::new(self.security_bin());
                cmd.args(["find-generic-password", "-s", svc, "-a", account, "-w"]);
                run_command_with_timeout(cmd, KEYCHAIN_LIMIT)
                    .map(|out| out.trim_end_matches('\n').to_owned())
            }
            "op" if is_op_reference(rest) => {
                // a 1Password reference, read when a run starts; `op` runs with the profile's service-account token
                let bin = self
                    .env
                    .get("KITH_OP_BIN")
                    .filter(|b| !b.is_empty())
                    .map_or("op", String::as_str);
                let mut cmd = std::process::Command::new(bin);
                cmd.args(["read", "--no-newline", rest]);
                if let Some(token) = self.op_token() {
                    cmd.env(OP_TOKEN, token);
                }
                run_command_with_timeout(cmd, OP_LIMIT)
                    .map(|out| out.trim_end_matches('\n').to_owned())
            }
            _ => None,
        }
    }

    /// `op_token(auth)`: the service-account token of the `onepassword/default` profile when it has one that resolves (never
    /// itself an `op:` reference).
    fn op_token(&self) -> Option<String> {
        let reference = get(get(get(self.auth, "profiles"), OP_PROFILE), OP_TOKEN)
            .as_str()
            .filter(|r| !r.is_empty() && !r.starts_with("op:"))?;
        self.resolve_profile_ref(OP_PROFILE, reference)
            .filter(|v| !v.is_empty())
    }

    /// `resolve_profile_ref`: `resolve_ref` for a reference a profile holds; `None` for a Keychain reference of another
    /// incarnation than the profile has now (`keychain:kith/<profile>@<inc>#VAR`; a plain one is `0`), so a re-made account
    /// never reads the items of the one it replaced.
    pub fn resolve_profile_ref(&self, profile: &str, reference: &str) -> Option<String> {
        if self.ref_stale(profile, reference) {
            return None;
        }
        self.resolve_ref(reference)
    }

    fn ref_stale(&self, profile: &str, reference: &str) -> bool {
        let Some(rest) = reference.strip_prefix("keychain:") else {
            return false;
        };
        let item = rest.split_once('#').map_or(rest, |(i, _)| i);
        let Some(item) = item.strip_prefix("kith/") else {
            return false;
        };
        let (name, inc) = item.split_once('@').unwrap_or((item, "0"));
        let now = match get(get(self.auth, "profile_incs"), profile) {
            Value::String(i) => i.as_str(),
            Value::Null => "0",
            _ => return true,
        };
        name == profile && inc != now
    }

    /// The one tool that reads and writes Keychain items.
    fn security_bin(&self) -> String {
        self.env
            .get("KITH_SECURITY_BIN")
            .filter(|b| !b.is_empty())
            .cloned()
            .unwrap_or_else(|| "/usr/bin/security".to_owned())
    }

    /// `secrets(auth, svc, profile, agent, optional)`: `{VAR: value}` for every secret the service needs, from the profile, in
    /// the order the service names them. A missing one is a refusal. With `optional` (exec; never mcp-config) the names the
    /// service lists under `optional` (a migrated connector's key that was empty when the keys moved) follow: filled when the
    /// profile holds a reference at its current incarnation, skipped when it holds none or one of another incarnation, a
    /// refusal when this incarnation's reference does not resolve.
    pub fn secrets(
        &self,
        svc: &str,
        profile: &str,
        agent: &str,
        optional: bool,
    ) -> R<Vec<(String, String)>> {
        let refs = get(get(self.auth, "profiles"), profile);
        if refs.is_null() {
            return die(format!(
                "no profile '{profile}' in {}",
                self.c.auth.display()
            ));
        }
        let spec = self.service(svc, Some(agent))?;
        let mut out = Vec::new();
        for var in arr(get(&spec, "secrets")) {
            let var = var.as_str().unwrap_or_default();
            let reference = get(refs, var).as_str().filter(|r| !r.is_empty());
            let value = reference
                .and_then(|r| self.resolve_profile_ref(profile, r))
                .filter(|v| !v.is_empty());
            let Some(value) = value else {
                return Err(Die {
                    msg: format!(
                        "{profile}: {var} does not resolve ({}; kith-auth set {profile} {var})",
                        reference.unwrap_or("not set")
                    ),
                    code: 1,
                });
            };
            out.push((var.to_owned(), value));
        }
        let names = if optional {
            arr(get(&spec, "optional"))
        } else {
            &[]
        };
        for var in names {
            let var = var.as_str().unwrap_or_default();
            let Some(reference) = get(refs, var).as_str().filter(|r| !r.is_empty()) else {
                continue;
            };
            if self.ref_stale(profile, reference) {
                continue;
            }
            let Some(value) = self.resolve_ref(reference).filter(|v| !v.is_empty()) else {
                return Err(Die {
                    msg: format!(
                        "{profile}: {var} does not resolve ({reference}; kith-auth set {profile} {var})"
                    ),
                    code: 1,
                });
            };
            out.push((var.to_owned(), value));
        }
        Ok(out)
    }

    /// `browser_profile(auth, agent)`: `(profile name, its browser, its folder)` of the browser profile this agent's browser
    /// tools open. Without a grant, the agent's own; for someone other than the owner, one of their own (the agent's own
    /// holds the owner's logins). A profile that is someone else's is a refusal.
    pub fn browser_profile(&self, agent: &str) -> R<(String, Option<String>, PathBuf)> {
        let person = self.acting();
        let (granted, why, refused) = self.granted(agent, "browser", None)?;
        if refused {
            return die(why);
        }
        let name = granted.unwrap_or_else(|| {
            if is_owner(self.auth, &person) {
                format!("browser/{agent}")
            } else {
                format!("browser/{agent}-{person}")
            }
        });
        let browser = get(get(get(self.auth, "profiles"), &name), "browser")
            .as_str()
            .filter(|b| !b.is_empty())
            .map(str::to_owned);
        let leaf = name.split_once('/').map_or(name.as_str(), |(_, r)| r);
        let folder = self.paths.machine.join("browsers").join(leaf);
        Ok((name, browser, folder))
    }
}

/// `OP_REF_RE`: `op://` and something with no whitespace in it (a value that starts `op://` is never an option to `op`).
fn is_op_reference(rest: &str) -> bool {
    rest.strip_prefix("op://")
        .is_some_and(|r| !r.is_empty() && !r.chars().any(char::is_whitespace))
}
