//! What sharing an agent with a contact keeps (design 2026-12-06-people-share 5.2): the account a person was made for
//! (`people.for_user`, `people.contact_base`) and the account an invite is bound to (`invites.for_user`,
//! `invites.made_base`, `invites.token`). Rows from before schema 29 have none of it and read as unbound.

use super::{Invite, Store, logged, now_ms};
use crate::LockExt;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};

/// kv prefix: a person being forgotten whole (`<prefix><person>`), from the forget's start until the core removed them.
const FORGETTING: &str = "forget.pending.";

/// The bound part of an invite.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bound {
    /// The one account that may take the invite; None: an unbound (bearer) invite.
    pub for_user: Option<String>,
    /// The base of that account's contact when the invite was made.
    pub made_base: Option<i64>,
    /// The link's secret, kept only while the invite is open, for the share card. Never logged.
    pub token: Option<String>,
}

impl Store {
    /// Marks an invite already stored as bound to `for_user`, under `made_base`, with its token.
    pub fn put_bound_invite(&self, invite: &str, for_user: &str, made_base: i64) -> Result<()> {
        self.db.locked().execute(
            "UPDATE invites SET for_user = ?2, made_base = ?3 WHERE invite_id = ?1",
            params![invite, for_user, made_base],
        )?;
        Ok(())
    }

    /// Keeps the token of a bound invite, once the cloud has taken it: until then the row is never offered for reuse.
    pub fn put_invite_token(&self, invite: &str, token: &str) -> Result<()> {
        self.db.locked().execute("UPDATE invites SET token = ?2 WHERE invite_id = ?1", params![invite, token])?;
        Ok(())
    }

    /// The bound part of an invite; all None for an unbound one, or one that isn't here.
    pub fn invite_bound(&self, invite: &str) -> Bound {
        let c = self.db.locked();
        let row = c
            .query_row("SELECT for_user, made_base, token FROM invites WHERE invite_id = ?1", [invite], |r| {
                Ok(Bound { for_user: r.get(0)?, made_base: r.get(1)?, token: r.get(2)? })
            })
            .optional();
        logged("invite bound", row).flatten().unwrap_or_default()
    }

    /// The open invite of `person` bound to `user` whose token this Mac still holds, newest first.
    pub fn open_bound_invite(&self, person: &str, user: &str, now: i64) -> Option<Invite> {
        let id: Option<String> = {
            let c = self.db.locked();
            let row = c
                .query_row(
                    "SELECT invite_id FROM invites WHERE person_id = ?1 AND for_user = ?2 AND token IS NOT NULL
                        AND used_at IS NULL AND revoked_at IS NULL AND expires_at > ?3
                     ORDER BY created_at DESC LIMIT 1",
                    params![person, user, now],
                    |r| r.get(0),
                )
                .optional();
            logged("open bound invite", row).flatten()
        };
        self.invite(&id?)
    }

    /// Every open invite of `person` that is bound to an account.
    pub fn open_bound_invites_of(&self, person: &str, now: i64) -> Vec<String> {
        let c = self.db.locked();
        let rows = (|| -> rusqlite::Result<Vec<String>> {
            let mut st = c.prepare(
                "SELECT invite_id FROM invites WHERE person_id = ?1 AND for_user IS NOT NULL
                    AND used_at IS NULL AND revoked_at IS NULL AND expires_at > ?2",
            )?;
            st.query_map(params![person, now], |r| r.get(0))?.collect()
        })();
        logged("open bound invites", rows).unwrap_or_default()
    }

    /// Drops the token of every invite that is used, revoked or expired: a dead invite keeps no secret.
    pub fn clear_dead_tokens(&self, now: i64) -> Result<usize> {
        Ok(self.db.locked().execute(
            "UPDATE invites SET token = NULL WHERE token IS NOT NULL
                AND (used_at IS NOT NULL OR revoked_at IS NOT NULL OR expires_at <= ?1)",
            [now],
        )?)
    }

    /// The account a person was made for and the base of its contact then (None: made for no account).
    pub fn person_binding(&self, person: &str) -> (Option<String>, Option<i64>) {
        let c = self.db.locked();
        let row = c
            .query_row("SELECT for_user, contact_base FROM people WHERE person_id = ?1", [person], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional();
        logged("person binding", row).flatten().unwrap_or((None, None))
    }

    /// Makes `person` the one of account `user`, under the contact's `base`. Keeps an earlier binding.
    pub fn set_person_binding(&self, person: &str, user: &str, base: i64) -> Result<()> {
        self.db.locked().execute(
            "UPDATE people SET for_user = COALESCE(for_user, ?2), contact_base = COALESCE(contact_base, ?3)
             WHERE person_id = ?1",
            params![person, user, base],
        )?;
        Ok(())
    }

    /// The person made for account `user` (a pending one: the account may not be bound to it yet).
    pub fn person_for_user(&self, user: &str) -> Option<String> {
        let c = self.db.locked();
        let row = c
            .query_row(
                "SELECT person_id FROM people WHERE for_user = ?1 ORDER BY created_at DESC LIMIT 1",
                [user],
                |r| r.get(0),
            )
            .optional();
        logged("person for user", row).flatten()
    }

    /// Fills a person's display name (a guest from `/i/` is made nameless).
    pub fn set_person_name(&self, person: &str, name: &str) -> Result<()> {
        self.db.locked().execute("UPDATE people SET name = ?2 WHERE person_id = ?1", params![person, name])?;
        Ok(())
    }

    /// People a forget is owed for: those of an earlier start of their account's contact (made under a base, or bound
    /// under an epoch, live or set aside, below the base of the contact as it is live now; a fresh start forgets them
    /// whole, C2), and those marked as being forgotten whose forget has not finished (their rows may already be gone).
    pub fn people_to_forget(&self) -> Result<Vec<String>> {
        let c = self.db.locked();
        let mut st = c.prepare(
            "SELECT p.person_id FROM people p JOIN pc_contacts c ON c.user_id = p.for_user
              WHERE c.live = 1 AND p.contact_base IS NOT NULL AND p.contact_base < c.base
             UNION
             SELECT m.person_id FROM memberships m JOIN pc_contacts c ON c.user_id = m.user_id
              WHERE c.live = 1 AND m.contact_epoch IS NOT NULL AND m.contact_epoch < c.base
             UNION
             SELECT m.person_id FROM suspended_memberships m JOIN pc_contacts c ON c.user_id = m.user_id
              WHERE c.live = 1 AND m.contact_epoch IS NOT NULL AND m.contact_epoch < c.base
             UNION
             SELECT substr(k, length(?1) + 1) FROM kv WHERE substr(k, 1, length(?1)) = ?1",
        )?;
        let mut out: Vec<String> = st.query_map([FORGETTING], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        out.sort();
        Ok(out)
    }

    /// Every person who has a membership here, live or set aside.
    pub fn membership_people(&self) -> Result<std::collections::HashSet<String>> {
        let c = self.db.locked();
        let mut st =
            c.prepare("SELECT person_id FROM memberships UNION SELECT person_id FROM suspended_memberships")?;
        Ok(st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    /// People whose account's contact has ended (a Remove, a leave from either side, a cloud removal), by their own row or a
    /// membership of theirs (live or set aside). A paused person's contact is live, so they are not listed.
    pub fn ended_people(&self) -> Result<Vec<String>> {
        let c = self.db.locked();
        let mut st = c.prepare(
            "SELECT p.person_id FROM people p JOIN pc_contacts c ON c.user_id = p.for_user WHERE c.live = 0
             UNION
             SELECT m.person_id FROM memberships m JOIN pc_contacts c ON c.user_id = m.user_id WHERE c.live = 0
             UNION
             SELECT m.person_id FROM suspended_memberships m JOIN pc_contacts c ON c.user_id = m.user_id WHERE c.live = 0",
        )?;
        let mut out: Vec<String> = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        out.sort();
        Ok(out)
    }

    /// Marks `person` as being forgotten, before any of their rows go: the mark outlives a forget that fails or crashes
    /// part-way, so the next pull finishes it.
    pub fn mark_forgetting(&self, person: &str) -> Result<()> {
        self.kv_set(&format!("{FORGETTING}{person}"), "1")
    }

    /// Clears the mark, once the core no longer names the person.
    pub fn clear_forgetting(&self, person: &str) -> Result<()> {
        self.kv_delete(&format!("{FORGETTING}{person}"))
    }

    /// Removes a person's own row and every invite, membership and set-aside row they have: what a forget keeps nothing of.
    /// Returns the open invites it removed, which the caller revokes in the cloud.
    pub fn forget_person_rows(&self, person: &str) -> Result<Vec<String>> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let open: Vec<String> = {
            let mut st = tx.prepare(
                "SELECT invite_id FROM invites WHERE person_id = ?1 AND used_at IS NULL AND revoked_at IS NULL
                 UNION SELECT invite_id FROM suspended_invites WHERE person_id = ?1 AND used_at IS NULL AND revoked_at IS NULL",
            )?;
            st.query_map([person], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        tx.execute(
            "DELETE FROM invite_rooms WHERE invite_id IN
             (SELECT invite_id FROM invites WHERE person_id = ?1 UNION SELECT invite_id FROM suspended_invites WHERE person_id = ?1)",
            [person],
        )?;
        tx.execute(
            "DELETE FROM invite_addresses WHERE invite_id IN
             (SELECT invite_id FROM invites WHERE person_id = ?1 UNION SELECT invite_id FROM suspended_invites WHERE person_id = ?1)",
            [person],
        )?;
        tx.execute("DELETE FROM invite_made WHERE person_id = ?1", [person])?;
        for table in ["suspended_devices", "suspended_memberships", "suspended_invites", "memberships", "invites"] {
            tx.execute(&format!("DELETE FROM {table} WHERE person_id = ?1"), [person])?;
        }
        tx.execute("DELETE FROM people WHERE person_id = ?1", [person])?;
        tx.execute("DELETE FROM person_keys WHERE person_id = ?1", [person])?;
        tx.execute("DELETE FROM person_photos WHERE person = ?1", [person])?;
        // A guest's open sign-ins (their own accounts). Each one's account at Composio is owed a delete before the row goes,
        // so nothing is forgotten while it still holds a token; one that finishes after this lands nowhere, because the
        // finish re-reads its row under the lock this runs under (`market::own_accounts::finish`).
        let pending = format!("{}{person}@", crate::market::composio::guest::PENDING);
        let rows: Vec<String> = {
            let mut st = tx.prepare("SELECT v FROM kv WHERE substr(k, 1, length(?1)) = ?1")?;
            st.query_map([&pending], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        for raw in rows {
            let Some(v) = serde_json::from_str::<serde_json::Value>(&raw).ok() else { continue };
            if let Some(account) = v["accountId"].as_str() {
                let owed = format!("{}{account}", crate::market::composio::guest::OWED);
                let row = serde_json::json!({"accountId": account, "keyFp": v["keyFp"].as_str().unwrap_or_default()});
                tx.execute("INSERT OR REPLACE INTO kv(k, v) VALUES(?1, ?2)", [&owed, &row.to_string()])?;
            }
        }
        tx.execute("DELETE FROM kv WHERE substr(k, 1, length(?1)) = ?1", [&pending])?;
        for prefix in [crate::market::composio::guest::RATE, crate::market::composio::guest::FAILED] {
            tx.execute("DELETE FROM kv WHERE substr(k, 1, length(?1)) = ?1", [format!("{prefix}{person}@")])?;
        }
        tx.commit()?;
        Ok(open)
    }

    /// Whether a share's reopen was answered inside the last minute (`card`), and marks it answered now when not.
    pub fn reopen_due(&self, card: &str, window_ms: i64) -> bool {
        let key = format!("share.reopen.{card}");
        let now = now_ms();
        let last = self.kv_get(&key).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        if now - last < window_ms {
            return false;
        }
        self.kv_set(&key, &now.to_string()).is_ok()
    }
}
