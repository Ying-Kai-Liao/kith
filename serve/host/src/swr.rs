//! A read that shells out to a kith command and takes seconds (`kith cost usage`, one `kith <agent> --accounts-json` per
//! agent) must not run again for every client that asks: the You page asks for it on every visit and the apps ask at once.
//! The answer is kept; an old one is handed out at once while one refresh runs in the background (stale-while-revalidate),
//! and a cold read is done once however many ask together.

use anyhow::Result;
use serde_json::Value;
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

type Slot = Arc<tokio::sync::Mutex<()>>;

pub struct Swr {
    /// An answer this young is handed out as it is.
    fresh: Duration,
    /// One older than `fresh` but younger than this is handed out too, with a read behind it; an older one (the Mac slept)
    /// is not shown: the caller waits for a read.
    max: Duration,
    /// Tests of the callers read for real each time; the cache's own tests turn this on.
    on: bool,
    kept: Mutex<HashMap<String, (Instant, Value)>>,
    /// Held by whoever is reading `key` now, so a second asker waits for that read or leaves it to run.
    reading: Mutex<HashMap<String, Slot>>,
}

impl Swr {
    pub fn new(fresh: Duration, max: Duration) -> Self {
        Self::with(fresh, max, !cfg!(test))
    }

    fn with(fresh: Duration, max: Duration, on: bool) -> Self {
        Self { fresh, max, on, kept: Mutex::new(HashMap::new()), reading: Mutex::new(HashMap::new()) }
    }

    fn kept(&self, key: &str) -> Option<(Instant, Value)> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner).get(key).cloned()
    }

    fn slot(&self, key: &str) -> Slot {
        self.reading.lock().unwrap_or_else(PoisonError::into_inner).entry(key.to_owned()).or_default().clone()
    }

    /// Keeps `value` as the newest answer for `key` (a write that answered with the fresh read).
    pub fn put(&self, key: &str, value: &Value) {
        if self.on {
            let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
            kept.insert(key.to_owned(), (Instant::now(), value.clone()));
        }
    }

    /// The answer for `key`. `force` always reads (and keeps the result); an answer older than `fresh` is returned at once
    /// and read again behind the caller. A read that fails is never kept: a cold caller gets the error, a background one
    /// leaves the old answer in place.
    pub async fn get<F, Fut>(&'static self, key: &str, force: bool, load: F) -> Result<Value>
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Value>> + Send + 'static,
    {
        if !self.on {
            return load().await;
        }
        if !force && let Some((at, value)) = self.kept(key).filter(|(at, _)| at.elapsed() < self.max) {
            if at.elapsed() >= self.fresh {
                let (slot, key) = (self.slot(key), key.to_owned());
                tokio::spawn(async move {
                    // Someone is already reading it: that read serves the next asker.
                    let Ok(_held) = slot.try_lock() else { return };
                    if let Ok(value) = load().await {
                        self.put(&key, &value);
                    }
                });
            }
            return Ok(value);
        }
        let asked = Instant::now();
        let slot = self.slot(key);
        let _held = slot.lock().await;
        // Read while this one waited: its answer is good for this one too (a forced read wants one begun after it asked).
        if let Some((at, value)) = self.kept(key)
            && at >= asked
        {
            return Ok(value);
        }
        let value = load().await?;
        self.put(key, &value);
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::LazyLock;
    use std::sync::atomic::{AtomicUsize, Ordering};

    type Load = std::pin::Pin<Box<dyn Future<Output = Result<Value>> + Send>>;

    fn counted(n: &'static AtomicUsize, delay: u64) -> impl Fn() -> Load {
        move || {
            Box::pin(async move {
                tokio::time::sleep(Duration::from_millis(delay)).await;
                Ok(json!(n.fetch_add(1, Ordering::SeqCst) + 1))
            })
        }
    }

    #[tokio::test]
    async fn asking_together_reads_once_and_a_young_answer_is_kept() {
        static S: LazyLock<Swr> = LazyLock::new(|| Swr::with(Duration::from_secs(60), Duration::from_secs(600), true));
        static N: AtomicUsize = AtomicUsize::new(0);
        let s: &'static Swr = &S;
        let all = futures::future::join_all((0..8).map(|_| s.get("k", false, counted(&N, 50)))).await;
        assert!(all.iter().all(|r| r.as_ref().unwrap() == &json!(1)));
        let began = Instant::now();
        assert_eq!(s.get("k", false, counted(&N, 50)).await.unwrap(), json!(1));
        // A hit is a map read, not a wait for the 50 ms load.
        assert!(began.elapsed() < Duration::from_millis(20), "{:?}", began.elapsed());
        assert_eq!(N.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn an_old_answer_is_returned_at_once_and_the_next_one_is_new() {
        static S: LazyLock<Swr> = LazyLock::new(|| Swr::with(Duration::ZERO, Duration::from_secs(600), true));
        static N: AtomicUsize = AtomicUsize::new(0);
        let s: &'static Swr = &S;
        assert_eq!(s.get("k", false, counted(&N, 0)).await.unwrap(), json!(1));
        // Stale: the old value now, one background read behind it (two askers start one).
        let (a, b) = tokio::join!(s.get("k", false, counted(&N, 80)), s.get("k", false, counted(&N, 80)));
        assert_eq!((a.unwrap(), b.unwrap()), (json!(1), json!(1)));
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(N.load(Ordering::SeqCst), 2);
        assert_eq!(s.kept("k").unwrap().1, json!(2));
    }

    #[tokio::test]
    async fn an_answer_past_the_max_age_is_read_again_before_it_is_shown() {
        static S: LazyLock<Swr> = LazyLock::new(|| Swr::with(Duration::ZERO, Duration::from_millis(100), true));
        static N: AtomicUsize = AtomicUsize::new(0);
        let s: &'static Swr = &S;
        assert_eq!(s.get("k", false, counted(&N, 0)).await.unwrap(), json!(1));
        tokio::time::sleep(Duration::from_millis(150)).await;
        // Too old to show: this one waits for a read (and the waiting ones share it).
        let (a, b) = tokio::join!(s.get("k", false, counted(&N, 50)), s.get("k", false, counted(&N, 50)));
        assert_eq!((a.unwrap(), b.unwrap()), (json!(2), json!(2)));
        assert_eq!(N.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn force_and_put_replace_the_answer_and_a_failure_is_not_kept() {
        static S: LazyLock<Swr> = LazyLock::new(|| Swr::with(Duration::from_secs(60), Duration::from_secs(600), true));
        static N: AtomicUsize = AtomicUsize::new(0);
        let s: &'static Swr = &S;
        assert_eq!(s.get("k", false, counted(&N, 0)).await.unwrap(), json!(1));
        assert_eq!(s.get("k", true, counted(&N, 0)).await.unwrap(), json!(2));
        s.put("k", &json!("written"));
        assert_eq!(s.get("k", false, counted(&N, 0)).await.unwrap(), json!("written"));
        let failing = || async { Err::<Value, _>(anyhow::anyhow!("down")) };
        assert!(s.get("other", false, failing).await.is_err());
        assert!(s.kept("other").is_none());
    }
}
