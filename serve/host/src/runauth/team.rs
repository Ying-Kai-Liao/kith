//! The lead's team verbs on the run socket (designs/2026-12-08-team-agents T3, T8): `teamGoal`, `teamHand`, `teamMore`,
//! `teamDrop`, `teamDone`, `teamAskKai`, `teamShow`, `teamTrack`. Owner token only, and only one that carries `identity.team` (a lead's turn:
//! see `team::scope`); whether the caller is the goal's lead is the host's check (`team::verbs`). The goal, room and lead come
//! from the token, never from the request: whatever a request names besides the fields below is not read.
//!
//! Request lines: `{"token", "method": "teamGoal", "title", "project"?}`, `teamHand {"member", "title", "brief"}`, `teamMore
//! {"item", "text"}`, `teamDrop {"item"}`, `teamTrack {"item", "pr"}`, `teamDone {"outcome"}`, `teamAskKai {"question"}`, `teamShow {}`. Answers are
//! `{"ok": true, "goal"|"item"...}` or `{"ok": false, "error", "message"}`.

use super::{MAX_ARG_LEN, Response, RunIdentity, TokenScope};
use crate::team::verbs::Verb;
use serde_json::Value;

/// Longer than the other methods' limit: a brief is a page of text.
const TEXT_MAX: usize = 16 * 1024;

pub fn is_team_method(method: &str) -> bool {
    matches!(
        method,
        "teamGoal" | "teamHand" | "teamMore" | "teamDrop" | "teamTrack" | "teamDone" | "teamAskKai" | "teamShow"
    )
}

/// Checks a team request line. No token that is not a lead's gets further: the refusal reads as any other "not authorized".
pub fn parse(method: &str, req: &Value, identity: &RunIdentity) -> Result<Verb, Response> {
    if identity.scope != TokenScope::OwnerAsk || identity.team.is_none() {
        return Err(Response::refused("not authorized"));
    }
    let bad = || Response::refused("bad request");
    let text = |k: &str, max: usize| -> Result<String, Response> {
        match &req[k] {
            Value::String(s) if s.len() <= max => Ok(s.clone()),
            _ => Err(bad()),
        }
    };
    let optional = |k: &str| -> Result<Option<String>, Response> {
        match &req[k] {
            Value::Null => Ok(None),
            Value::String(s) if s.len() <= MAX_ARG_LEN => Ok(Some(s.clone())),
            _ => Err(bad()),
        }
    };
    Ok(match method {
        "teamGoal" => Verb::Goal { title: text("title", MAX_ARG_LEN)?, project: optional("project")? },
        "teamHand" => Verb::Hand {
            member: text("member", MAX_ARG_LEN)?,
            title: text("title", MAX_ARG_LEN)?,
            brief: text("brief", TEXT_MAX)?,
        },
        "teamMore" => Verb::More { item: text("item", MAX_ARG_LEN)?, text: text("text", TEXT_MAX)? },
        "teamDrop" => Verb::Drop { item: text("item", MAX_ARG_LEN)? },
        "teamTrack" => Verb::Track { item: text("item", MAX_ARG_LEN)?, pr: text("pr", MAX_ARG_LEN)? },
        "teamDone" => Verb::Done { outcome: text("outcome", TEXT_MAX)? },
        "teamAskKai" => Verb::AskKai { question: text("question", TEXT_MAX)? },
        "teamShow" => Verb::Show,
        _ => return Err(Response::refused("unknown method")),
    })
}

/// Answers one verb for the run `identity` stands for.
pub async fn answer(hub: &std::sync::Arc<crate::hub::Hub>, identity: &RunIdentity, verb: Verb) -> Value {
    crate::team::verbs::answer(hub, std::sync::Arc::new(crate::team::asks::KernelAsks), identity, verb).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runauth::{PeerInfo, RunGrant, TokenTable, ask_identity};
    use crate::team::TeamScope;
    use serde_json::json;
    use std::sync::Arc;

    fn scope() -> TeamScope {
        TeamScope { goal: Some("g1".into()), room: "room".into(), thread: Some("t1".into()), trigger: None }
    }

    #[test]
    fn only_an_owner_token_that_carries_a_team_scope_gets_a_verb() {
        let owner = ask_identity("pm", "s", None);
        for m in ["teamGoal", "teamHand", "teamMore", "teamDrop", "teamDone", "teamAskKai", "teamShow", "teamTrack"] {
            assert!(is_team_method(m));
            let r = parse(m, &json!({}), &owner);
            assert_eq!(r, Err(Response::refused("not authorized")), "{m} with no team scope");
        }
        let lead = RunIdentity { team: Some(scope()), ..owner.clone() };
        assert_eq!(parse("teamShow", &json!({}), &lead), Ok(Verb::Show));
        let guest = RunIdentity { scope: TokenScope::Guest, ..lead.clone() };
        assert_eq!(parse("teamShow", &json!({}), &guest), Err(Response::refused("not authorized")));
        assert_eq!(
            parse("teamHand", &json!({"member": "coder", "title": "t"}), &lead),
            Err(Response::refused("bad request"))
        );
        let hand = json!({"member": "coder", "title": "Login", "brief": "fix it", "goal": "other", "agent": "x"});
        assert_eq!(
            parse("teamHand", &hand, &lead),
            Ok(Verb::Hand { member: "coder".into(), title: "Login".into(), brief: "fix it".into() }),
            "a goal or agent in the request is not read"
        );
    }

    #[test]
    fn a_turn_sets_the_scope_of_the_leads_token_and_a_guest_token_never_takes_one() {
        let table = Arc::new(TokenTable::with_ancestry(|a, b| a == b));
        let grant = RunGrant::issue(&table, ask_identity("pm", "s", None)).unwrap();
        grant.bind_local(7);
        let peer = PeerInfo { pid: Some(7) };
        let seen = || table.resolve(&grant.token, peer).unwrap().team;
        assert_eq!(seen(), None, "a plain owner token carries none");
        grant.set_team(Some(scope()));
        assert_eq!(seen(), Some(scope()));
        grant.set_team(None);
        assert_eq!(seen(), None);

        let guest = RunIdentity { scope: TokenScope::Guest, ..ask_identity("pm", "s", None) };
        let other = RunGrant::issue(&table, guest).unwrap();
        other.bind_local(8);
        other.set_team(Some(scope()));
        assert_eq!(table.resolve(&other.token, PeerInfo { pid: Some(8) }).unwrap().team, None);
    }
}
