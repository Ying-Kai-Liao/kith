//! Devices of an invited person that are waiting for the owner's yes (guest onboarding D2, InviteWait.tla): the device
//! signed in, but not with the address the invite was sent to (or the host doesn't take that proof). It stays unproven,
//! so it still reaches nothing but `proveInvite`; this row is only what lets the owner's "Let them in" seat it.
//!
//! Every step that moves a device between waiting, member and gone is ONE transaction here, so a revoke (which sets
//! the person's devices aside in its own transaction, `suspend_person`) is either before it, and the step finds nothing,
//! or after it, and the revoke takes the result. That is the model's "re-check and seat in one locked step".

use super::{Membership, Store, logged};
use crate::LockExt;
use anyhow::Result;
use rusqlite::{OptionalExtension, Transaction, params};

/// One waiting device, with what the card says of whoever signed in (from their verified token, never the cloud's word).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wait {
    pub device_key: String,
    pub person_id: String,
    pub invite_id: String,
    pub user_id: String,
    pub email: Option<String>,
    pub provider: Option<String>,
    pub created_at: i64,
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<Wait> {
    Ok(Wait {
        device_key: r.get(0)?,
        person_id: r.get(1)?,
        invite_id: r.get(2)?,
        user_id: r.get(3)?,
        email: r.get(4)?,
        provider: r.get(5)?,
        created_at: r.get(6)?,
    })
}

/// What "Not now" did (see [`Store::wait_not_now`]).
#[derive(Debug, PartialEq, Eq)]
pub enum NotNow {
    /// A first-time invitee (their membership never had a device that proved): these memberships were removed here, and
    /// the waiting device with them; its cloud grant is to be given up.
    Person { gone: Vec<Membership>, grant_id: Option<String> },
    /// The card was made for the other case than the one the membership is in now: nothing was written, ask again.
    Changed,
    /// A new device of a seated member: only it went; its cloud grant is to be given up.
    Device { grant_id: Option<String> },
}

const COLS: &str = "device_key, person_id, invite_id, user_id, email, provider, created_at";

/// The device is an unproven one of `person`, their membership for `invite` is live for `user`, and the invite is not
/// revoked: what every seat and every wait needs to still hold.
fn standing(tx: &Transaction, key: &str, person: &str, invite: &str, user: &str) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM devices WHERE key = ?1 AND person_id = ?2 AND proven = 0)
            AND EXISTS(SELECT 1 FROM memberships WHERE person_id = ?2 AND invite_id = ?3 AND user_id = ?4)
            AND EXISTS(SELECT 1 FROM invites WHERE invite_id = ?3 AND person_id = ?2 AND revoked_at IS NULL)",
        params![key, person, invite, user],
        |r| r.get(0),
    )
}

impl Store {
    /// Marks an unproven device as waiting for the owner (a repeat refreshes it). False, and nothing written, when the
    /// device, the membership or the invite is no longer as it was (a revoke came first).
    pub fn wait_put(&self, w: &Wait) -> Result<bool> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        if !standing(&tx, &w.device_key, &w.person_id, &w.invite_id, &w.user_id)? {
            return Ok(false);
        }
        tx.execute(
            "INSERT OR REPLACE INTO invite_waits(device_key, person_id, invite_id, user_id, email, provider, created_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![w.device_key, w.person_id, w.invite_id, w.user_id, w.email, w.provider, w.created_at],
        )?;
        tx.commit()?;
        Ok(true)
    }

    pub fn wait_of(&self, device_key: &str) -> Option<Wait> {
        let c = self.db.locked();
        let found = c
            .query_row(&format!("SELECT {COLS} FROM invite_waits WHERE device_key = ?1"), [device_key], row)
            .optional();
        logged("wait_of", found).flatten()
    }

    /// Seats an unproven device (it shows the invite, or the owner said yes): re-checks that it, the membership and the
    /// invite still stand, in the same step as the write. `user` is the account whose membership it must be for.
    /// `must_wait`: only a device that is waiting (the owner's yes names a device that signed in and waited). False,
    /// and nothing written, when any of it no longer holds.
    pub fn seat_device(&self, key: &str, person: &str, invite: &str, user: &str, must_wait: bool) -> Result<bool> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        if !standing(&tx, key, person, invite, user)? {
            return Ok(false);
        }
        let waiting: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM invite_waits WHERE device_key = ?1 AND person_id = ?2 AND invite_id = ?3 AND user_id = ?4)",
            params![key, person, invite, user],
            |r| r.get(0),
        )?;
        if must_wait && !waiting {
            return Ok(false);
        }
        tx.execute("UPDATE devices SET proven = 1 WHERE key = ?1", [key])?;
        tx.execute(
            "UPDATE memberships SET seated_at = COALESCE(seated_at, ?4) WHERE person_id = ?1 AND invite_id = ?2 AND user_id = ?3",
            params![person, invite, user, super::now_ms()],
        )?;
        tx.execute("DELETE FROM invite_waits WHERE device_key = ?1", [key])?;
        tx.commit()?;
        Ok(true)
    }

    /// Whether the membership of `person` for `invite` has had a device that proved (`memberships.seated_at`): a waiting
    /// device of theirs is then a new device of a member, not a first-time invitee's. Durable: a member's device that is
    /// paired again (unproven for a moment) doesn't make them a first-time invitee.
    pub fn membership_seated(&self, person: &str, invite: &str) -> bool {
        let c = self.db.locked();
        let found = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM memberships WHERE person_id = ?1 AND invite_id = ?2 AND seated_at IS NOT NULL)",
            params![person, invite],
            |r| r.get::<_, bool>(0),
        );
        logged("membership_seated", found).unwrap_or(false)
    }

    /// "Not now", decided in one transaction by whether this membership is seated, and only if that is still what the
    /// card was made for (`expected_seated`; else [`NotNow::Changed`] and nothing is written):
    /// - seated: "not this device". Only it, its tickets and its waiting row go; the membership and the person's other
    ///   devices stay ([`NotNow::Device`], with the grant to give up in the cloud);
    /// - not seated (a first-time invitee): this membership goes HERE, in the same step (the cloud lags: if only the cloud's
    ///   copy ended, this host would go on honouring the old one and a re-prove would seat the device), with the
    ///   waiting rows of this invite and the card's device. A second account of the same person keeps its membership.
    ///
    /// None when `device_key` is not waiting for `invite` any more (nothing is written).
    pub fn wait_not_now(
        &self,
        device_key: &str,
        person: &str,
        invite: &str,
        expected_seated: bool,
    ) -> Result<Option<NotNow>> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let waiting: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM invite_waits WHERE device_key = ?1 AND person_id = ?2 AND invite_id = ?3)",
            params![device_key, person, invite],
            |r| r.get(0),
        )?;
        if !waiting {
            return Ok(None);
        }
        let seated: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM memberships WHERE person_id = ?1 AND invite_id = ?2 AND seated_at IS NOT NULL)",
            params![person, invite],
            |r| r.get(0),
        )?;
        if seated != expected_seated {
            return Ok(Some(NotNow::Changed));
        }
        let grant_id: Option<String> = tx
            .query_row("SELECT grant_id FROM devices WHERE key = ?1", [device_key], |r| r.get(0))
            .optional()?
            .flatten();
        tx.execute("DELETE FROM devices WHERE key = ?1", [device_key])?;
        tx.execute("DELETE FROM push_tickets WHERE device_key = ?1", [device_key])?;
        tx.execute("DELETE FROM activity_tickets WHERE device_key = ?1", [device_key])?;
        if seated {
            tx.execute("DELETE FROM invite_waits WHERE device_key = ?1", [device_key])?;
            tx.commit()?;
            return Ok(Some(NotNow::Device { grant_id }));
        }
        let gone: Vec<Membership> = {
            let mut st = tx.prepare(
                "SELECT membership_id, user_id, person_id, invite_id, created_at FROM memberships
                 WHERE person_id = ?1 AND invite_id = ?2",
            )?;
            st.query_map(params![person, invite], |r| {
                Ok(Membership {
                    membership_id: r.get(0)?,
                    user_id: r.get(1)?,
                    person_id: r.get(2)?,
                    invite_id: r.get(3)?,
                    created_at: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?
        };
        tx.execute("DELETE FROM memberships WHERE person_id = ?1 AND invite_id = ?2", params![person, invite])?;
        tx.execute("DELETE FROM invite_waits WHERE person_id = ?1 AND invite_id = ?2", params![person, invite])?;
        tx.commit()?;
        Ok(Some(NotNow::Person { gone, grant_id }))
    }

    /// The devices whose waiting still stands: the row is there, the device is still the person's and unproven, their
    /// membership for that account is live and the invite is not revoked. A card for any other device is stale.
    pub fn waits_standing(&self) -> Vec<String> {
        let c = self.db.locked();
        let found = c
            .prepare(
                "SELECT w.device_key FROM invite_waits w
                 WHERE EXISTS(SELECT 1 FROM devices d WHERE d.key = w.device_key AND d.person_id = w.person_id AND d.proven = 0)
                   AND EXISTS(SELECT 1 FROM memberships m WHERE m.person_id = w.person_id AND m.invite_id = w.invite_id
                              AND m.user_id = w.user_id)
                   AND EXISTS(SELECT 1 FROM invites i WHERE i.invite_id = w.invite_id AND i.person_id = w.person_id
                              AND i.revoked_at IS NULL)",
            )
            .and_then(|mut st| st.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>());
        logged("waits_standing", found).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::store::tests::temp_store;
    use crate::store::{Device, DeviceSource, Invite, Scope};

    fn store_with(person: &str, key: &str, proven: bool) -> Store {
        let s = temp_store();
        s.put_invite(&Invite {
            invite_id: "inv_1".into(),
            person_id: person.into(),
            token_hash: "h".into(),
            agents: std::collections::BTreeMap::default(),
            created_at: 1,
            expires_at: i64::MAX,
            used_at: Some(2),
            revoked_at: None,
        })
        .unwrap();
        s.add_membership(&Membership {
            membership_id: "mem_1".into(),
            user_id: "user_ben".into(),
            person_id: person.into(),
            invite_id: "inv_1".into(),
            created_at: 3,
        })
        .unwrap();
        s.put_device(&Device {
            key: key.into(),
            name: "phone".into(),
            platform: "ios".into(),
            source: DeviceSource::Account,
            grant_id: None,
            scopes: vec![Scope::Control],
            lease_until: None,
            created_at: 4,
            last_seen_at: None,
            person_id: Some(person.into()),
        })
        .unwrap();
        if proven {
            s.set_device_proven(key).unwrap();
        }
        s
    }

    fn wait(person: &str, key: &str) -> Wait {
        Wait {
            device_key: key.into(),
            person_id: person.into(),
            invite_id: "inv_1".into(),
            user_id: "user_ben".into(),
            email: Some("ben@x.co".into()),
            provider: None,
            created_at: 5,
        }
    }

    #[test]
    fn a_wait_needs_an_unproven_device_a_live_membership_and_an_invite_not_revoked() {
        let s = store_with("ben", "d1", false);
        assert!(s.wait_put(&wait("ben", "d1")).unwrap());
        assert!(!s.wait_put(&wait("ben", "nope")).unwrap(), "a device that isn't theirs");
        let proven = store_with("ben", "d1", true);
        assert!(!proven.wait_put(&wait("ben", "d1")).unwrap(), "a proven device has nothing to wait for");
        s.suspend_person("ben").unwrap();
        assert!(!s.wait_put(&wait("ben", "d1")).unwrap(), "after a revoke");
    }

    #[test]
    fn a_revoked_invite_waits_and_seats_nobody() {
        let s = temp_store();
        s.put_invite(&Invite {
            invite_id: "inv_1".into(),
            person_id: "ben".into(),
            token_hash: "h".into(),
            agents: std::collections::BTreeMap::default(),
            created_at: 1,
            expires_at: i64::MAX,
            used_at: None,
            revoked_at: Some(9),
        })
        .unwrap();
        s.add_membership(&Membership {
            membership_id: "mem_1".into(),
            user_id: "user_ben".into(),
            person_id: "ben".into(),
            invite_id: "inv_1".into(),
            created_at: 3,
        })
        .unwrap();
        s.put_device(&Device {
            key: "d1".into(),
            name: "phone".into(),
            platform: "ios".into(),
            source: DeviceSource::Account,
            grant_id: None,
            scopes: vec![Scope::Control],
            lease_until: None,
            created_at: 4,
            last_seen_at: None,
            person_id: Some("ben".into()),
        })
        .unwrap();
        assert!(!s.wait_put(&wait("ben", "d1")).unwrap());
        assert!(!s.seat_device("d1", "ben", "inv_1", "user_ben", false).unwrap());
        assert!(!s.device_proven("d1"));
    }

    #[test]
    fn a_revoke_takes_the_waiting_mark_and_an_undo_does_not_give_it_back() {
        let s = store_with("ben", "d1", false);
        s.wait_put(&wait("ben", "d1")).unwrap();
        s.suspend_person("ben").unwrap();
        assert!(s.wait_of("d1").is_none());
        s.restore_person("ben").unwrap();
        assert!(s.wait_of("d1").is_none(), "undo brings the device back unproven, not waiting");
        assert!(!s.device_proven("d1"));
        assert!(
            !s.seat_device("d1", "ben", "inv_1", "user_ben", true).unwrap(),
            "no yes for a stay it wasn't asked in"
        );
    }

    #[test]
    fn the_owners_yes_seats_only_a_waiting_device() {
        let s = store_with("ben", "d1", false);
        assert!(!s.seat_device("d1", "ben", "inv_1", "user_ben", true).unwrap(), "not waiting yet");
        s.wait_put(&wait("ben", "d1")).unwrap();
        assert!(s.seat_device("d1", "ben", "inv_1", "user_ben", true).unwrap());
        assert!(s.device_proven("d1"));
        assert!(s.wait_of("d1").is_none());
    }

    #[test]
    fn not_now_removes_the_membership_here_and_nothing_seats_after_it() {
        let s = store_with("ben", "d1", false);
        s.wait_put(&wait("ben", "d1")).unwrap();
        let Some(NotNow::Person { gone, .. }) = s.wait_not_now("d1", "ben", "inv_1", false).unwrap() else {
            panic!("a first-time invitee")
        };
        assert_eq!(gone.len(), 1);
        assert_eq!(s.memberships().unwrap(), []);
        assert!(!s.seat_device("d1", "ben", "inv_1", "user_ben", false).unwrap(), "a matched proof after Not now");
        assert!(!s.wait_put(&wait("ben", "d1")).unwrap(), "a new card after Not now");
        assert!(s.wait_not_now("d1", "ben", "inv_1", false).unwrap().is_none(), "answered once");
    }

    #[test]
    fn not_now_on_a_new_device_of_a_seated_member_removes_only_that_device() {
        let s = store_with("ben", "d1", true);
        s.put_device(&Device {
            key: "d2".into(),
            name: "ipad".into(),
            platform: "ios".into(),
            source: DeviceSource::Account,
            grant_id: Some("grt_d2".into()),
            scopes: vec![Scope::Control],
            lease_until: None,
            created_at: 5,
            last_seen_at: None,
            person_id: Some("ben".into()),
        })
        .unwrap();
        // d1 was proven by `set_device_proven`, which seats the membership.
        assert!(s.membership_seated("ben", "inv_1"));
        s.wait_put(&wait("ben", "d2")).unwrap();
        assert_eq!(
            s.wait_not_now("d2", "ben", "inv_1", false).unwrap(),
            Some(NotNow::Changed),
            "the card was for a first-time invitee"
        );
        assert_eq!(
            s.wait_not_now("d2", "ben", "inv_1", true).unwrap(),
            Some(NotNow::Device { grant_id: Some("grt_d2".into()) })
        );
        assert!(s.device("d2").is_none() && s.wait_of("d2").is_none());
        assert!(s.device_proven("d1"), "his seated device stays");
        assert_eq!(s.memberships().unwrap().len(), 1, "and so does his membership");
    }

    #[test]
    fn a_device_that_is_paired_again_stops_waiting() {
        let s = store_with("ben", "d1", false);
        s.wait_put(&wait("ben", "d1")).unwrap();
        assert!(s.remove_device("d1").unwrap());
        assert!(s.wait_of("d1").is_none());
    }
}
