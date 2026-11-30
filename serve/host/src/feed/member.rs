//! What an invited person is shown of the Feed (multi-agent-people, "Jasmine's side"): the owner's posts, cut to the
//! ones that are hers to read. The owner's builders are not forked: this reads the same `posts_page` and pages by the
//! same `updatedAt` cursor, and only decides per post whether she may see it, before the page is cut, so a page is
//! never short because of what was filtered.
//!
//! A post is hers when it points at
//! - a group room she holds a live seat in (an open stay and every agent of the room granted now), and the message it
//!   points at is one she is shown (`room_post::seen_by`: a message of that room, stamped at or after her stay; a post
//!   with no such message, or an unstamped one, is never shown; an agent's tool post names none, so none shows), or
//! - a chat of her own whose agent is still granted to her (today no post can name one: `put_post` refuses an invitee's
//!   chat; the rule is here so it stays right if that changes).
//!
//! Nothing else: not the owner's other chats, not other people's, and never a hidden post. What leaves is a card's face
//! (agent, kind, title, line, when, where): no files or pages, no run lists, no likes, no hidden flag. Only the folds
//! whose face is one fact's are shown (`may_read`).

use crate::chat::room_people::live_seat_held;
use crate::chat::room_post::seen_by;
use crate::hub::Hub;
use crate::remote::core_revokes::Held;
use crate::store::Post;
use anyhow::Result;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// Rows read from the store per round, and how many rounds one call makes: a person with nothing to see does not make
/// the host read a month of the owner's posts in one call (the page then ends with a cursor to go on from).
const SCAN: i64 = 100;
const ROUNDS: usize = 20;

/// What she may read from, worked out once per call.
struct Reach {
    /// The rooms she is seated in now, with the gen of her stay.
    rooms: HashMap<String, i64>,
    /// Her own chats whose agent is still granted to her.
    chats: HashSet<String>,
}

impl Reach {
    async fn of(hub: &Hub, person: &str, held: &Held) -> Self {
        let mut rooms = HashMap::new();
        let mut chats = HashSet::new();
        let mut granted: HashMap<String, bool> = HashMap::new();
        for row in hub.store.bots().unwrap_or_default().into_iter().filter(|r| !r.deleted) {
            if row.config.is_group() {
                if let Some(seat) = live_seat_held(&hub.store, person, held, &row.config.id).await {
                    rooms.insert(row.config.id, seat.joined);
                }
            } else if let (Some(owner), Some(agent)) = (&row.config.person, &row.config.hq_agent)
                && held.ids.contains(owner)
            {
                let agent = agent.as_str();
                if !granted.contains_key(agent) {
                    granted.insert(agent.to_owned(), crate::api::roles::may_use(person, agent).await);
                }
                if granted[agent] {
                    chats.insert(row.config.id);
                }
            }
        }
        Self { rooms, chats }
    }

    fn may_read(&self, hub: &Hub, post: &Post) -> bool {
        // One fact to a row, whose face is that fact's: a tool post, a page, a routine's newest run (its run list and
        // streak, which reach back before any stay, are not sent). A merges card folds every chat's PRs of the day
        // into one row under the first fact's source, so it is never hers; nor is a row the fold doesn't name.
        if !matches!(post.fold_key.split(':').next(), Some("tool" | "page" | "routine")) {
            return false;
        }
        if let Some(seat) = self.rooms.get(&post.source_chat) {
            // The message it points at is one of that room, of a kind she is shown, from her stay on.
            let Some(entry) = post.source_entry.as_deref().and_then(|id| hub.store.entry(id)) else { return false };
            return entry.bot_id == post.source_chat && seen_by(*seat, &entry.kind, hub.store.origin_gen(&entry.id));
        }
        self.chats.contains(&post.source_chat)
    }
}

/// A post as she is shown it.
fn face(p: &Post) -> Value {
    let mut source = json!({"chat": p.source_chat});
    if let Some(e) = &p.source_entry {
        source["entry"] = e.clone().into();
    }
    json!({
        "id": p.id, "rev": p.rev, "agent": p.agent, "kind": p.kind, "title": p.title, "line": p.line,
        "factAt": p.fact_at, "updatedAt": p.updated_at, "source": source,
    })
}

/// One page of the posts `person` may read, newest `updatedAt` first, older than `before`, at most `limit`, and the
/// cursor for the page after it (`None` on the last page). `held` are her ids: when they can't be read no post is
/// shown on a guess (the caller refuses).
pub async fn page(
    hub: &Hub,
    person: &str,
    held: &Held,
    before: Option<i64>,
    limit: i64,
) -> Result<(Vec<Value>, Option<i64>)> {
    let reach = Reach::of(hub, person, held).await;
    let want = usize::try_from(limit).unwrap_or(0);
    let mut out: Vec<Post> = vec![];
    let mut cursor = before;
    let mut more = false;
    for _ in 0..ROUNDS {
        let rows = hub.store.posts_page(cursor, SCAN)?;
        let full = i64::try_from(rows.len()).is_ok_and(|n| n >= SCAN);
        cursor = rows.last().map(|p| p.updated_at);
        out.extend(rows.into_iter().filter(|p| reach.may_read(hub, p)));
        if out.len() > want {
            more = true;
            break;
        }
        if !full {
            return Ok((out.iter().map(face).collect(), None));
        }
    }
    // Either one post past the page (so another page follows it) or the rounds ran out with rows still to read: the
    // cursor is where the last read stopped.
    out.truncate(want);
    let next = if more { out.last().map(|p| p.updated_at) } else { cursor };
    Ok((out.iter().map(face).collect(), next))
}
