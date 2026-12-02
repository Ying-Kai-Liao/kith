//! The owner's Work reads over the topic tables (designs/2026-11-29-work-topics, v52): one grouped pass per fact over
//! the `(topic_id, created_at)` index, never a scan of entry JSON outside the topics in the window. A merged topic is
//! an alias (`merged_into`, one hop): every number here is summed over a root and its aliases, and an alias is never
//! a row of its own. Chats of invitees, deleted bots and rooms are left out (rooms and invitees never get a topic; a
//! deleted bot's lines drop out here).

use super::entries::{ENTRY_COLS, row_entry};
use super::{Entry, Store};
use crate::LockExt;
use anyhow::Result;
use rusqlite::params;
use std::collections::HashMap;

/// What counts as the owner having written: a line from the app or the terminal.
const KAI: &str = "e.kind = 'user' AND json_extract(e.data, '$.prompter.kind') IN ('app', 'terminal')";
/// Chats that belong in Work: alive and not an invitee's. A room's topics are not here yet: they are a person's Work
/// (`memberWork`), and the owner's rows for them need the room's own turn rules first (architect 2026-12-03).
const LIVE: &str = "b.deleted = 0 AND COALESCE(json_extract(b.config, '$.kind'), 'agent') <> 'group' AND json_extract(b.config, '$.person') IS NULL AND json_extract(b.config, '$.mergedInto') IS NULL";

/// One root topic and what its entries add up to.
#[derive(Clone, Debug)]
pub struct TopicTotals {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub project: Option<String>,
    pub updated_at: i64,
    pub msg_count: i64,
    pub kai_count: i64,
    pub thread_count: i64,
    /// Chats that spoke in the topic, last speaker last.
    pub agents: Vec<String>,
    pub stops: Vec<(i64, Option<String>)>,
}

/// An agent line that may be a question to the owner: the last message of its lane in the topic.
#[derive(Clone, Debug)]
pub struct LaneTail {
    pub topic: String,
    pub entry: Entry,
}

/// What `workItems` reads in one go.
#[derive(Debug, Default)]
pub struct WorkRead {
    pub topics: Vec<TopicTotals>,
    /// Each topic's newest agent line (its gist).
    pub newest_agent: HashMap<String, Entry>,
    pub lane_tails: Vec<LaneTail>,
    /// Open owner asks (cards) by the topic root their entry is in.
    pub card_asks: Vec<LaneTail>,
}

impl Store {
    /// The topics updated since `since`, plus those with an open owner ask, summed over their aliases.
    pub fn work_read(&self, since: i64) -> Result<WorkRead> {
        // The open asks first: their topics join the window however old they are.
        let cards = self.open_owner_ask_entries()?;
        let c = self.db.locked();
        let mut ask_roots: Vec<String> = vec![];
        let mut card_asks = vec![];
        for e in cards {
            let Some(t) = &e.topic_id else { continue };
            let root = super::topics::resolve(&c, t);
            if !ask_roots.contains(&root) {
                ask_roots.push(root.clone());
            }
            card_asks.push(LaneTail { topic: root, entry: e });
        }
        let roots = "SELECT id FROM topics WHERE merged_into IS NULL
                       AND (updated_at >= ?1 OR id IN (SELECT value FROM json_each(?2)))";
        let roots_arg = serde_json::to_string(&ask_roots)?;
        // The window's roots, each with its row.
        let mut st =
            c.prepare(&format!("SELECT id, kind, title, project, updated_at FROM topics WHERE id IN ({roots})"))?;
        let mut out: HashMap<String, TopicTotals> = HashMap::new();
        for r in st.query_map(params![since, roots_arg], |r| {
            Ok(TopicTotals {
                id: r.get(0)?,
                kind: r.get(1)?,
                title: r.get(2)?,
                project: r.get(3)?,
                updated_at: r.get(4)?,
                msg_count: 0,
                kai_count: 0,
                thread_count: 0,
                agents: vec![],
                stops: vec![],
            })
        })? {
            let t = r?;
            out.insert(t.id.clone(), t);
        }
        // Counts over each root and its aliases.
        let mut st = c.prepare(&format!(
            "SELECT COALESCE(t.merged_into, t.id), COUNT(*), SUM({KAI}),
                    COUNT(DISTINCT e.bot_id || '/' || COALESCE(e.thread_id, CASE WHEN json_extract(e.data, '$.task') THEN e.id ELSE '' END)), MAX(e.created_at)
             FROM topics t JOIN entries e ON e.topic_id = t.id JOIN bots b ON b.id = e.bot_id
             WHERE e.kind IN ('user', 'agent') AND {LIVE}
               AND COALESCE(t.merged_into, t.id) IN ({roots})
             GROUP BY 1"
        ))?;
        for r in st.query_map(params![since, roots_arg], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })? {
            let (root, msgs, kai, threads, last) = r?;
            if let Some(t) = out.get_mut(&root) {
                (t.msg_count, t.kai_count, t.thread_count) = (msgs, kai, threads);
                t.updated_at = t.updated_at.max(last);
            }
        }
        // Who spoke, oldest speaker first.
        let mut st = c.prepare(&format!(
            "SELECT COALESCE(t.merged_into, t.id), e.bot_id, MAX(e.created_at) AS at
             FROM topics t JOIN entries e ON e.topic_id = t.id JOIN bots b ON b.id = e.bot_id
             WHERE e.kind IN ('user', 'agent') AND {LIVE}
               AND COALESCE(t.merged_into, t.id) IN ({roots})
             GROUP BY 1, 2 ORDER BY at"
        ))?;
        for r in st.query_map(params![since, roots_arg], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (root, bot) = r?;
            if let Some(t) = out.get_mut(&root) {
                t.agents.push(bot);
            }
        }
        // A PR topic's stops.
        let mut st = c.prepare(&format!(
            "SELECT COALESCE(t.merged_into, t.id), p.pr, CASE WHEN p.merged_at IS NOT NULL THEN 'merged' ELSE p.state END
             FROM topics t JOIN topic_prs p ON p.topic = t.id
             WHERE COALESCE(t.merged_into, t.id) IN ({roots}) ORDER BY p.pr"
        ))?;
        for r in st.query_map(params![since, roots_arg], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<String>>(2)?))
        })? {
            let (root, n, state) = r?;
            if let Some(t) = out.get_mut(&root) {
                t.stops.push((n, state));
            }
        }
        // The newest agent line of each topic, then the last message of each lane: both over the same index, taking the
        // body only for the winner of each partition.
        let newest_agent = Self::partition_tail(&c, roots, since, &roots_arg, "kind = 'agent'", "root")?
            .into_iter()
            .map(|t| (t.topic, t.entry))
            .collect();
        let lane_tails = Self::partition_tail(
            &c,
            roots,
            since,
            &roots_arg,
            "kind IN ('user', 'agent')",
            "root, bot_id, COALESCE(thread_id, '')",
        )?;
        let mut topics: Vec<TopicTotals> = out.into_values().filter(|t| t.msg_count > 0).collect();
        topics.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.id.cmp(&b.id)));
        Ok(WorkRead { topics, newest_agent, lane_tails, card_asks })
    }

    /// The newest entry of each partition of the window's topics' entries (kinds picked by `kinds`).
    fn partition_tail(
        c: &rusqlite::Connection,
        roots: &str,
        since: i64,
        roots_arg: &str,
        kinds: &str,
        partition: &str,
    ) -> Result<Vec<LaneTail>> {
        let cols: String = ENTRY_COLS.split(", ").map(|c| format!("x.{c}")).collect::<Vec<_>>().join(", ");
        let mut st = c.prepare(&format!(
            "WITH w AS (
               SELECT e.seq AS seq, COALESCE(t.merged_into, t.id) AS root, e.bot_id AS bot_id, e.thread_id AS thread_id,
                      e.kind AS kind
               FROM topics t JOIN entries e ON e.topic_id = t.id JOIN bots b ON b.id = e.bot_id
               WHERE {LIVE} AND COALESCE(t.merged_into, t.id) IN ({roots})),
             r AS (SELECT seq, root, ROW_NUMBER() OVER (PARTITION BY {partition} ORDER BY seq DESC) AS n
                   FROM w WHERE {kinds})
             SELECT r.root, {cols} FROM r JOIN entries x ON x.seq = r.seq WHERE r.n = 1"
        ))?;
        let rows = st.query_map(params![since, roots_arg], |r| {
            let root: String = r.get(0)?;
            // Column 0 is the topic; the entry follows.
            Ok((root, entry_from(r)?))
        })?;
        rows.map(|r| r.map(|(topic, entry)| LaneTail { topic, entry }).map_err(Into::into)).collect()
    }

    /// A page of one topic's entries (its root and every alias), newest page first like `history`: the newest `limit`
    /// before `before_seq`, oldest first within the page. Lines of deleted and invitee chats are left out.
    pub fn topic_entries(&self, root: &str, before_seq: i64, limit: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let cols: String = ENTRY_COLS.split(", ").map(|c| format!("e.{c}")).collect::<Vec<_>>().join(", ");
        let mut st = c.prepare(&format!(
            "SELECT {cols} FROM entries e JOIN topics t ON t.id = e.topic_id JOIN bots b ON b.id = e.bot_id
             WHERE COALESCE(t.merged_into, t.id) = ?1 AND e.seq < ?2 AND {LIVE}
             ORDER BY e.seq DESC LIMIT ?3"
        ))?;
        let mut rows: Vec<Entry> =
            st.query_map(params![root, before_seq, limit], row_entry)?.collect::<rusqlite::Result<_>>()?;
        rows.reverse();
        Ok(rows)
    }
}

/// An entry from columns 1.. of a row (column 0 is the caller's).
fn entry_from(r: &rusqlite::Row) -> rusqlite::Result<Entry> {
    let data: String = r.get(7)?;
    Ok(Entry {
        seq: r.get(1)?,
        id: r.get(2)?,
        bot_id: r.get(3)?,
        rev: r.get(4)?,
        kind: r.get(5)?,
        turn: r.get(6)?,
        data: serde_json::from_str(&data).unwrap_or(serde_json::Value::Null),
        created_at: r.get(8)?,
        updated_at: r.get(9)?,
        thread_id: r.get(10)?,
        topic_id: r.get(11)?,
        aside: r.get::<_, i64>(12)? != 0,
    })
}
