//! Authorized devices and their push and Live Activity tickets.

use super::{Store, logged, now_ms};
use crate::LockExt;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Where an authorized device came from (wire values `local` / `account` / `bot`).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DeviceSource {
    /// Paired with the QR code shown on this computer.
    Local,
    /// Approved here for a signed-in account; kept alive by a lease the cloud renews.
    Account,
    /// A bot guest's own key (docs/kith-bot-guests.md): admitted from the cloud's bot list, no lease; every call
    /// re-checks the bot's row instead.
    Bot,
    /// Another computer of the owner's (Mac link): never a device row, only made from its `peers_in` row while a
    /// channel is admitted. Never read back from the table, so a stored `peer` decodes as nothing it could mean.
    #[serde(skip_deserializing)]
    Peer,
}

/// What a device may do (wire values `control` / `screen`).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    Control,
    Screen,
}

/// One row of the authorized-device table (spec §4.3).
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub key: String,
    pub name: String,
    pub platform: String,
    pub source: DeviceSource,
    #[serde(skip)]
    pub grant_id: Option<String>,
    pub scopes: Vec<Scope>,
    pub lease_until: Option<i64>,
    pub created_at: i64,
    pub last_seen_at: Option<i64>,
    /// The invited person this device belongs to (a kith-auth person id); None is the owner.
    pub person_id: Option<String>,
}

/// A push ticket with the device's push key (§6.7) and account context.
pub struct PushTicket {
    pub ticket: String,
    pub push_key: Option<String>,
    pub ctx: Option<String>,
    pub device_key: String,
    /// The device's `PushKit` ticket, when its app registered one: a call rings it as a `VoIP` push.
    pub voip_ticket: Option<String>,
}

const DEVICE_COLS: &str =
    "key, name, platform, source, grant_id, scopes, lease_until, created_at, last_seen_at, person_id";

/// The device's one alert ticket row, inside the caller's transaction.
fn insert_push_ticket(
    tx: &rusqlite::Transaction,
    ticket: &str,
    device_key: &str,
    push_key: Option<&str>,
    ctx: Option<&str>,
    name: &str,
) -> Result<()> {
    // Relay tickets use a random nonce; registering again must replace this device's old ticket, but not the
    // PushKit one next to it: that arrives in a call of its own.
    let voip: Option<String> = tx
        .query_row(
            "SELECT voip_ticket FROM push_tickets WHERE device_key = ?1 AND voip_ticket IS NOT NULL LIMIT 1",
            [device_key],
            |r| r.get(0),
        )
        .optional()?;
    tx.execute("DELETE FROM push_tickets WHERE device_key = ?1", [device_key])?;
    tx.execute(
        "INSERT INTO push_tickets(ticket, device_key, push_key, ctx, name, created_at, voip_ticket)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(ticket) DO UPDATE SET device_key = ?2, push_key = ?3, ctx = ?4, name = ?5, voip_ticket = ?7",
        params![ticket, device_key, push_key, ctx, name, now_ms(), voip],
    )?;
    Ok(())
}

fn row_device(r: &rusqlite::Row) -> rusqlite::Result<Device> {
    let source: String = r.get(3)?;
    let scopes: String = r.get(5)?;
    Ok(Device {
        key: r.get(0)?,
        name: r.get(1)?,
        platform: r.get(2)?,
        // Unknown values grant nothing: an unreadable source is an account device (leased),
        // unreadable scopes are none.
        source: serde_json::from_value(Value::String(source)).unwrap_or(DeviceSource::Account),
        grant_id: r.get(4)?,
        scopes: serde_json::from_str(&scopes).unwrap_or_default(),
        lease_until: r.get(6)?,
        created_at: r.get(7)?,
        last_seen_at: r.get(8)?,
        person_id: r.get(9)?,
    })
}

impl Store {
    pub fn device(&self, key: &str) -> Option<Device> {
        let c = self.db.locked();
        let row = c.query_row(&format!("SELECT {DEVICE_COLS} FROM devices WHERE key = ?1"), [key], row_device);
        logged("device", row.optional()).flatten()
    }

    pub fn devices(&self) -> Result<Vec<Device>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!("SELECT {DEVICE_COLS} FROM devices ORDER BY created_at"))?;
        Ok(st.query_map([], row_device)?.collect::<rusqlite::Result<_>>()?)
    }

    /// Adds (or, for a key paired again, refreshes) an authorized device.
    pub fn put_device(&self, d: &Device) -> Result<()> {
        self.put_device_for(d, None)
    }

    /// `put_device` for an account device: `account` (the cloud account whose request it was approved for) is written in
    /// the same transaction, so a device is never there without it.
    pub fn put_device_for(&self, d: &Device, account: Option<&str>) -> Result<()> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let before: Option<Option<String>> =
            tx.query_row("SELECT person_id FROM devices WHERE key = ?1", [&d.key], |r| r.get(0)).optional()?;
        if before.is_some_and(|p| p != d.person_id) {
            // A device that changes hands keeps none of the old person's notifications.
            tx.execute("DELETE FROM push_tickets WHERE device_key = ?1", [&d.key])?;
            tx.execute("DELETE FROM activity_tickets WHERE device_key = ?1", [&d.key])?;
        }
        tx.execute(
            "INSERT INTO devices(key, name, platform, source, grant_id, scopes, lease_until, created_at, person_id, account)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(key) DO UPDATE SET name = ?2, platform = ?3, source = ?4, grant_id = ?5,
               scopes = ?6, lease_until = ?7, person_id = ?9, proven = 0, account = ?10",
            params![
                d.key,
                d.name,
                d.platform,
                serde_json::to_value(d.source)?.as_str(),
                d.grant_id,
                serde_json::to_string(&d.scopes)?,
                d.lease_until,
                d.created_at,
                d.person_id,
                account
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Whether an invited person's device has shown the invite token (see `proveInvite`). A device is unproven when
    /// added or paired again.
    pub fn device_proven(&self, key: &str) -> bool {
        let c = self.db.locked();
        let row = c.query_row("SELECT proven FROM devices WHERE key = ?1", [key], |r| r.get::<_, i64>(0));
        logged("device proven", row.optional()).flatten().is_some_and(|p| p != 0)
    }

    /// Marks a device proven. `user`: the account whose request this device came from; the membership of that account (and
    /// no other membership of the person) is seated from now on (`memberships.seated_at`). None for a device that has no
    /// account of an invite (a bot guest's).
    pub fn set_device_proven(&self, key: &str, user: Option<&str>) -> Result<()> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        tx.execute("UPDATE devices SET proven = 1 WHERE key = ?1", [key])?;
        if let Some(user) = user {
            tx.execute(
                "UPDATE memberships SET seated_at = COALESCE(seated_at, ?3)
                 WHERE user_id = ?2 AND person_id = (SELECT person_id FROM devices WHERE key = ?1)",
                params![key, user, now_ms()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Whether this cloud account's membership was ever seated (`memberships.seated_at`).
    pub fn account_seated(&self, user: &str) -> bool {
        let c = self.db.locked();
        let found = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM memberships WHERE user_id = ?1 AND seated_at IS NOT NULL)",
            [user],
            |r| r.get::<_, bool>(0),
        );
        logged("account_seated", found).unwrap_or(false)
    }

    /// The cloud account a device was approved for, when the cloud said.
    #[cfg(test)]
    pub fn device_account(&self, key: &str) -> Option<String> {
        let c = self.db.locked();
        logged("device_account", c.query_row("SELECT account FROM devices WHERE key = ?1", [key], |r| r.get(0)))
            .flatten()
    }

    /// Test helper: records the account of a device without going through `put_device_for`.
    #[cfg(test)]
    pub fn set_device_account(&self, key: &str, user: Option<&str>) -> Result<()> {
        self.db.locked().execute("UPDATE devices SET account = ?2 WHERE key = ?1", params![key, user])?;
        Ok(())
    }

    /// Seats an unproven device that showed the invite's token: re-checks that the device, the membership of `user` for
    /// `invite` (and that the device was approved for that account, when the cloud said which) and the invite (not revoked) still stand, in the same step as the write, so a revoke (which sets the
    /// person's devices aside in its own transaction) is before it, and this finds nothing, or after it, and takes the
    /// result. False, and nothing written, when any of it no longer holds.
    pub fn seat_device(&self, key: &str, person: &str, invite: &str, user: &str) -> Result<bool> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let standing: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM devices WHERE key = ?1 AND person_id = ?2 AND proven = 0
                    AND (account IS NULL OR account = ?4))
                AND EXISTS(SELECT 1 FROM memberships WHERE person_id = ?2 AND invite_id = ?3 AND user_id = ?4)
                AND EXISTS(SELECT 1 FROM invites i WHERE i.invite_id = ?3 AND i.person_id = ?2 AND i.revoked_at IS NULL
                    -- C1: an invite made for one account seats that account only, while its contact is live and still in
                    -- the start the invite was made in. Checked here, in the transaction the seat is written in.
                    AND (i.for_user IS NULL OR (i.for_user = ?4 AND EXISTS(
                        SELECT 1 FROM pc_contacts c WHERE c.user_id = ?4 AND c.live = 1 AND c.base = i.made_base))))
                -- a person set aside under this id proves nothing, whatever the check outside said
                AND NOT EXISTS(SELECT 1 FROM suspended_devices WHERE person_id = ?2)
                AND NOT EXISTS(SELECT 1 FROM suspended_memberships WHERE person_id = ?2)",
            params![key, person, invite, user],
            |r| r.get(0),
        )?;
        if !standing {
            return Ok(false);
        }
        tx.execute("UPDATE devices SET proven = 1 WHERE key = ?1", [key])?;
        tx.execute(
            "UPDATE memberships SET seated_at = COALESCE(seated_at, ?4) WHERE person_id = ?1 AND invite_id = ?2 AND user_id = ?3",
            params![person, invite, user, now_ms()],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Whether the membership of `person` for `invite` was ever seated (`memberships.seated_at`): durable, so a member's
    /// device that is paired again (unproven for a moment) doesn't make them a first-time invitee.
    /// Only the tests read it today; package D (the "joined" line, bound invites) is its first caller, and drops the cfg.
    #[cfg(test)]
    pub fn membership_seated(&self, person: &str, invite: &str) -> bool {
        let c = self.db.locked();
        let found = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM memberships WHERE person_id = ?1 AND invite_id = ?2 AND seated_at IS NOT NULL)",
            params![person, invite],
            |r| r.get::<_, bool>(0),
        );
        logged("membership_seated", found).unwrap_or(false)
    }

    /// Removes a device with its push and Live Activity tickets; false when it wasn't there.
    pub fn remove_device(&self, key: &str) -> Result<bool> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let n = tx.execute("DELETE FROM devices WHERE key = ?1", [key])?;
        tx.execute("DELETE FROM push_tickets WHERE device_key = ?1", [key])?;
        tx.execute("DELETE FROM activity_tickets WHERE device_key = ?1", [key])?;
        tx.commit()?;
        Ok(n > 0)
    }

    /// The devices that belong to an invited person.
    pub fn devices_of(&self, person: &str) -> Result<Vec<Device>> {
        Ok(self.devices()?.into_iter().filter(|d| d.person_id.as_deref() == Some(person)).collect())
    }

    /// Extends an account device's lease (the cloud still lists its grant).
    pub fn set_lease(&self, key: &str, until: i64) -> Result<()> {
        let c = self.db.locked();
        c.execute("UPDATE devices SET lease_until = ?2 WHERE key = ?1", params![key, until])?;
        Ok(())
    }

    /// Points an account device at the grant the cloud lists for it now (an undo grants a revoked device again, under a new id).
    pub fn set_grant_id(&self, key: &str, grant_id: &str) -> Result<()> {
        let c = self.db.locked();
        c.execute("UPDATE devices SET grant_id = ?2 WHERE key = ?1", params![key, grant_id])?;
        Ok(())
    }

    pub fn touch_device(&self, key: &str) -> Result<()> {
        let c = self.db.locked();
        c.execute("UPDATE devices SET last_seen_at = ?2 WHERE key = ?1", params![key, now_ms()])?;
        Ok(())
    }

    pub fn add_push_ticket(
        &self,
        ticket: &str,
        device_key: &str,
        push_key: Option<&str>,
        ctx: Option<&str>,
        name: &str,
    ) -> Result<()> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        insert_push_ticket(&tx, ticket, device_key, push_key, ctx, name)?;
        tx.commit()?;
        Ok(())
    }

    /// A member's registration, both tickets at once. False, with nothing written, when the device row is no longer
    /// `person`'s (revoked while the call ran) or another device holds one of the tickets: a member must not move or
    /// overwrite someone else's row. Activity tickets count, because a dead ticket takes its activity rows with it.
    #[allow(clippy::too_many_arguments)]
    pub fn add_member_push_ticket(
        &self,
        person: &str,
        ticket: &str,
        voip: Option<&str>,
        device_key: &str,
        push_key: Option<&str>,
        ctx: Option<&str>,
        name: &str,
    ) -> Result<bool> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let theirs: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM devices WHERE key = ?1 AND person_id = ?2)",
            [device_key, person],
            |r| r.get(0),
        )?;
        if !theirs {
            return Ok(false);
        }
        for t in std::iter::once(ticket).chain(voip) {
            let held: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM push_tickets WHERE (ticket = ?1 OR voip_ticket = ?1) AND device_key != ?2)
                     OR EXISTS(SELECT 1 FROM activity_tickets WHERE ticket = ?1 AND device_key != ?2)",
                [t, device_key],
                |r| r.get(0),
            )?;
            if held {
                return Ok(false);
            }
        }
        insert_push_ticket(&tx, ticket, device_key, push_key, ctx, name)?;
        if let Some(voip) = voip {
            tx.execute("UPDATE push_tickets SET voip_ticket = ?2 WHERE device_key = ?1", [device_key, voip])?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Keeps the `PushKit` ticket for a device that has an alert ticket row (registered first).
    pub fn set_voip_ticket(&self, device_key: &str, voip_ticket: &str) -> Result<()> {
        let c = self.db.locked();
        c.execute("UPDATE push_tickets SET voip_ticket = ?2 WHERE device_key = ?1", [device_key, voip_ticket])?;
        Ok(())
    }

    /// Stops alerts and call pushes to a device (its notification switch is off); Live Activity tickets stay.
    pub fn remove_push_tickets(&self, device_key: &str) -> Result<()> {
        let c = self.db.locked();
        c.execute("DELETE FROM push_tickets WHERE device_key = ?1", [device_key])?;
        Ok(())
    }

    pub fn remove_push_ticket(&self, ticket: &str) -> Result<()> {
        let c = self.db.locked();
        // If the newest ticket for an identity is dead or superseded, do not fall back
        // to its older rows on the next delivery. A concurrently replaced ticket is untouched.
        c.execute(
            "DELETE FROM push_tickets WHERE device_key = (SELECT device_key FROM push_tickets WHERE ticket = ?1)
             AND rowid <= (SELECT rowid FROM push_tickets WHERE ticket = ?1)",
            [ticket],
        )?;
        c.execute("DELETE FROM activity_tickets WHERE ticket = ?1", [ticket])?;
        // A dead PushKit ticket is forgotten on its own: the alert ticket beside it still works.
        c.execute("UPDATE push_tickets SET voip_ticket = NULL WHERE voip_ticket = ?1", [ticket])?;
        Ok(())
    }

    pub fn push_tickets(&self) -> Vec<PushTicket> {
        let c = self.db.locked();
        let rows = c.prepare("SELECT ticket, push_key, ctx, device_key, voip_ticket FROM push_tickets WHERE rowid IN (SELECT MAX(rowid) FROM push_tickets GROUP BY device_key) ORDER BY rowid").and_then(|mut st| {
            st.query_map([], |r| Ok(PushTicket { ticket: r.get(0)?, push_key: r.get(1)?, ctx: r.get(2)?, device_key: r.get(3)?, voip_ticket: r.get(4)? }))?
                .collect::<rusqlite::Result<Vec<_>>>()
        });
        logged("push tickets", rows).unwrap_or_default()
    }

    pub fn add_activity_ticket(&self, ticket: &str, bot_id: &str, device_key: &str) -> Result<()> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        tx.execute("DELETE FROM activity_tickets WHERE device_key = ?1 AND bot_id = ?2", params![device_key, bot_id])?;
        tx.execute(
            "INSERT INTO activity_tickets(ticket, bot_id, device_key, created_at) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(ticket) DO UPDATE SET bot_id = ?2, device_key = ?3",
            params![ticket, bot_id, device_key, now_ms()],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn activity_tickets(&self, bot_id: &str) -> Vec<String> {
        let c = self.db.locked();
        let rows = c
            .prepare("SELECT ticket FROM activity_tickets WHERE bot_id = ?1 AND rowid IN (SELECT MAX(rowid) FROM activity_tickets GROUP BY bot_id, device_key)")
            .and_then(|mut st| st.query_map([bot_id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>());
        logged("activity tickets", rows).unwrap_or_default()
    }

    pub fn remove_activity_ticket(&self, bot_id: &str, device_key: &str) -> Result<()> {
        self.db.locked().execute(
            "DELETE FROM activity_tickets WHERE bot_id = ?1 AND device_key = ?2",
            params![bot_id, device_key],
        )?;
        Ok(())
    }

    /// Forgets a bot's Live Activity tickets (its activity ended); returns them.
    pub fn take_activity_tickets(&self, bot_id: &str) -> Vec<String> {
        let tickets = self.activity_tickets(bot_id);
        if let Err(error) = self.db.locked().execute("DELETE FROM activity_tickets WHERE bot_id = ?1", [bot_id]) {
            tracing::warn!(%error, bot = bot_id, "couldn't forget Live Activity tickets");
        }
        tickets
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::temp_store;

    #[test]
    fn removing_a_device_drops_its_tickets() {
        let s = temp_store();
        let d = Device {
            key: "dk1".into(),
            name: "Phone".into(),
            platform: "ios".into(),
            source: DeviceSource::Local,
            grant_id: None,
            scopes: vec![Scope::Control, Scope::Screen],
            lease_until: None,
            created_at: 1,
            last_seen_at: None,
            person_id: None,
        };
        s.put_device(&d).unwrap();
        s.put_device(&Device { key: "dk2".into(), ..d.clone() }).unwrap();
        s.add_push_ticket("t1", "dk1", Some("pk"), Some("local"), "Phone").unwrap();
        s.add_push_ticket("t2", "dk2", None, None, "Phone").unwrap();
        s.add_activity_ticket("a1", "b1", "dk1").unwrap();
        s.add_activity_ticket("a2", "b1", "dk2").unwrap();
        let got = s.device("dk1").unwrap();
        assert_eq!((got.source, got.scopes), (DeviceSource::Local, vec![Scope::Control, Scope::Screen]));

        assert!(s.remove_device("dk1").unwrap());
        assert!(!s.remove_device("dk1").unwrap());
        assert!(s.device("dk1").is_none());
        assert_eq!(s.push_tickets().iter().map(|t| t.ticket.as_str()).collect::<Vec<_>>(), ["t2"]);
        assert_eq!(s.activity_tickets("b1"), ["a2"]);
        assert_eq!(s.take_activity_tickets("b1"), ["a2"]);
        assert_eq!(s.activity_tickets("b1").len(), 0);
    }

    #[test]
    fn a_device_that_changes_hands_loses_its_tickets_and_its_proof() {
        let s = temp_store();
        let d = Device {
            key: "dk".into(),
            name: "Phone".into(),
            platform: "ios".into(),
            source: DeviceSource::Account,
            grant_id: Some("grt".into()),
            scopes: vec![Scope::Control],
            lease_until: None,
            created_at: 1,
            last_seen_at: None,
            person_id: Some("sam".into()),
        };
        s.put_device(&d).unwrap();
        assert!(!s.device_proven("dk"), "unproven when added");
        s.set_device_proven("dk", None).unwrap();
        assert!(s.device_proven("dk"));
        s.add_push_ticket("t", "dk", None, None, "Phone").unwrap();
        s.add_activity_ticket("a", "b1", "dk").unwrap();
        s.put_device(&Device { person_id: None, ..d }).unwrap();
        assert!(s.push_tickets().is_empty() && s.activity_tickets("b1").is_empty());
        assert!(!s.device_proven("dk"));
    }

    #[test]
    fn a_proven_device_seats_only_the_membership_of_the_account_that_asked() {
        use crate::store::Membership;
        let s = temp_store();
        let member = |id: &str, user: &str, person: &str| Membership {
            membership_id: id.into(),
            user_id: user.into(),
            person_id: person.into(),
            invite_id: format!("i_{id}"),
            created_at: 5,
        };
        // sam has two accounts (two memberships); ben has one.
        for m in [member("m1", "user_a", "sam"), member("m2", "user_b", "sam"), member("m3", "user_c", "ben")] {
            s.add_membership(&m).unwrap();
        }
        let phone = |key: &str, person: &str| Device {
            key: key.into(),
            name: "Phone".into(),
            platform: "ios".into(),
            source: DeviceSource::Account,
            grant_id: None,
            scopes: vec![Scope::Control],
            lease_until: None,
            created_at: 1,
            last_seen_at: None,
            person_id: Some(person.into()),
        };
        s.put_device(&phone("d1", "sam")).unwrap();
        s.put_device(&phone("d2", "ben")).unwrap();
        s.set_device_proven("d1", Some("user_a")).unwrap();
        assert!(s.membership_seated("sam", "i_m1"));
        assert!(!s.membership_seated("sam", "i_m2"), "the person's other account is not seated by this one");
        assert!(!s.membership_seated("ben", "i_m3"));
        // A device with no account to name proves itself and seats nobody.
        s.set_device_proven("d2", None).unwrap();
        assert!(s.device_proven("d2") && !s.membership_seated("ben", "i_m3"));
        // An account that isn't the person's seats nothing of theirs.
        s.set_device_proven("d2", Some("user_a")).unwrap();
        assert!(!s.membership_seated("ben", "i_m3"));
    }

    #[test]
    fn a_devices_account_is_written_with_it_and_survives_a_revoke_and_its_undo() {
        let s = temp_store();
        let d = Device {
            key: "d1".into(),
            name: "Phone".into(),
            platform: "ios".into(),
            source: DeviceSource::Account,
            grant_id: None,
            scopes: vec![Scope::Control],
            lease_until: None,
            created_at: 1,
            last_seen_at: None,
            person_id: Some("sam".into()),
        };
        s.put_device_for(&d, Some("user_a")).unwrap();
        assert_eq!(s.device_account("d1").as_deref(), Some("user_a"));
        s.suspend_person("sam").unwrap();
        assert!(s.device("d1").is_none());
        s.restore_person("sam").unwrap();
        assert_eq!(
            s.device_account("d1").as_deref(),
            Some("user_a"),
            "the undo gives the device back with its account"
        );
        s.put_device(&d).unwrap();
        assert_eq!(s.device_account("d1"), None, "a device put again without an account has none");
    }

    #[test]
    fn only_latest_ticket_is_used_before_an_existing_phone_reregisters() {
        let s = temp_store();
        s.db.locked().execute_batch(
            "INSERT INTO push_tickets(ticket, device_key, created_at) VALUES('old', 'phone', 1), ('new', 'phone', 2), ('other', 'phone2', 3);
             INSERT INTO activity_tickets(ticket, bot_id, device_key, created_at) VALUES('old-a', 'bot', 'phone', 1), ('new-a', 'bot', 'phone', 2);"
        ).unwrap();
        let tickets = s.push_tickets();
        assert_eq!(tickets.len(), 2);
        assert!(!tickets.iter().any(|ticket| ticket.ticket == "old"));
        assert_eq!(s.activity_tickets("bot"), ["new-a"]);
        s.remove_push_ticket("new").unwrap();
        assert_eq!(s.push_tickets().iter().map(|ticket| ticket.ticket.as_str()).collect::<Vec<_>>(), ["other"]);
    }

    #[test]
    fn a_voip_ticket_survives_the_alert_ticket_being_registered_again_and_dies_alone() {
        let s = temp_store();
        s.add_push_ticket("a1", "dk", None, None, "Phone").unwrap();
        assert_eq!(s.push_tickets()[0].voip_ticket, None);
        s.set_voip_ticket("dk", "v1").unwrap();
        s.add_push_ticket("a2", "dk", None, None, "Phone").unwrap();
        let t = &s.push_tickets()[0];
        assert_eq!((t.ticket.as_str(), t.voip_ticket.as_deref()), ("a2", Some("v1")));
        // A dead PushKit ticket is forgotten; the alert ticket stays.
        s.remove_push_ticket("v1").unwrap();
        let t = &s.push_tickets()[0];
        assert_eq!((t.ticket.as_str(), t.voip_ticket.as_deref()), ("a2", None));
        s.set_voip_ticket("dk", "v2").unwrap();
        s.remove_push_tickets("dk").unwrap();
        assert!(s.push_tickets().is_empty());
    }

    #[test]
    fn ending_one_phone_activity_preserves_other_bots_and_phones() {
        let s = temp_store();
        s.add_activity_ticket("one", "bot", "phone").unwrap();
        s.add_activity_ticket("two", "bot", "other-phone").unwrap();
        s.add_activity_ticket("three", "other-bot", "phone").unwrap();
        s.remove_activity_ticket("bot", "phone").unwrap();
        assert_eq!(s.activity_tickets("bot"), ["two"]);
        assert_eq!(s.activity_tickets("other-bot"), ["three"]);
        s.remove_activity_ticket("bot", "phone").unwrap();
        assert_eq!(s.activity_tickets("bot"), ["two"]);
    }

    #[test]
    fn registration_replaces_old_keys_and_activity_tokens_for_one_device_only() {
        let s = temp_store();
        s.add_push_ticket("old", "phone", None, Some("local"), "Phone").unwrap();
        s.add_push_ticket("other", "other-phone", Some("other-key"), Some("local"), "Other").unwrap();
        s.add_push_ticket("new", "phone", Some("new-key"), Some("local"), "Phone").unwrap();
        let tickets = s.push_tickets();
        assert_eq!(tickets.len(), 2);
        assert!(!tickets.iter().any(|t| t.ticket == "old"));
        assert_eq!(tickets.iter().find(|t| t.ticket == "new").unwrap().push_key.as_deref(), Some("new-key"));
        s.add_activity_ticket("old-activity", "bot", "phone").unwrap();
        s.add_activity_ticket("new-activity", "bot", "phone").unwrap();
        s.add_activity_ticket("other-bot", "bot2", "phone").unwrap();
        assert_eq!(s.activity_tickets("bot"), ["new-activity"]);
        s.remove_push_ticket("new-activity").unwrap();
        assert_eq!(s.activity_tickets("bot").len(), 0);
        assert_eq!(s.activity_tickets("bot2"), ["other-bot"]);
    }
}
