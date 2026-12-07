//! `resolve --room`: the answer for a person who sits in a group room whose agent they may not have.
//!
//! A room with people runs its agent's turns on the meet of every seated person's answer (`launch/room.rs`). A seated person who
//! is not on the agent used to refuse the whole launch. This answers them as the minimum a room can hold, and says what is true
//! of them, so the launch decides with the facts of its own turn (who started it, and the agent's setting) and never from a
//! person's id:
//!
//! - on the agent (a row, the `*` row or the owner): the answer `resolve` gives, untouched.
//! - not on the agent, but the owner gave them the agent in THIS room (`room_grants`, kept by `authority::rooms`): `allowed`,
//!   and the answer is the reader's: default mode, nothing read or written beyond the box (the room's own folder is the box's),
//!   no helpers, jobs, doors, domains or env, untrusted. The grant gives a person a turn in the room, never a row. Her spending
//!   is held to the monthly limit given with the grant, and to nothing at all when it has none.
//! - not on the agent and no grant: not allowed (the refusal `resolve` gave, which is the answer for her own turn), with the
//!   same reader answer under `room.reader` for the launch to narrow an owner's turn by, when the agent's setting says drop.
//! - revoked, held, a bot, a built-in agent, no such person: `resolve`'s refusal, untouched, before any row (a suspension is
//!   one fact on the person: the grant is never looked at, and an undo brings it back as it was).

// The same glob the rules use for the module's helpers.
#[allow(clippy::wildcard_imports)]
use super::*;
use serde_json::json;

/// The reader's answer: what a person with only a place in the room may be answered with.
fn reader() -> Map<String, Value> {
    let Value::Object(m) = json!({
        "preset": "guest", "mode": "default", "deny": [], "model": "", "env": {}, "helpers": [], "budget": "",
        "budget_agent": null, "trusted": false, "access": {"read": [], "write": [], "domains": []},
        "doors": [], "jobs": [],
    }) else {
        unreachable!("a literal object")
    };
    m
}

impl Rules<'_> {
    /// `resolve` for `person` of `agent` in `room`, as the module's rules say.
    pub fn resolve_room(
        &self,
        agent: &str,
        person: &str,
        room: &str,
        via: Option<&str>,
        once: bool,
    ) -> R<Map<String, Value>> {
        let person = canonical(self.auth, person);
        let mut res = self.resolve(agent, &person, via, once)?;
        let refused = res.get("allowed") == Some(&Value::Bool(false));
        let owner = res.get("owner") == Some(&Value::Bool(true));
        let me = get(get(self.auth, "people"), &person);
        // Only a person with nothing against them but the agent itself: not revoked, not a bot, and an agent that is not the
        // owner's alone. Anything else keeps its refusal.
        let candidate = refused
            && !owner
            && has(get(self.auth, "people"), &person)
            && !truthy(get(me, "revoked"))
            && !truthy(get(me, "bot_of"))
            && !self.c.is_builtin(agent);
        if !candidate {
            return Ok(res);
        }
        let grant = get(
            get(get(get(self.auth, "room_grants"), agent), room),
            &first_id(self.auth, &person),
        );
        let granted = grant.is_object();
        let drops = get(get(self.auth, "agent_groups"), agent).as_str() == Some("drop");
        let mut room_says = Map::new();
        room_says.insert("granted".to_owned(), granted.into());
        room_says.insert("drop".to_owned(), drops.into());
        room_says.insert("reader".to_owned(), Value::Object(reader()));
        if granted {
            // The reader's own answer, as `resolve` shapes one: the person's name and `was` stay.
            res.insert("allowed".to_owned(), true.into());
            res.insert("why".to_owned(), "member in this room".into());
            res.extend(reader());
            // Her turns spend the owner's account: the monthly limit the owner gave with the grant holds for her, and with
            // none she may not spend at all ("0" stops the launch). (A `*` row would make her a member, not a grant's case.)
            let given = get(grant, "budget");
            let budget = if truthy(given) {
                given.clone()
            } else {
                Value::from("0")
            };
            res.insert("budget".to_owned(), budget);
            res.insert("budget_agent".to_owned(), agent.into());
            res.insert(
                "was".to_owned(),
                get_or(me, "was", Value::Array(Vec::new())),
            );
            // The person's one monthly limit over all their agents holds in the room as it does outside it.
            if let Some((cap, ids)) = person_cap(self.auth, &person) {
                res.insert("person_budget".to_owned(), cap);
                res.insert("person_was".to_owned(), Value::Array(ids));
            }
        }
        res.insert("room".to_owned(), Value::Object(room_says));
        Ok(res)
    }
}
