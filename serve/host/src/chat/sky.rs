//! `sky`: which of eight drawn pictures a person without a photo gets. It comes from their Kith account, so the name
//! step, a one-to-one chat and every group draw the same one. Read each time, stored nowhere; the account never leaves.
//! Someone removed from the computer loses their binding, so an old line of theirs can lose or change it.

use crate::store::Store;

/// FNV-1a, 32 bit, of the account id's UTF-8, modulo 8. The apps compute the same where only they know the account.
fn of_account(account: &str) -> u8 {
    let hash = account.bytes().fold(0x811c_9dc5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    (hash % 8) as u8
}

/// The person known by `ids` (current first), looked up under every id they have been seen with. `None` when this
/// computer knows no account for them.
pub fn of(store: &Store, ids: &[String]) -> Option<u8> {
    let mut all = ids.to_vec();
    for alias in ids.iter().flat_map(|i| store.person_aliases(i)) {
        if !all.contains(&alias) {
            all.push(alias);
        }
    }
    store.account_of(&all).map(|account| of_account(&account))
}

/// The pinned owner's.
pub fn owners(store: &Store) -> Option<u8> {
    crate::remote::owner::pinned_id(store).map(|account| of_account(&account))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::store::Membership;

    #[test]
    fn the_apps_and_the_host_agree_on_these() {
        for (account, sky) in
            [("user_owner", 2), ("user_ines", 0), ("user_sam", 6), ("user_ann", 6), ("user_callum", 1)]
        {
            assert_eq!(of_account(account), sky, "{account}");
        }
    }

    #[test]
    fn the_account_is_the_live_memberships_then_the_paused_ones_then_who_they_were_made_for() {
        let dir = std::env::temp_dir().join(format!("kith-sky-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let ids = |p: &str| vec![p.to_owned()];
        store.put_person("sam", "Sam").unwrap();
        assert_eq!(of(&store, &ids("sam")), None, "no account yet");
        store.set_person_binding("sam", "user_ines", 0).unwrap();
        assert_eq!(of(&store, &ids("sam")), Some(0), "made for an account");
        // Two memberships: the first by membership id, as the photo takes it.
        for (membership, user) in [("mem_b", "user_callum"), ("mem_a", "user_sam")] {
            let row = Membership {
                membership_id: membership.into(),
                user_id: user.into(),
                person_id: "sam".into(),
                invite_id: "inv".into(),
                created_at: 1,
            };
            store.add_membership(&row).unwrap();
        }
        assert_eq!(of(&store, &ids("sam")), Some(6));
        store.suspend_person("sam").unwrap();
        assert_eq!(of(&store, &ids("sam")), Some(6), "paused");
        // Renamed: found under a former id, asked by the new one.
        store.person_key(&["samuel".to_owned(), "sam".to_owned()]);
        assert_eq!(of(&store, &ids("samuel")), Some(6));
        assert_eq!(owners(&store), None, "an owner without an account");
        std::fs::remove_dir_all(&dir).ok();
    }
}
