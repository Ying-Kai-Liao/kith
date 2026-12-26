//! The `engine_sessions` table (migration 110) and the `conversation.transcript` row that reads it.

use rusqlite::{Connection, OptionalExtension as _, params};
use serde_json::{Value, json};

use super::{SessionPtr, hash_session};
use crate::db::Core;
use crate::error::{Error, Result};

/// One row of `engine_sessions`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EngineSession {
    pub conversation: String,
    pub account: String,
    pub engine: String,
    pub session_id: String,
    pub pointer: String,
    pub cwd: String,
    pub hash: Option<String>,
    pub size: Option<i64>,
    pub last_read_at: Option<i64>,
}

const COLS: &str =
    "conversation, account, engine, session_id, pointer, cwd, hash, size, last_read_at";

fn from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<EngineSession> {
    Ok(EngineSession {
        conversation: r.get(0)?,
        account: r.get(1)?,
        engine: r.get(2)?,
        session_id: r.get(3)?,
        pointer: r.get(4)?,
        cwd: r.get(5)?,
        hash: r.get(6)?,
        size: r.get(7)?,
        last_read_at: r.get(8)?,
    })
}

/// The conversation's engine sessions, by account.
pub(crate) fn list(conn: &Connection, conversation: &str) -> Result<Vec<EngineSession>> {
    let mut q = conn.prepare(&format!(
        "SELECT {COLS} FROM engine_sessions WHERE conversation = ?1 ORDER BY account"
    ))?;
    let rows = q
        .query_map([conversation], from_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub(crate) fn get(
    conn: &Connection,
    conversation: &str,
    account: &str,
) -> Result<Option<EngineSession>> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLS} FROM engine_sessions WHERE conversation = ?1 AND account = ?2"),
            [conversation, account],
            from_row,
        )
        .optional()?)
}

/// Writes the row, replacing the one with the same key.
pub(crate) fn put(conn: &Connection, s: &EngineSession, now: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO engine_sessions (conversation, account, engine, session_id, pointer, cwd, hash, size, last_read_at, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT (conversation, account) DO UPDATE SET engine = ?3, session_id = ?4, pointer = ?5, cwd = ?6,
             hash = ?7, size = ?8, last_read_at = ?9",
        params![
            s.conversation,
            s.account,
            s.engine,
            s.session_id,
            s.pointer,
            s.cwd,
            s.hash,
            s.size,
            s.last_read_at,
            now
        ],
    )?;
    Ok(())
}

/// Starts the conversation's engine session on `account` (a failover, q216): the account's own row when it has one (it
/// was started there before; place-or-adopt decides what its files are), else a NEW row with a new session id. Another
/// account's session is never copied: a Claude session is only loaded under the account that made it, so the backup
/// begins empty and is told the latest messages by the host. `pointer` is where the engine will keep it (`''` when
/// unknown, as the table says).
pub(crate) fn start(
    conn: &Connection,
    conversation: &str,
    account: &str,
    cwd: &str,
    new_session: &str,
    pointer: &str,
    now: i64,
) -> Result<EngineSession> {
    if let Some(have) = get(conn, conversation, account)? {
        return Ok(have);
    }
    let s = EngineSession {
        conversation: conversation.to_owned(),
        account: account.to_owned(),
        engine: super::engine_of(account).to_owned(),
        session_id: new_session.to_owned(),
        pointer: pointer.to_owned(),
        cwd: cwd.to_owned(),
        hash: None,
        size: None,
        last_read_at: None,
    };
    put(conn, &s, now)?;
    Ok(s)
}

/// What [`bind`] does when the row for (conversation, account) is not the session offered. `Keep` is the older host's: the row
/// that is there stays, the session offered is ignored ([`start`]). `Strict` is the bind protocol (`hostclaim.turn` with
/// `rebind`): the session offered is the one to prompt, and the row follows it only as [`bind`] says. `replaces` is the
/// session the caller believes the row holds: with it a rebind is a compare-and-set, so two callers that read the same row
/// cannot both overwrite it (the second finds the first's session there and is refused with it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bind<'a> {
    Keep,
    Strict {
        rebind: bool,
        replaces: Option<&'a str>,
    },
}

/// What [`bind`] came to.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Bound {
    /// The conversation had no session on this account: the row is new, bound to the session offered.
    Inserted(EngineSession),
    /// The row already held the session offered (or, under [`Bind::Keep`], whatever session it held).
    Same(EngineSession),
    /// The row held another session and the turn rebound it to the session offered, which no row held.
    Rebound(EngineSession),
    /// Nothing written. `have` is the session the conversation's row holds (the host loads that one), `None` when the
    /// conversation has none and the session offered is another conversation's (the host makes a session of its own).
    Refused { have: Option<String>, why: String },
}

/// The conversation ids of the wakes that ran before a wake wrote no session row: the host named a bot lane's conversation
/// `acp:<chat>:<thread>` and its wake turn inserted a row under that id with the wake's own session. Those rows stay (nothing
/// deletes them) but name no conversation's session, so they hold nothing against another conversation. No ordinary
/// conversation is named so: the core's own ids are 32 hex digits, a Claude session is a uuid, a schedule's is its job's.
const OLD_WAKE_ROWS: &str = "substr(conversation, 1, 4) <> 'acp:'";

/// Whether a row other than (`conversation`, `account`) holds `session` (an engine's session is one conversation's, ever).
/// The rows an old wake wrote ([`OLD_WAKE_ROWS`]) hold nothing.
pub(crate) fn held_elsewhere(
    conn: &Connection,
    conversation: &str,
    account: &str,
    session: &str,
) -> Result<bool> {
    Ok(conn.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM engine_sessions WHERE engine = ?1 AND session_id = ?2
                            AND NOT (conversation = ?3 AND account = ?4) AND {OLD_WAKE_ROWS})"
        ),
        params![super::engine_of(account), session, conversation, account],
        |r| r.get(0),
    )?)
}

/// The conversation whose session `id` is, when `id` is not that conversation's own id: a conversation is never named by
/// another one's session, or the next bind of a session would find two of them holding it.
pub(crate) fn session_of_another(conn: &Connection, id: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT conversation FROM engine_sessions WHERE session_id = ?1 AND conversation <> ?1 AND {OLD_WAKE_ROWS} LIMIT 1"
            ),
            [id],
            |r| r.get(0),
        )
        .optional()?)
}

/// The refusal for a new conversation named by another conversation's session (`hostclaim.ensure`, `hostclaim.enqueue`): the
/// caller must ask for the conversation that holds the session. A conversation that exists is never refused here (it was
/// named before the session was bound).
pub(crate) fn refuse_session_name(conn: &Connection, id: &str) -> Result<()> {
    let known: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM conversations WHERE id = ?1)",
        [id],
        |r| r.get(0),
    )?;
    if known {
        return Ok(());
    }
    match session_of_another(conn, id)? {
        Some(owner) => Err(Error::Refused(format!(
            "kith-core: {id} is a session of conversation {owner}: a conversation is never named by another one's session"
        ))),
        None => Ok(()),
    }
}

/// Binds `session` to the conversation's row on `account`, in the caller's transaction (the claim's). Under `Strict`:
/// - no row: inserts it, unless another row holds the session;
/// - the row holds `session`: accepts it, writes nothing;
/// - the row holds another session: refused with that session (`have`), unless the turn rebinds, and then only to a session
///   no other row holds, and, when the turn names the session it `replaces`, only while the row still holds that one (the
///   compare and the write are the caller's one transaction).
///
/// The caller has already passed the claim's checks (revoke, R-a, R-g), so a refusal here rolls the claim back with
/// everything else.
#[allow(clippy::too_many_arguments, reason = "the row's own columns")]
pub(crate) fn bind(
    conn: &Connection,
    how: Bind<'_>,
    conversation: &str,
    account: &str,
    cwd: &str,
    session: &str,
    pointer: &str,
    now: i64,
) -> Result<Bound> {
    let Bind::Strict { rebind, replaces } = how else {
        let had = get(conn, conversation, account)?.is_some();
        let row = start(conn, conversation, account, cwd, session, pointer, now)?;
        return Ok(if had {
            Bound::Same(row)
        } else {
            Bound::Inserted(row)
        });
    };
    let have = get(conn, conversation, account)?;
    if let Some(row) = &have
        && row.session_id == session
    {
        return Ok(Bound::Same(row.clone()));
    }
    if held_elsewhere(conn, conversation, account, session)? {
        return Ok(Bound::Refused {
            have: have.map(|r| r.session_id),
            why: format!(
                "kith-core: session {session} belongs to another conversation: a session is one conversation's, ever"
            ),
        });
    }
    match have {
        None => {
            let row = EngineSession {
                conversation: conversation.to_owned(),
                account: account.to_owned(),
                engine: super::engine_of(account).to_owned(),
                session_id: session.to_owned(),
                pointer: pointer.to_owned(),
                cwd: cwd.to_owned(),
                hash: None,
                size: None,
                last_read_at: None,
            };
            put(conn, &row, now)?;
            Ok(Bound::Inserted(row))
        }
        Some(row) if rebind && replaces.is_some_and(|s| s != row.session_id) => {
            Ok(Bound::Refused {
                why: format!(
                    "kith-core: conversation {conversation} is bound to session {} on {account}, not {}: another turn rebound it first",
                    row.session_id,
                    replaces.unwrap_or_default()
                ),
                have: Some(row.session_id),
            })
        }
        Some(row) if rebind => {
            // The engine's files are another session's: nothing read of the old one describes this one.
            let row = EngineSession {
                session_id: session.to_owned(),
                pointer: pointer.to_owned(),
                cwd: cwd.to_owned(),
                hash: None,
                size: None,
                last_read_at: None,
                ..row
            };
            put(conn, &row, now)?;
            Ok(Bound::Rebound(row))
        }
        Some(row) => Ok(Bound::Refused {
            why: format!(
                "kith-core: conversation {conversation} is bound to session {} on {account}, not {session}",
                row.session_id
            ),
            have: Some(row.session_id),
        }),
    }
}

impl Core {
    /// `conversation.transcript`: the conversation's engine sessions as stored, with what the engine's copy is now
    /// (`present`, `changed` since the stored hash). Reads the files, writes nothing.
    pub(crate) fn transcript(&self, params: &Value) -> Result<Value> {
        let id = params.get("id").and_then(Value::as_str).ok_or_else(|| {
            Error::BadParams("kith-core: conversation.transcript needs an id".into())
        })?;
        let known: bool = self
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM conversations WHERE id = ?1",
                [id],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n > 0)?;
        if !known {
            return Err(Error::Refused(format!("kith-core: no conversation {id}")));
        }
        let only = params.get("account").and_then(Value::as_str);
        let sessions: Vec<Value> = list(self.conn(), id)?
            .into_iter()
            .filter(|s| only.is_none_or(|a| a == s.account))
            .map(|s| {
                let now = SessionPtr::from_text(&s.pointer)
                    .filter(|_| s.engine == "claude")
                    .and_then(|p| hash_session(&p).ok().flatten());
                json!({
                    "account": s.account,
                    "engine": s.engine,
                    "session": s.session_id,
                    "pointer": s.pointer,
                    "cwd": s.cwd,
                    "hash": s.hash,
                    "size": s.size,
                    "last_read_at": s.last_read_at,
                    "held": s.engine == "claude",
                    "present": now.is_some(),
                    "changed": now.as_ref().map(|d| Some(&d.hash) != s.hash.as_ref()),
                })
            })
            .collect();
        Ok(json!({"conversation": id, "sessions": sessions}))
    }
}
