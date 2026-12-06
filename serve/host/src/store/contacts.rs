//! The cloud's contacts of this computer's owner, as last pulled (`pc_contacts`), and the contact epoch an account's
//! binding was made under (`memberships.contact_epoch`). Phase 4a (designs/2026-11-24-app-to-design/phase4a-build §4.1):
//! a contact that ended is a revoke this Mac applies before its sync lease renews, and a lend is good only while the
//! binding's epoch is at least the live contact's base.

use super::{Membership, Store, logged, now_ms};
use crate::LockExt;
use anyhow::Result;
use kith_wire::cloud::HostContact;
use rusqlite::{OptionalExtension, params};

/// One contact of the owner with another account, as `GET /v1/host/state` last listed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcContact {
    /// The other account.
    pub user_id: String,
    pub contact_id: String,
    pub epoch: i64,
    pub base: i64,
    pub live: bool,
    /// The pause generation a pause or resume names; 0 from a cloud that doesn't send it.
    pub pgen: i64,
    pub ended_by: Option<String>,
    pub pulled_at: i64,
    /// Who ended it, as the cloud said: `owner` (the owner's account, from any app), `other` or `system`. None while live,
    /// and from a cloud that doesn't say (a legacy contact: the owner's when `mine`). `ended_by` is not this: a Mac's
    /// Remove reads `computer:<id>` and either side's app Remove reads `owner:<uid>`.
    pub ender: Option<String>,
    /// The owner invited this account (`HostContact::mine`); true when the cloud doesn't say. Read from the person-chat
    /// meta, not the row: [`Store::all_contacts`] and [`Store::contact_of_user`] fill it.
    pub mine: bool,
}

const COLS: &str = "user_id, contact_id, epoch, base, live, pgen, ended_by, pulled_at, ender";

fn ender_of(h: &HostContact) -> Option<&'static str> {
    use kith_wire::cloud::ContactEnder;
    h.ender.map(|e| match e {
        ContactEnder::Owner => "owner",
        ContactEnder::System => "system",
        ContactEnder::Other => "other",
    })
}

fn row_contact(r: &rusqlite::Row) -> rusqlite::Result<PcContact> {
    Ok(PcContact {
        user_id: r.get(0)?,
        contact_id: r.get(1)?,
        epoch: r.get(2)?,
        base: r.get(3)?,
        live: r.get::<_, i64>(4)? != 0,
        pgen: r.get(5)?,
        ended_by: r.get(6)?,
        pulled_at: r.get(7)?,
        ender: r.get(8)?,
        mine: true,
    })
}

impl Store {
    /// Makes the mirror what the cloud listed: a contact it no longer lists goes, the rest are written, in one step.
    pub fn put_contacts(&self, listed: &[HostContact]) -> Result<()> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let now = now_ms();
        let mut kept = Vec::with_capacity(listed.len());
        for h in listed {
            kept.push(h.user_id.as_str());
            tx.execute(
                &format!(
                    "INSERT INTO pc_contacts({COLS}) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                     ON CONFLICT(user_id) DO UPDATE SET contact_id = ?2, epoch = ?3, base = ?4, live = ?5, pgen = ?6,
                        ended_by = ?7, pulled_at = ?8, ender = ?9"
                ),
                params![
                    h.user_id,
                    h.contact_id,
                    h.epoch,
                    h.base,
                    h.live,
                    h.pgen.unwrap_or(0),
                    h.ended_by,
                    now,
                    ender_of(h)
                ],
            )?;
        }
        let stored: Vec<String> = {
            let mut st = tx.prepare("SELECT user_id FROM pc_contacts")?;
            st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        for gone in stored.iter().filter(|u| !kept.contains(&u.as_str())) {
            tx.execute("DELETE FROM pc_contacts WHERE user_id = ?1", [gone])?;
        }
        Self::put_meta(&tx, listed)?;
        tx.commit()?;
        Ok(())
    }

    /// Every contact row, `mine` still true: [`Store::all_contacts`] reads it from the meta.
    pub(super) fn pc_contacts_rows(&self) -> Result<Vec<PcContact>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!("SELECT {COLS} FROM pc_contacts ORDER BY pulled_at, contact_id"))?;
        Ok(st.query_map([], row_contact)?.collect::<rusqlite::Result<_>>()?)
    }

    #[cfg(test)]
    pub fn contacts(&self) -> Result<Vec<PcContact>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!("SELECT {COLS} FROM pc_contacts ORDER BY user_id"))?;
        Ok(st.query_map([], row_contact)?.collect::<rusqlite::Result<_>>()?)
    }

    /// The contact with the account `user_id`, None when the cloud listed none (an older cloud, or never accepted).
    pub fn contact_of_user(&self, user_id: &str) -> Option<PcContact> {
        let c = self.db.locked();
        let row = c
            .query_row(&format!("SELECT {COLS} FROM pc_contacts WHERE user_id = ?1"), [user_id], row_contact)
            .optional();
        drop(c);
        let mut found = logged("contact", row).flatten()?;
        found.mine = self.contact_meta(&found.contact_id).mine;
        Some(found)
    }

    /// (A `live = false` answer is taken as the owner's end even when it is an `alreadyEnded` the other side made: harmless,
    /// the cloud refuses that undo, and the next pull writes the real ender.)
    ///
    /// What the cloud said a change left the contact as (its answer to a pause, resume, remove or undo), so the next
    /// request of this Mac names the generation it now stands at without waiting for a pull. A later pull overwrites it.
    pub fn note_contact_answer(&self, user_id: &str, epoch: Option<i64>, live: Option<bool>, pgen: Option<i64>) {
        let done = self.db.locked().execute(
            "UPDATE pc_contacts SET epoch = COALESCE(?2, epoch), live = COALESCE(?3, live), pgen = COALESCE(?4, pgen),
                ender = CASE WHEN ?3 = 0 THEN 'owner' WHEN ?3 = 1 THEN NULL ELSE ender END
             WHERE user_id = ?1",
            params![user_id, epoch, live, pgen],
        );
        if let Err(error) = done {
            tracing::warn!(%error, "couldn't note the cloud's answer about a contact");
        }
    }

    /// The contact epoch this binding was made under; None for one from before contacts.
    #[cfg(test)]
    pub fn membership_epoch(&self, membership_id: &str) -> Result<Option<i64>> {
        let c = self.db.locked();
        Ok(c.query_row("SELECT contact_epoch FROM memberships WHERE membership_id = ?1", [membership_id], |r| r.get(0))
            .optional()?
            .flatten())
    }

    /// Stamps every binding that has no epoch with its contact's current one: a new binding, and one made before
    /// contacts (taken as current at its first sync, never ended for lacking a stamp). A binding whose account has no
    /// contact row (an older cloud) is left as it is. Returns how many it stamped.
    pub fn stamp_memberships(&self) -> Result<usize> {
        Ok(self.db.locked().execute(
            "UPDATE memberships SET contact_epoch = (SELECT epoch FROM pc_contacts c WHERE c.user_id = memberships.user_id)
             WHERE contact_epoch IS NULL AND user_id IN (SELECT user_id FROM pc_contacts)",
            [],
        )?)
    }

    /// Bindings made under an epoch before the base of their account's live contact: lends of an earlier start, which a
    /// fresh start of the contact ended.
    pub fn memberships_below_base(&self) -> Result<Vec<Membership>> {
        let c = self.db.locked();
        let mut st = c.prepare(
            "SELECT m.membership_id, m.user_id, m.person_id, m.invite_id, m.created_at FROM memberships m
             JOIN pc_contacts c ON c.user_id = m.user_id
             WHERE c.live = 1 AND m.contact_epoch IS NOT NULL AND m.contact_epoch < c.base ORDER BY m.created_at",
        )?;
        Ok(st
            .query_map([], |r| {
                Ok(Membership {
                    membership_id: r.get(0)?,
                    user_id: r.get(1)?,
                    person_id: r.get(2)?,
                    invite_id: r.get(3)?,
                    created_at: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::store::tests::temp_store;

    fn listed(user: &str, epoch: i64, base: i64, live: bool) -> HostContact {
        HostContact {
            user_id: user.into(),
            contact_id: format!("ct_{user}"),
            epoch,
            base,
            live,
            pgen: Some(2),
            ended_by: (!live).then(|| "owner:user_owner".to_owned()),
            ..Default::default()
        }
    }

    fn member(id: &str, user: &str) -> Membership {
        Membership {
            membership_id: id.into(),
            user_id: user.into(),
            person_id: "sam".into(),
            invite_id: "i".into(),
            created_at: 1,
        }
    }

    #[test]
    fn the_mirror_is_what_the_cloud_listed_last() {
        let s = temp_store();
        s.put_contacts(&[listed("user_a", 1, 1, true), listed("user_b", 2, 1, false)]).unwrap();
        assert_eq!(s.contact_of_user("user_b").unwrap().ended_by.as_deref(), Some("owner:user_owner"));
        s.put_contacts(&[listed("user_a", 3, 1, true)]).unwrap();
        assert_eq!(s.contact_of_user("user_a").unwrap().epoch, 3);
        assert!(s.contact_of_user("user_b").is_none(), "a contact the cloud stopped listing goes");
        s.note_contact_answer("user_a", Some(4), Some(false), None);
        let a = s.contact_of_user("user_a").unwrap();
        assert_eq!((a.epoch, a.live, a.pgen), (4, false, 2), "an answer without a field keeps what was there");
    }

    #[test]
    fn a_binding_is_stamped_once_with_its_contacts_epoch_and_one_below_the_base_is_found() {
        let s = temp_store();
        s.add_membership(&member("m1", "user_a")).unwrap();
        s.add_membership(&member("m2", "user_nocontact")).unwrap();
        assert_eq!(s.stamp_memberships().unwrap(), 0, "no contact rows yet: nothing to stamp with");
        s.put_contacts(&[listed("user_a", 2, 1, true)]).unwrap();
        assert_eq!(s.stamp_memberships().unwrap(), 1);
        assert_eq!(s.membership_epoch("m1").unwrap(), Some(2));
        assert_eq!(s.membership_epoch("m2").unwrap(), None, "no contact row: today's behaviour");
        // The contact comes back at a later epoch (an undo keeps the base): the binding stays good.
        s.put_contacts(&[listed("user_a", 3, 1, true)]).unwrap();
        assert_eq!(s.stamp_memberships().unwrap(), 0, "an existing stamp is never moved");
        assert_eq!(s.memberships_below_base().unwrap(), vec![]);
        // A fresh start moves the base past the binding's epoch.
        s.put_contacts(&[listed("user_a", 3, 3, true)]).unwrap();
        let below = s.memberships_below_base().unwrap();
        assert_eq!(below.len(), 1);
        assert_eq!(below[0].membership_id, "m1");
    }

    #[test]
    fn the_stamp_survives_a_revoke_and_its_undo() {
        let s = temp_store();
        s.put_contacts(&[listed("user_a", 2, 1, true)]).unwrap();
        s.add_membership(&member("m1", "user_a")).unwrap();
        s.stamp_memberships().unwrap();
        s.suspend_person("sam").unwrap();
        s.restore_person("sam").unwrap();
        assert_eq!(s.membership_epoch("m1").unwrap(), Some(2), "undo gives the binding back as it was");
    }
}
