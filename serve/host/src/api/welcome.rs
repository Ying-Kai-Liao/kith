//! What an invited person is told when they land in an agent's chat or a room (guest onboarding): who shared what with
//! them, at which level (from their own grant, not the agent's default), and up to two starter questions to tap. It
//! rides on the data they already ask for (`startChat`'s bot, `myRooms`' room) as `welcome`, is built fresh on every
//! call from the authority and the agent's package, and is never stored: an agent taken from them drops out at the next
//! call. The owner's own payloads never carry it. Starters are the owner's words in the agent's package
//! (`starters:` in agent.md); no member method writes them.

use super::roles;
use crate::hub::Hub;
use serde_json::{Value, json};
use std::path::Path;

/// The most starters one agent keeps, and the longest one, in characters.
pub const MAX_STARTERS: usize = 3;
pub const MAX_STARTER_LEN: usize = 60;
/// How many starters a room shows (the first across its agents).
const ROOM_STARTERS: usize = 2;
/// The longest one-line description a welcome row carries, in characters.
pub(crate) const MAX_LINE: usize = 140;

/// What a person has of an agent: the member preset works for them, anything else (the guest preset) they can ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Ask,
    Work,
}

impl Level {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Work => "work",
        }
    }
}

/// One agent as the person is told of it.
#[derive(Clone, Debug)]
pub struct AgentView {
    pub id: String,
    pub name: String,
    pub level: Level,
    pub line: String,
    /// The agent's own starters, all of them (at most [`MAX_STARTERS`]); [`shown`] picks what this person gets.
    pub starters: Vec<String>,
}

/// The `starters:` list of an agent.md, in order: a `starters:` line followed by `- text` lines (quotes around the text
/// are dropped). At most [`MAX_STARTERS`] are kept, each at most [`MAX_STARTER_LEN`] characters; the rest are dropped,
/// and the second value says how many (the caller warns, since this is the owner's file and not the reader's error).
pub fn parse_starters(agent_md: &str) -> (Vec<String>, usize) {
    // Only the frontmatter when there is one: a `starters:` in the prose below it is not the list.
    let text = match agent_md.strip_prefix("---") {
        Some(rest) => rest.split("\n---").next().unwrap_or(rest),
        None => agent_md,
    };
    let mut lines = text.lines().skip_while(|l| l.trim_end() != "starters:");
    lines.next();
    let (mut kept, mut dropped) = (vec![], 0);
    for line in lines {
        let Some(item) = line.trim_start().strip_prefix("- ") else {
            if line.trim().is_empty() {
                continue;
            }
            break;
        };
        let item = item.trim().trim_matches(|c| c == '"' || c == '\'').trim();
        if item.is_empty() || item.chars().any(char::is_control) {
            continue;
        }
        if kept.len() >= MAX_STARTERS || item.chars().count() > MAX_STARTER_LEN {
            dropped += 1;
        } else {
            kept.push(item.to_owned());
        }
    }
    (kept, dropped)
}

/// A starter that asks something: the only kind an agent they can only ask shows.
pub fn is_question(starter: &str) -> bool {
    starter.ends_with('?') || starter.ends_with('\u{ff1f}')
}

/// The starters this level shows of `all`: a Can ask agent shows only questions.
pub fn shown(level: Level, all: &[String]) -> Vec<String> {
    all.iter().filter(|s| level == Level::Work || is_question(s)).cloned().collect()
}

/// A welcome for one agent chat: the owner, the agent as a row, its starters for this level.
pub fn for_chat(owner: Option<&str>, a: &AgentView) -> Value {
    finish(owner, &[item("agent", &a.id, &a.name, a.level, &a.line)], &shown(a.level, &a.starters))
}

/// A welcome for a room: the room as the first row (its level is the best of the agents they can use), then each such
/// agent; starters are the first two across the agents, in room order. No agent they can use means no welcome.
pub fn for_room(owner: Option<&str>, room: (&str, &str), agents: &[AgentView]) -> Option<Value> {
    let best = if agents.iter().any(|a| a.level == Level::Work) { Level::Work } else { Level::Ask };
    let names: Vec<&str> = agents.iter().map(|a| a.name.as_str()).collect();
    let mut items = vec![item("group", room.0, room.1, best, &names.join(", "))];
    items.extend(agents.iter().map(|a| item("agent", &a.id, &a.name, a.level, &a.line)));
    let starters: Vec<String> = agents.iter().flat_map(|a| shown(a.level, &a.starters)).take(ROOM_STARTERS).collect();
    (!agents.is_empty()).then(|| finish(owner, &items, &starters))
}

fn item(kind: &str, id: &str, name: &str, level: Level, line: &str) -> Value {
    json!({"kind": kind, "id": id, "name": name, "level": level.as_str(), "line": line})
}

fn finish(owner: Option<&str>, items: &[Value], starters: &[String]) -> Value {
    let mut out = json!({"items": items, "starters": starters});
    if let Some(owner) = owner {
        out["ownerName"] = owner.into();
    }
    out
}

/// The first non-empty line of a description, in at most [`MAX_LINE`] characters: a longer one is cut after a whole word,
/// with an ellipsis (inside the word only when the first word alone is too long).
pub(crate) fn one_line(description: &str) -> String {
    let line = description.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    // Where the ellipsis would go: the last of the MAX_LINE characters.
    let Some((end, next)) = line.char_indices().nth(MAX_LINE - 1) else { return line.to_owned() };
    if line[end..].chars().nth(1).is_none() {
        return line.to_owned();
    }
    let head = &line[..end];
    // A head that stops right before a space already ends a word.
    let words = if next.is_whitespace() { head } else { head.rfind(char::is_whitespace).map_or("", |i| &head[..i]) };
    let words = words.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '，' | '、'));
    format!("{}…", if words.is_empty() { head } else { words })
}

/// An agent's starters from its folder: the package is `role/` when it has an agent.md, else the folder itself.
async fn starters_in(home: &str) -> Vec<String> {
    let home = Path::new(home);
    let pkg = if home.join("role/agent.md").is_file() { home.join("role") } else { home.to_path_buf() };
    let Ok(text) = tokio::fs::read_to_string(pkg.join("agent.md")).await else { return vec![] };
    let (kept, dropped) = parse_starters(&text);
    if dropped > 0 {
        tracing::warn!(agent = %home.display(), dropped, "agent.md starters over the limit were left out");
    }
    kept
}

/// `agent` as `person` is told of it, from their own grant; None when they hold none (it is not theirs to know) or the
/// owner has no live bot of it here.
async fn view(hub: &Hub, person: &str, agent: &str) -> Option<AgentView> {
    let grant = roles::resolve(person, agent).await.filter(|v| v["allowed"].as_bool() == Some(true))?;
    let level = if grant["preset"].as_str() == Some("member") { Level::Work } else { Level::Ask };
    let row = hub.store.bots().ok()?.into_iter().find(|r| {
        r.is_hq_live()
            && r.config.person.is_none()
            && !r.config.is_group()
            && r.config.hq_agent.as_deref() == Some(agent)
    })?;
    let c = row.config;
    Some(AgentView {
        id: agent.to_owned(),
        name: c.name,
        level,
        line: one_line(&c.description),
        starters: starters_in(&c.cwd).await,
    })
}

/// Adds `welcome` to the bot of `person`'s own chat with `agent` (the `{bot}` of a `startChat` answer).
pub async fn attach_chat(hub: &Hub, person: &str, agent: &str, answer: &mut Value) {
    let Some(a) = view(hub, person, agent).await else { return };
    let owner = hub.owner_name(agent).await;
    if let Some(bot) = answer["bot"].as_object_mut() {
        bot.insert("welcome".into(), for_chat(owner.as_deref(), &a));
    }
}

/// Adds `welcome` to the room `room` (a `myRooms` row) of `person`: the agents of `agent_ids` they can use now.
pub async fn attach_room(hub: &Hub, person: &str, owner: Option<&str>, agent_ids: &[String], room: &mut Value) {
    let mut agents: Vec<AgentView> = vec![];
    for id in agent_ids {
        if agents.iter().any(|a| &a.id == id) {
            continue;
        }
        agents.extend(view(hub, person, id).await);
    }
    let name = room["name"].as_str().unwrap_or_default().to_owned();
    let id = room["id"].as_str().unwrap_or_default().to_owned();
    if let Some(w) = for_room(owner, (&id, &name), &agents) {
        room["welcome"] = w;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(l: &[&str]) -> Vec<String> {
        l.iter().map(|x| (*x).to_owned()).collect()
    }

    fn agent(id: &str, level: Level, starters: &[&str]) -> AgentView {
        AgentView { id: id.into(), name: id.to_uppercase(), level, line: format!("{id} line"), starters: s(starters) }
    }

    #[test]
    fn starters_come_from_the_frontmatter_list_in_order() {
        let md = "---\nname: video\ndescription: Makes videos\nstarters:\n  - Make a 30s teaser\n  - \"What can you do?\"\n---\nstarters:\n- from the prose\n";
        assert_eq!(parse_starters(md), (s(&["Make a 30s teaser", "What can you do?"]), 0));
        assert_eq!(parse_starters("description: x\n"), (vec![], 0));
    }

    #[test]
    fn extra_and_long_starters_are_dropped_and_counted_not_refused() {
        let long = "x".repeat(MAX_STARTER_LEN + 1);
        let ok = "y".repeat(MAX_STARTER_LEN);
        let md = format!("starters:\n- {long}\n- {ok}\n- a\n- b\n- c\n- d\n");
        let (kept, dropped) = parse_starters(&md);
        assert_eq!(kept, s(&[&ok, "a", "b"]));
        assert_eq!(dropped, 3, "the long one and the two past three");
    }

    #[test]
    fn a_list_ends_at_the_next_key() {
        assert_eq!(parse_starters("starters:\n- one\nharness: claude\n- not mine\n").0, s(&["one"]));
    }

    #[test]
    fn a_can_ask_agent_shows_only_questions_and_a_work_agent_all() {
        let all = s(&["Plan my week", "What do you do?"]);
        assert_eq!(shown(Level::Ask, &all), s(&["What do you do?"]));
        assert_eq!(shown(Level::Work, &all), all);
        assert_eq!(shown(Level::Ask, &s(&["Plan my week"])), Vec::<String>::new());
    }

    #[test]
    fn a_chat_welcome_takes_the_level_of_the_grant_and_no_starters_is_none() {
        let w = for_chat(Some("Kai"), &agent("video", Level::Ask, &["Make a teaser", "Can you cut a reel?"]));
        assert_eq!(w["ownerName"], "Kai");
        assert_eq!(
            w["items"][0],
            json!({"kind": "agent", "id": "video", "name": "VIDEO", "level": "ask", "line": "video line"})
        );
        assert_eq!(w["starters"], json!(["Can you cut a reel?"]));
        let none = for_chat(None, &agent("video", Level::Work, &[]));
        assert_eq!(none["starters"], json!([]));
        assert!(none.get("ownerName").is_none());
    }

    #[test]
    fn a_room_welcome_lists_its_agents_and_takes_the_first_two_starters() {
        let agents = [
            agent("a", Level::Work, &["a1", "a2"]),
            agent("b", Level::Ask, &["b statement", "b?"]),
            agent("c", Level::Work, &["c1"]),
        ];
        let w = for_room(Some("Kai"), ("room-1", "Weekend"), &agents).unwrap();
        assert_eq!(
            w["items"][0],
            json!({"kind": "group", "id": "room-1", "name": "Weekend", "level": "work", "line": "A, B, C"})
        );
        assert_eq!(w["items"].as_array().unwrap().len(), 4);
        assert_eq!(w["items"][2]["level"], "ask");
        assert_eq!(w["starters"], json!(["a1", "a2"]));
        let ask_only = for_room(None, ("r", "R"), &agents[1..2]).unwrap();
        assert_eq!(ask_only["items"][0]["level"], "ask");
        assert_eq!(ask_only["starters"], json!(["b?"]));
        assert!(for_room(None, ("r", "R"), &[]).is_none(), "no agent they can use, no welcome");
    }

    #[test]
    fn a_description_is_one_short_line() {
        assert_eq!(one_line("\n  Keeps the house\nmore"), "Keeps the house");
        assert_eq!(one_line("").len(), 0);
        assert_eq!(one_line(&"z".repeat(500)), format!("{}…", "z".repeat(MAX_LINE - 1)));
    }

    #[test]
    fn a_long_description_is_cut_after_a_word_with_an_ellipsis() {
        let fits = "é".repeat(MAX_LINE);
        assert_eq!(one_line(&fits), fits, "exactly the limit is unchanged");
        let words = "new papers, ".repeat(30);
        let cut = one_line(&words);
        assert!(cut.chars().count() <= MAX_LINE);
        // The limit falls inside "papers", so the twelfth "new" is the last whole word.
        assert_eq!(cut, format!("{}new…", "new papers, ".repeat(11)));
        // The cut falls in the middle of the last word, and right after it.
        let base = "a".repeat(MAX_LINE - 8);
        assert_eq!(one_line(&format!("{base} listed daily")), format!("{base} listed…"));
        assert_eq!(one_line(&format!("{base}, listening")), format!("{base}…"));
        let whole = format!("{} end", "b".repeat(MAX_LINE - 5));
        assert_eq!(one_line(&format!("{whole} more")), format!("{whole}…"));
    }
}
