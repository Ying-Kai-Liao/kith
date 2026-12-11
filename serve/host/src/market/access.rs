//! The check every host-made connector call makes (plan section 7.3, invariant I8; model `AccountGrants.tla`, rules
//! checkedOld and incRefs): the agent that asks, and the person the run is for, still hold the connector, and that person
//! is not cut off. It is asked of the core's tables on every call, so a disconnect or a revoke stops the next call, not the
//! next session.
//!
//! The proxies (`kith serve mcp local|remote|composio`) send who they run for: `agent` (`KITH_AGENT`), `person`
//! (`KITH_PERSON`, absent for the owner's runs) and `profile` (`KITH_CONNECTOR_PROFILE`, which exec puts in the child once
//! the account is named). The host does not believe a name it can't match to a row:
//!
//! - an agent and no person (or the owner): the agent's own row `grants[agent][<id>]`;
//! - another person: only the owner-made row `grants[agent@person][<id>]`, never the agent's own (I2), and the person
//!   must exist and not be revoked, nor a bot of one who is;
//! - no agent and no person: the owner's own `kith serve mcp` in a terminal. The local API token that got the call here
//!   is the owner's (a guest's sandbox can't read it), and there is no grant to check for a caller that is no agent;
//! - a person with no agent, or the core not answering: refused.
//!
//! A guest's call is also held to the cloud (revoke-person R7, the model's `ConnGate`, as doors and bot asks are): the
//! tables are read only while this host is in sync with the Kith cloud, so a revoke the cloud has recorded and this
//! host has not pulled yet stops the call instead of riding the 120 s lease. Out of sync, the call waits for the pull
//! (`SYNC_WAIT`) and is refused if it doesn't land. The owner's calls never wait.

use crate::api::authority;
use crate::hub::Hub;
use crate::remote::sync_lease;
use anyhow::{Result, anyhow};
use serde_json::Value;
use std::time::Duration;

/// How long a guest's call waits for this host to catch up with the cloud before it is refused (as a bot ask does).
#[cfg(not(test))]
const SYNC_WAIT: Duration = Duration::from_secs(10);
#[cfg(test)]
const SYNC_WAIT: Duration = Duration::from_millis(300);

/// Who a call is made for, as the proxy sent it. Empty strings are "not sent".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Who {
    pub agent: String,
    pub person: String,
    /// The account profile the server started with (`<id>/<account>`), once exec says it.
    pub profile: String,
}

impl Who {
    pub fn from_body(b: &Value) -> Self {
        let get = |k: &str| b[k].as_str().map(str::trim).unwrap_or_default().to_owned();
        Self { agent: get("agent"), person: get("person"), profile: get("profile") }
    }
}

/// What a call may use: the account the grant names. No account for the owner's terminal, which holds no grant.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// The grant's profile (`<id>/<account>`), when there is a grant.
    pub profile: Option<String>,
    /// That profile's incarnation (`profile_incs`), when it has one: the host slot of the account names it.
    pub inc: Option<String>,
    /// The call is a guest's: the account is that person's own (guest-own-connectors), so it never falls back to anything
    /// of the owner's (the connector row's environment, the computer's one Composio user).
    pub guest: bool,
    /// For a guest: the id the tables know them by now, so a sign-in made under their first id is theirs through a rename.
    pub person: String,
}

impl Held {
    /// The account name (`work` of `linear/work`); None without a grant.
    pub fn account(&self) -> Option<&str> {
        let p = self.profile.as_deref()?;
        Some(p.split_once('/').map_or("host", |(_, a)| a))
    }

    /// Whether this is the account the old single sign-in slot (the connector row's own tokens) stands for.
    pub fn is_host(&self) -> bool {
        self.account().is_none_or(|a| matches!(a, "host" | "default"))
    }
}

/// An agent or person name as the tables hold it: one word, no `@`.
fn word(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn grants_of(row: &Value, id: &str) -> Vec<String> {
    match &row[id] {
        Value::String(s) if !s.is_empty() => vec![s.clone()],
        Value::Array(a) => a.iter().filter_map(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned).collect(),
        _ => vec![],
    }
}

/// Whether `person`, or the person a bot of theirs answers to (through a rename of that person), is revoked or suspended,
/// and the person's id now for an id that may be an old one: the kernel's rules (`kith-auth cut_off`, `canonical`), one
/// copy for the core, kith-auth and this check. A revoke is stored as `{"at": ..}` (or `true`), so "revoked" is any truthy
/// value, not only `true`.
pub(crate) use kith_kernel::access::{canonical, cut_off};

/// The decision over the tables. Pure: `Err` is the sentence the caller reads.
pub fn decide(view: &Value, id: &str, who: &Who) -> Result<Held, String> {
    if who.agent.is_empty() {
        return if who.person.is_empty() && who.profile.is_empty() {
            Ok(Held::default())
        } else {
            Err("this call named no agent, so Kith can't tell what it may use".to_owned())
        };
    }
    if !word(&who.agent) || (!who.person.is_empty() && !word(&who.person)) {
        return Err("this call's agent or person isn't a name Kith knows".to_owned());
    }
    // The host launches a guest under their first id, so a renamed person arrives under an id the tables no longer key.
    // Everything below (the owner test, the row key, the cut-off) reads the id they have now.
    let person = if who.person.is_empty() { String::new() } else { canonical(view, &who.person) };
    let owner_run = person.is_empty() || view["people"][person.as_str()]["owner"].as_bool() == Some(true);
    let row = if owner_run {
        who.agent.clone()
    } else {
        if view["people"][person.as_str()].is_null() {
            return Err(format!("{} isn't a person Kith knows, so {} can't use {id} for them", who.person, who.agent));
        }
        if cut_off(view, &person) {
            return Err(format!("{}'s access was removed, so {} can't use {id} for them", who.person, who.agent));
        }
        format!("{}@{person}", who.agent)
    };
    let held = grants_of(&view["grants"][row.as_str()], id);
    // A connector being removed: its grants are going, and nothing new may start on it.
    if view["closing_services"].get(id).is_some() {
        return Err(format!("{id} is being removed"));
    }
    let who_for = if owner_run { who.agent.clone() } else { format!("{} for {}", who.agent, who.person) };
    let profile = if who.profile.is_empty() {
        held.first().cloned()
    } else {
        // The server started with this account; a grant that now names another (or none) is not the one it held. A
        // session that started before the keys moved names the retired host profile; it holds what that profile became
        // (one hop), so migrating doesn't cut off running sessions.
        let started = view["retired_profiles"][who.profile.as_str()].as_str().unwrap_or(&who.profile);
        held.iter().find(|p| p.as_str() == started).cloned()
    };
    let Some(profile) = profile else {
        return Err(if held.is_empty() {
            format!("{who_for} no longer has {id}; connect it again to use it")
        } else {
            format!("{who_for} now uses another account of {id}; start the agent again to pick it up")
        });
    };
    // Whose the account is (guest-own-connectors I2/G1): a guest run holds only its own person's account, and an owner run
    // never holds one that is a guest's. A profile with no person, or "*", is the owner's or shared on purpose.
    let belongs = view["profiles"][profile.as_str()]["person"].as_str().unwrap_or_default();
    if owner_run {
        if !belongs.is_empty()
            && belongs != "*"
            && view["people"][canonical(view, belongs).as_str()]["owner"].as_bool() != Some(true)
        {
            return Err(format!(
                "the account {profile} is {belongs}'s, not the owner's, so {} can't use it for them",
                who.agent
            ));
        }
    } else if matches!(profile.strip_prefix(&format!("{id}/")), Some("host" | "default")) {
        // the connector's own slot falls back to the connector row's own tokens, which are the owner's sign-in
        return Err(format!("the account {profile} is the owner's own sign-in, so {who_for} can't use {id} with it"));
    } else if belongs.is_empty() || canonical(view, belongs) != person {
        return Err(format!("the account {profile} is not {}'s own, so {who_for} can't use {id} with it", who.person));
    }
    if view["closing_profiles"].get(profile.as_str()).is_some() {
        return Err(format!("the account {profile} is being deleted"));
    }
    let inc = view["profile_incs"][profile.as_str()].as_str().filter(|i| !i.is_empty() && *i != "0").map(str::to_owned);
    Ok(Held { profile: Some(profile), inc, guest: !owner_run, person: if owner_run { String::new() } else { person } })
}

/// Checks one call. `Err` carries a sentence for the agent to read and has been logged (connector, agent, person; never a
/// value). Asking the core is skipped for the owner's own terminal, which holds no grant to read.
pub async fn check(hub: &Hub, id: &str, who: &Who) -> Result<Held> {
    if who.agent.is_empty() && who.person.is_empty() && who.profile.is_empty() {
        return Ok(Held::default());
    }
    // In sync before the tables are read, so a guest call let through read tables that hold every revoke the cloud had.
    let synced = sync_lease::wait(hub, Duration::ZERO).await;
    let held = decide_now(id, who).await?;
    if !held.guest || synced {
        return Ok(held);
    }
    if !sync_lease::wait(hub, SYNC_WAIT).await {
        return Err(refuse(
            id,
            who,
            &format!(
                "this computer is catching up with the Kith cloud, so {id} can't be used for a guest yet; try again in a moment"
            ),
        ));
    }
    decide_now(id, who).await
}

fn refuse(id: &str, who: &Who, why: &str) -> anyhow::Error {
    tracing::warn!(connector = id, agent = %who.agent, person = %who.person, why, "a connector call was refused");
    anyhow!("{why}")
}

/// The decision over the tables as the core holds them now.
async fn decide_now(id: &str, who: &Who) -> Result<Held> {
    let view = match authority::secrets_view().await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(connector = id, agent = %who.agent, person = %who.person, error = %e, "couldn't check a connector call");
            return Err(anyhow!(
                "Kith can't check whether this agent still has {id} (the core isn't answering), so the call was refused"
            ));
        }
    };
    decide(&view, id, who).map_err(|why| refuse(id, who, &why))
}

/// What an account sign-in needs of the tables: the account exists, is not being deleted, and its incarnation. `host` and
/// `default` are the connector's own slot and need no profile.
pub async fn account(id: &str, account: &str) -> Result<Held> {
    if matches!(account, "host" | "default") {
        return Ok(Held { profile: Some(format!("{id}/{account}")), inc: None, ..Held::default() });
    }
    let view = authority::secrets_view()
        .await
        .map_err(|_| anyhow!("Kith can't look at the accounts of {id} (the core isn't answering)"))?;
    let profile = format!("{id}/{account}");
    if !view["profiles"][profile.as_str()].is_object() {
        return Err(anyhow!("{id} has no account {account} (kith connector accounts {id})"));
    }
    if view["closing_profiles"].get(profile.as_str()).is_some() || view["closing_services"].get(id).is_some() {
        return Err(anyhow!("the account {account} of {id} is being deleted"));
    }
    let inc = view["profile_incs"][profile.as_str()].as_str().filter(|i| !i.is_empty() && *i != "0").map(str::to_owned);
    Ok(Held { profile: Some(profile), inc, ..Held::default() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn view() -> Value {
        json!({
            "people": {
                "kai": {"owner": true},
                "sam": {},
                "gone": {"revoked": true},
                "samsbot": {"bot_of": "gone"},
            },
            "grants": {
                "scout": {"linear": "linear/work", "files": ["files/a", "files/b"]},
                "scout@sam": {"linear": "linear/sam"},
                "scout@gone": {"linear": "linear/host"},
                "scout@samsbot": {"linear": "linear/host"},
                "other": {},
            },
            "profiles": {"linear/work": {}, "linear/sam": {"person": "sam"}, "linear/kai": {"person": "kai"}},
            "profile_incs": {"linear/work": "ab12", "linear/sam": "0"},
            "closing_profiles": {},
            "closing_services": {},
        })
    }

    fn who(agent: &str, person: &str, profile: &str) -> Who {
        Who { agent: agent.into(), person: person.into(), profile: profile.into() }
    }

    #[test]
    fn an_agent_with_a_grant_gets_its_account_and_incarnation() {
        let held = decide(&view(), "linear", &who("scout", "", "")).unwrap();
        assert_eq!(held.profile.as_deref(), Some("linear/work"));
        assert_eq!(held.inc.as_deref(), Some("ab12"));
        assert_eq!(held.account(), Some("work"));
        assert!(!held.is_host());
        // The owner named as the person is the owner's run: the agent's own row.
        assert!(decide(&view(), "linear", &who("scout", "kai", "")).is_ok());
    }

    #[test]
    fn a_disconnected_agent_is_refused() {
        let e = decide(&view(), "linear", &who("other", "", "")).unwrap_err();
        assert!(e.contains("no longer has linear"), "{e}");
        assert!(decide(&view(), "linear", &who("nobody", "", "")).is_err());
    }

    #[test]
    fn a_person_needs_the_owner_made_row_and_not_the_agents_own() {
        assert_eq!(decide(&view(), "linear", &who("scout", "sam", "")).unwrap().profile.as_deref(), Some("linear/sam"));
        // `other` holds nothing; a guest with no agent@person row gets nothing even where the agent itself holds it.
        let mut v = view();
        v["grants"]["scout@sam"] = json!({});
        let e = decide(&v, "linear", &who("scout", "sam", "")).unwrap_err();
        assert!(e.contains("no longer has linear"), "{e}");
    }

    #[test]
    fn a_guest_holds_only_an_account_that_is_their_own() {
        let held = |v: &Value| decide(v, "linear", &who("scout", "sam", ""));
        // their own row and profile: through; the person's old id counts
        assert!(held(&view()).is_ok());
        let mut v = view();
        v["people"]["sam"] = json!({"was": ["sammy"]});
        v["profiles"]["linear/sam"]["person"] = json!("sammy");
        assert!(held(&v).is_ok());
        // a row naming the owner's, a shared, an unowned or another guest's profile: refused
        for (profile, belongs) in [
            ("linear/kai", json!("kai")),
            ("linear/work", json!("*")),
            ("linear/work", Value::Null),
            ("linear/sam", json!("pat")),
        ] {
            let mut v = view();
            v["grants"]["scout@sam"] = json!({"linear": profile});
            v["profiles"][profile]["person"] = belongs;
            let e = held(&v).unwrap_err();
            assert!(e.contains("not sam's own"), "{profile}: {e}");
        }
        // with no profile entry at all
        let mut v = view();
        v["profiles"] = json!({});
        assert!(held(&v).is_err());
    }

    #[test]
    fn a_guest_never_holds_the_connectors_own_host_or_default_slot() {
        for slot in ["linear/host", "linear/default"] {
            let mut v = view();
            v["grants"]["scout@sam"] = json!({"linear": slot});
            // even when the slot is stamped with the guest's own person
            v["profiles"][slot] = json!({"person": "sam"});
            let e = decide(&v, "linear", &who("scout", "sam", "")).unwrap_err();
            assert!(e.contains("owner's own sign-in"), "{slot}: {e}");
        }
    }

    #[test]
    fn bots_and_rooms_never_hold_the_owners_or_a_guests_account() {
        let mut v = view();
        v["people"]["kbot"] = json!({"bot_of": "kai"});
        v["people"]["sbot"] = json!({"bot_of": "sam"});
        // no row of their own: nothing, though the agent's row and their guest's row hold accounts
        for run in ["kbot", "sbot", "room-7"] {
            assert!(decide(&v, "linear", &who("scout", run, "")).is_err(), "{run}");
        }
        // a row of their own naming the owner's or their guest's profile: refused
        for run in ["kbot", "sbot"] {
            for profile in ["linear/work", "linear/kai", "linear/sam"] {
                v["grants"][format!("scout@{run}")] = json!({"linear": profile});
                let e = decide(&v, "linear", &who("scout", run, "")).unwrap_err();
                assert!(e.contains("not "), "{run} {profile}: {e}");
            }
        }
    }

    #[test]
    fn an_owner_run_never_holds_a_guests_account_but_may_hold_its_own_or_a_shared_one() {
        let mut v = view();
        v["grants"]["scout"]["linear"] = json!("linear/sam");
        let e = decide(&v, "linear", &who("scout", "", "")).unwrap_err();
        assert!(e.contains("not the owner's"), "{e}");
        assert!(decide(&v, "linear", &who("scout", "kai", "")).is_err());
        for belongs in [json!("kai"), json!("*"), Value::Null] {
            v["profiles"]["linear/sam"]["person"] = belongs;
            assert!(decide(&v, "linear", &who("scout", "", "")).is_ok());
        }
    }

    #[test]
    fn a_revoked_person_or_their_bot_is_refused_and_an_unknown_one_too() {
        let e = decide(&view(), "linear", &who("scout", "gone", "")).unwrap_err();
        assert!(e.contains("access was removed"), "{e}");
        assert!(decide(&view(), "linear", &who("scout", "samsbot", "")).unwrap_err().contains("access was removed"));
        assert!(decide(&view(), "linear", &who("scout", "stranger", "")).unwrap_err().contains("isn't a person"));
    }

    #[test]
    fn a_person_revoked_or_suspended_as_the_core_stores_it_and_a_bot_of_a_renamed_one_are_refused() {
        // The core's view writes a revoke or a suspend with its time as `{"at": <when>}` (`true` only when it has none).
        let mut v = view();
        v["people"]["sam"]["revoked"] = json!({"at": 1_765_000_000});
        let e = decide(&v, "linear", &who("scout", "sam", "linear/sam")).unwrap_err();
        assert!(e.contains("access was removed"), "{e}");
        // A bot whose bot_of still names its person's first id: the person was renamed, then revoked.
        let mut v = view();
        v["people"]["gina"] = json!({"was": ["gin"], "revoked": {"at": 1_765_000_000}});
        v["people"]["ginbot"] = json!({"bot_of": "gin"});
        v["profiles"]["linear/ginbot"] = json!({"person": "ginbot"});
        v["grants"]["scout@ginbot"] = json!({"linear": "linear/ginbot"});
        let e = decide(&v, "linear", &who("scout", "ginbot", "")).unwrap_err();
        assert!(e.contains("access was removed"), "{e}");
        // And the same bot while its renamed person is live holds its own account.
        v["people"]["gina"].as_object_mut().unwrap().remove("revoked");
        assert_eq!(
            decide(&v, "linear", &who("scout", "ginbot", "")).unwrap().profile.as_deref(),
            Some("linear/ginbot")
        );
    }

    #[test]
    fn a_server_that_started_on_another_account_is_refused() {
        assert!(decide(&view(), "linear", &who("scout", "", "linear/work")).is_ok());
        let e = decide(&view(), "linear", &who("scout", "", "linear/home")).unwrap_err();
        assert!(e.contains("another account"), "{e}");
    }

    #[test]
    fn a_session_that_started_on_the_retired_host_profile_holds_what_it_became() {
        let mut v = view();
        v["retired_profiles"] = json!({"linear/host": "linear/work"});
        let held = decide(&v, "linear", &who("scout", "", "linear/host")).unwrap();
        assert_eq!(held.profile.as_deref(), Some("linear/work"));
        // Only that one account: a retired name whose target the agent doesn't hold is still refused.
        v["retired_profiles"] = json!({"linear/host": "linear/other"});
        assert!(decide(&v, "linear", &who("scout", "", "linear/host")).is_err());
        // And not a hop of hops.
        v["retired_profiles"] = json!({"linear/host": "linear/x", "linear/x": "linear/work"});
        assert!(decide(&v, "linear", &who("scout", "", "linear/host")).is_err());
    }

    #[test]
    fn closing_marks_refuse() {
        let mut v = view();
        v["closing_profiles"] = json!({"linear/work": 1});
        assert!(decide(&v, "linear", &who("scout", "", "")).unwrap_err().contains("being deleted"));
        let mut v = view();
        v["closing_services"] = json!({"linear": 1});
        assert!(decide(&v, "linear", &who("scout", "", "")).unwrap_err().contains("being removed"));
    }

    #[test]
    fn no_identity_is_the_owners_terminal_only_when_nothing_at_all_was_sent() {
        assert_eq!(decide(&view(), "linear", &Who::default()).unwrap(), Held::default());
        assert!(decide(&view(), "linear", &who("", "sam", "")).is_err());
        assert!(decide(&view(), "linear", &who("", "", "linear/work")).is_err());
        assert!(decide(&view(), "linear", &who("a@b", "", "")).is_err());
    }

    #[test]
    fn a_guest_renamed_since_the_host_launched_them_is_still_held_under_their_current_id() {
        // The host launches a guest under their first id (`sammy`); the core now knows them as `sam`, the grant row and the
        // profile's person were moved with the rename.
        let mut v = view();
        v["people"]["sam"] = json!({"was": ["sammy"]});
        let held = decide(&v, "linear", &who("scout", "sammy", "")).unwrap();
        assert_eq!(held.profile.as_deref(), Some("linear/sam"));
        assert!(held.guest, "a guest's call says so");
        assert!(!decide(&view(), "linear", &who("scout", "", "")).unwrap().guest, "an owner's does not");
        // the cut-off follows the person, not the id
        v["people"]["sam"]["revoked"] = json!(true);
        assert!(decide(&v, "linear", &who("scout", "sammy", "")).unwrap_err().contains("access was removed"));
        // a former id of the owner is the owner's run
        let mut v = view();
        v["people"]["kai"] = json!({"owner": true, "was": ["kay"]});
        assert!(!decide(&v, "linear", &who("scout", "kay", "")).unwrap().guest);
    }

    #[test]
    fn a_guest_account_being_closed_is_refused_and_an_owner_run_never_holds_it() {
        let mut v = view();
        v["closing_profiles"] = json!({"linear/sam": "ab12"});
        assert!(decide(&v, "linear", &who("scout", "sam", "")).unwrap_err().contains("being deleted"));
    }

    #[test]
    fn the_old_single_slot_is_the_host_account() {
        let held = Held { profile: Some("linear/host".into()), ..Held::default() };
        assert!(held.is_host());
        assert!(Held::default().is_host());
    }
}
