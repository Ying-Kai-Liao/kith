//! A connect card's own row (`card_connect`, cards/connect.rs): what the card is for and the durable marks of its settle
//! (verification/connect-settle). The card itself is an ordinary row of `cards` (one ledger for every kind); this row is
//! keyed by its id and holds what only a connect card has:
//!
//! - `service` / `kind` / `plan`: the connector id (`composio-<toolkit>` or a catalog id), `composio` or `native`, and
//!   `grant` (the owner is connected, the agent doesn't hold it) or `signin`;
//! - `pending` / `url`: the account a sign-in started (Composio's `connected_account_id`, or a native sign-in's `state`) and
//!   the link, so a second tap of Connect finds the first;
//! - `g0` / `claim_deadline`: set together with the card's claim. `g0` is the app's removal generation when the claim was
//!   taken, `claim_deadline` the card's own deadline to give back;
//! - `granting`: set before the grant, from then on the card ends only saved or voided, never released, expired or answered
//!   no (`cards_sweep` skips it).

use super::Store;
use super::cards::{Card, get};
use crate::LockExt;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};

/// The connect-specific half of a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectRow {
    pub card_id: String,
    pub service: String,
    pub kind: String,
    pub plan: String,
    pub pending: Option<String>,
    pub url: Option<String>,
    pub g0: Option<i64>,
    pub claim_deadline: Option<i64>,
    pub granting: bool,
}

const COLS: &str = "card_id, service, kind, plan, pending, url, g0, claim_deadline, granting";

fn row(r: &rusqlite::Row) -> rusqlite::Result<ConnectRow> {
    Ok(ConnectRow {
        card_id: r.get(0)?,
        service: r.get(1)?,
        kind: r.get(2)?,
        plan: r.get(3)?,
        pending: r.get(4)?,
        url: r.get(5)?,
        g0: r.get(6)?,
        claim_deadline: r.get(7)?,
        granting: r.get::<_, i64>(8)? != 0,
    })
}

impl Store {
    /// Records what a connect card is for. A repeat keeps the row it has.
    pub fn connect_row_add(&self, card_id: &str, service: &str, kind: &str, plan: &str) -> Result<()> {
        self.db.locked().execute(
            "INSERT OR IGNORE INTO card_connect(card_id, service, kind, plan) VALUES(?1, ?2, ?3, ?4)",
            params![card_id, service, kind, plan],
        )?;
        Ok(())
    }

    pub fn connect_row(&self, card_id: &str) -> Option<ConnectRow> {
        let c = self.db.locked();
        super::logged(
            "connect row",
            c.query_row(&format!("SELECT {COLS} FROM card_connect WHERE card_id = ?1"), [card_id], row).optional(),
        )
        .flatten()
    }

    /// The rows of the open connect cards for `service` (every agent's), oldest first.
    pub fn connect_rows_open(&self, service: Option<&str>) -> Vec<ConnectRow> {
        let c = self.db.locked();
        let sql = format!(
            "SELECT {} FROM card_connect k JOIN cards c ON c.id = k.card_id
              WHERE c.state IN ('pending','live','parked') AND (?1 IS NULL OR k.service = ?1) ORDER BY c.created_at",
            COLS.split(", ").map(|f| format!("k.{f}")).collect::<Vec<_>>().join(", ")
        );
        let rows = c.prepare(&sql).and_then(|mut q| q.query_map([service], row)?.collect::<rusqlite::Result<Vec<_>>>());
        super::logged("open connect rows", rows).unwrap_or_default()
    }

    /// The open connect card `agent` already has for `service`, in any session: `card_open` joins only within one.
    pub fn connect_card_open_for(&self, agent: &str, service: &str) -> Option<Card> {
        let c = self.db.locked();
        let id: Option<String> = super::logged(
            "open connect card",
            c.query_row(
                "SELECT c.id FROM cards c JOIN card_connect k ON k.card_id = c.id
                  WHERE c.agent = ?1 AND k.service = ?2 AND c.state IN ('pending','live','parked')
                  ORDER BY c.created_at LIMIT 1",
                params![agent, service],
                |r| r.get(0),
            )
            .optional(),
        )
        .flatten();
        id.and_then(|id| super::logged("connect card", get(&c, &id)).flatten())
    }

    /// The plan follows the app's state when the card is asked for again before anything started.
    pub fn connect_set_plan(&self, card_id: &str, plan: &str) -> Result<()> {
        self.db.locked().execute("UPDATE card_connect SET plan = ?2 WHERE card_id = ?1", params![card_id, plan])?;
        Ok(())
    }

    /// The sign-in the card started: its pending account (or state) and link.
    pub fn connect_set_pending(&self, card_id: &str, pending: &str, url: Option<&str>) -> Result<()> {
        self.db.locked().execute(
            "UPDATE card_connect SET pending = ?2, url = ?3 WHERE card_id = ?1",
            params![card_id, pending, url],
        )?;
        Ok(())
    }

    /// The write claim of a connect card (`card_claim`'s, with the settle's `g0` stored in the same step): an open card
    /// before its deadline has its deadline pushed to `until`, and the row remembers `g0` and the deadline it had. Returns
    /// the card as it was; None when it is closed, past its deadline, or already claimed.
    pub fn connect_claim(&self, card_id: &str, now: i64, until: i64, g0: i64) -> Result<Option<Card>> {
        let c = self.db.locked();
        let tx = c.unchecked_transaction()?;
        let Some(card) = get(&tx, card_id)?.filter(|c| c.state.open() && c.deadline >= now) else { return Ok(None) };
        let claimed = tx.execute(
            "UPDATE card_connect SET g0 = ?2, claim_deadline = ?3 WHERE card_id = ?1 AND g0 IS NULL",
            params![card_id, g0, card.deadline],
        )?;
        if claimed == 0 {
            return Ok(None);
        }
        tx.execute("UPDATE cards SET deadline = MAX(deadline, ?2) WHERE id = ?1", params![card_id, until])?;
        tx.commit()?;
        Ok(Some(card))
    }

    /// The settle gave nothing: the card goes back to its own deadline and stays open. Refused for a row marked
    /// `granting`: that ends saved or voided (rule 7).
    pub fn connect_release(&self, card_id: &str) -> Result<bool> {
        let c = self.db.locked();
        let tx = c.unchecked_transaction()?;
        let back = tx
            .query_row(
                "SELECT claim_deadline FROM card_connect WHERE card_id = ?1 AND g0 IS NOT NULL AND granting = 0",
                [card_id],
                |r| r.get::<_, Option<i64>>(0),
            )
            .optional()?;
        let Some(deadline) = back else { return Ok(false) };
        if let Some(deadline) = deadline {
            tx.execute(
                "UPDATE cards SET deadline = ?2 WHERE id = ?1 AND state IN ('pending','live','parked')",
                params![card_id, deadline],
            )?;
        }
        tx.execute("UPDATE card_connect SET g0 = NULL, claim_deadline = NULL WHERE card_id = ?1", [card_id])?;
        tx.commit()?;
        Ok(true)
    }

    /// Marks the claim `granting`, durably, before the grant is made. Only a claimed row of a card that is still open takes
    /// it, in the same statement: a card closed in between gets no mark and nothing is given.
    pub fn connect_granting(&self, card_id: &str) -> Result<bool> {
        Ok(self.db.locked().execute(
            "UPDATE card_connect SET granting = 1 WHERE card_id = ?1 AND g0 IS NOT NULL
                AND card_id IN (SELECT id FROM cards WHERE state IN ('pending','live','parked'))",
            [card_id],
        )? == 1)
    }

    /// The grant stands: the card is saved (`card_saved`) and the marks go, in one transaction, so a stop between the two
    /// can't leave a saved card with a row still marked.
    pub fn connect_save(&self, card_id: &str, by: &str, now: i64, keep_until: i64) -> Result<Option<Card>> {
        let c = self.db.locked();
        let tx = c.unchecked_transaction()?;
        let done = tx.execute(
            "UPDATE cards SET state = 'used', used_by_ask = 1, answer = 'saved', allowed = 1, answered_by = ?2,
                              answered_at = ?3, answered_parked = 1, granted_at = ?3, deadline = MAX(deadline, ?4)
              WHERE id = ?1 AND state IN ('pending','live','parked')",
            params![card_id, by, now, keep_until],
        )?;
        let card = if done == 1 { get(&tx, card_id)? } else { None };
        tx.execute(
            "UPDATE card_connect SET g0 = NULL, claim_deadline = NULL, granting = 0 WHERE card_id = ?1",
            [card_id],
        )?;
        tx.commit()?;
        Ok(card)
    }

    /// Nothing is left granted: the card is withdrawn and the marks go, in one transaction. The only close of a row marked
    /// `granting` (every other closer skips it).
    pub fn connect_void(&self, card_id: &str) -> Result<()> {
        let c = self.db.locked();
        let tx = c.unchecked_transaction()?;
        tx.execute(
            "UPDATE cards SET state = 'withdrawn' WHERE id = ?1 AND state IN ('pending','live','parked')",
            [card_id],
        )?;
        tx.execute(
            "UPDATE card_connect SET g0 = NULL, claim_deadline = NULL, granting = 0 WHERE card_id = ?1",
            [card_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Rows marked `granting` whose card is closed and was not saved (a closer outside this module, a bug or a stop in an
    /// older build): the grant may stand with nothing behind it.
    pub fn connect_rows_orphaned(&self) -> Vec<ConnectRow> {
        let c = self.db.locked();
        let sql = format!(
            "SELECT {} FROM card_connect k JOIN cards c ON c.id = k.card_id
              WHERE k.granting = 1 AND c.state NOT IN ('pending','live','parked') AND NOT (c.state = 'used' AND c.answer = 'saved')",
            COLS.split(", ").map(|f| format!("k.{f}")).collect::<Vec<_>>().join(", ")
        );
        let rows = c.prepare(&sql).and_then(|mut q| q.query_map([], row)?.collect::<rusqlite::Result<Vec<_>>>());
        super::logged("orphaned connect rows", rows).unwrap_or_default()
    }

    /// The card ended (saved or voided): the marks go.
    pub fn connect_done(&self, card_id: &str) -> Result<()> {
        self.db.locked().execute(
            "UPDATE card_connect SET g0 = NULL, claim_deadline = NULL, granting = 0 WHERE card_id = ?1",
            [card_id],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::temp_store;
    use super::*;
    use crate::store::NewCard;

    fn card(s: &Store, agent: &str, session: &str) -> Card {
        let new = NewCard {
            session: session.into(),
            source: "run",
            bot_id: None,
            run_id: None,
            person: String::new(),
            agent: agent.into(),
            answerable_by: None,
            in_grants: false,
            tool: "request_connection".into(),
            input: "{}".into(),
            resource: "connect:composio-x".into(),
            shown: "x".into(),
            deadline: 1_000,
            reply_to: None,
            asked_by: None,
        };
        match s.card_open(&new, 10).unwrap() {
            crate::store::Opened::New(c) | crate::store::Opened::Joined(c) | crate::store::Opened::Granted(c) => c,
        }
    }

    #[test]
    fn a_claim_keeps_g0_and_the_cards_own_deadline_and_a_release_gives_it_back() {
        let s = temp_store();
        let c = card(&s, "nova", "s1");
        s.connect_row_add(&c.id, "composio-x", "composio", "signin").unwrap();
        let got = s.connect_claim(&c.id, 20, 5_000, 3).unwrap().unwrap();
        assert_eq!(got.deadline, 1_000);
        assert_eq!(s.card(&c.id).unwrap().deadline, 5_000);
        let r = s.connect_row(&c.id).unwrap();
        assert_eq!((r.g0, r.claim_deadline, r.granting), (Some(3), Some(1_000), false));
        assert!(s.connect_claim(&c.id, 21, 6_000, 4).unwrap().is_none(), "one claim at a time");
        assert!(s.connect_release(&c.id).unwrap());
        assert_eq!(s.card(&c.id).unwrap().deadline, 1_000);
        assert_eq!(s.connect_row(&c.id).unwrap().g0, None);
    }

    #[test]
    fn a_row_marked_granting_is_never_released_or_expired() {
        let s = temp_store();
        let c = card(&s, "nova", "s1");
        s.connect_row_add(&c.id, "composio-x", "composio", "signin").unwrap();
        assert!(!s.connect_granting(&c.id).unwrap(), "an unclaimed row isn't marked");
        s.connect_claim(&c.id, 20, 100, 0).unwrap().unwrap();
        assert!(s.connect_granting(&c.id).unwrap());
        assert!(!s.connect_release(&c.id).unwrap(), "granting is never released");
        assert!(s.cards_sweep(10_000).unwrap().is_empty(), "nor swept");
        assert!(s.card(&c.id).unwrap().state.open());
        s.connect_done(&c.id).unwrap();
        assert_eq!(s.cards_sweep(10_000).unwrap().len(), 1);
    }

    #[test]
    fn the_open_card_of_an_agent_for_an_app_is_found_across_sessions() {
        let s = temp_store();
        let c = card(&s, "nova", "s1");
        s.connect_row_add(&c.id, "composio-x", "composio", "grant").unwrap();
        assert_eq!(s.connect_card_open_for("nova", "composio-x").unwrap().id, c.id);
        assert!(s.connect_card_open_for("echo", "composio-x").is_none());
        assert!(s.connect_card_open_for("nova", "composio-y").is_none());
        assert_eq!(s.connect_rows_open(Some("composio-x")).len(), 1);
        s.card_withdraw(&c.id).unwrap();
        assert!(s.connect_card_open_for("nova", "composio-x").is_none());
    }
}
