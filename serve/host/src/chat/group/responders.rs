//! Who answers a room turn: the members a message @-mentions, or everyone.

use super::{handles, mentions};
use crate::store::{BotConfig, Entry};

/// Who answers: the members @-mentioned since the user's last message, or everyone
/// when nobody (or `@all` / `@everyone`) is.
///
/// In a room with people (`with_people`) only a member somebody @-mentions answers, never everyone: no mention starts
/// nothing, and `@all` is not a mention (rule 6; the author is not asked to pay for a whole room).
pub(crate) fn responders<'a>(members: &'a [BotConfig], messages: &[Entry], with_people: bool) -> Vec<&'a BotConfig> {
    responders_in(members, messages, with_people, None)
}

/// [`responders`] in a thread that may be a team goal's (`goal_lead`: the kith agent leading its open goal). There a message
/// that @-mentions nobody goes to the lead only, not to everyone; an @-mention still reaches that member, and `@all` still
/// means everyone (team agents T2).
pub(crate) fn responders_in<'a>(
    members: &'a [BotConfig],
    messages: &[Entry],
    with_people: bool,
    goal_lead: Option<&str>,
) -> Vec<&'a BotConfig> {
    let texts: Vec<&str> = messages.iter().filter_map(|e| e.data["text"].as_str()).collect();
    let named: Vec<&BotConfig> =
        members.iter().filter(|m| texts.iter().any(|t| handles(&m.name).iter().any(|h| mentions(t, h)))).collect();
    if with_people {
        return named;
    }
    let everyone = texts.iter().any(|t| mentions(t, "all") || mentions(t, "everyone"));
    if everyone {
        return members.iter().collect();
    }
    if named.is_empty() {
        return match goal_lead {
            Some(lead) => members.iter().filter(|m| m.hq_agent.as_deref() == Some(lead)).collect(),
            None => members.iter().collect(),
        };
    }
    named
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn member(name: &str, agent: &str) -> BotConfig {
        serde_json::from_value(json!({"id": name, "name": name, "backend": "claude", "cwd": "/tmp", "hqAgent": agent}))
            .unwrap()
    }

    fn said(text: &str) -> Entry {
        Entry {
            id: "e".into(),
            seq: 1,
            bot_id: "room".into(),
            rev: 1,
            kind: "user".into(),
            turn: 1,
            data: json!({"text": text}),
            created_at: 0,
            updated_at: 0,
            thread_id: None,
            topic_id: None,
            aside: false,
        }
    }

    fn names(v: Vec<&BotConfig>) -> Vec<String> {
        v.into_iter().map(|m| m.name.clone()).collect()
    }

    #[test]
    fn in_a_goal_thread_a_line_with_no_mention_goes_to_the_lead_only() {
        let room = [member("Pm", "pm"), member("Coder", "coder"), member("Designer", "designer")];
        let go = |t: &str, lead: Option<&str>| names(responders_in(&room, &[said(t)], false, lead));
        assert_eq!(go("how is it going", Some("pm")), ["Pm"]);
        assert_eq!(go("how is it going", None), ["Pm", "Coder", "Designer"], "outside a goal: as today");
        assert_eq!(go("@coder is it done", Some("pm")), ["Coder"], "a mention still reaches that member");
        assert_eq!(go("@all status", Some("pm")), ["Pm", "Coder", "Designer"], "@all is everyone");
        assert!(go("hi", Some("gone")).is_empty(), "a lead who left the room answers nothing");
    }
}
