//! The goal lock (T6.4): every write of a goal (a verb, a delivery, Kai's Stop, later the sweep and a person's join) holds it,
//! so a pass that read "quiet" can't commit after a Stop. One lock per goal id, held across the awaits of its write.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

// Lock order, everywhere: the goal lock, then the membership lock (`chat::group::membership_lock`), then the emit lock.
// The map keeps one small entry per goal (and one per room for a goal's opening): goals are few, so it is not pruned.
static LOCKS: LazyLock<Mutex<HashMap<String, Arc<AsyncMutex<()>>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Takes the lock of `goal`, waiting for whoever holds it.
pub async fn lock(goal: &str) -> OwnedMutexGuard<()> {
    let entry = {
        let mut all = LOCKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        all.entry(goal.to_owned()).or_default().clone()
    };
    entry.lock_owned().await
}
