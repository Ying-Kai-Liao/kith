//! The bounded queue to one client. Routing only ever pushes, so a client that stops reading costs the others nothing:
//! past the bound it is dropped.

use crate::framing;
use std::collections::VecDeque;
use std::io::Write;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// How long a leaving client gets to read what is already queued for it.
const DRAIN: Duration = Duration::from_secs(5);

/// Why a client's connection ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gone {
    /// It closed its end, or the connection failed.
    Left,
    /// It asked with `Browser.close`.
    Closed,
    /// It stopped reading and its queue passed the bound.
    SlowReader,
    /// It sent something that is not a CDP command.
    Protocol,
    /// Chrome's pipe ended; every client gets this.
    ChromeGone(String),
}

impl std::fmt::Display for Gone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Left => f.write_str("the client left"),
            Self::Closed => f.write_str("the client closed the browser"),
            Self::SlowReader => f.write_str("the client stopped reading"),
            Self::Protocol => f.write_str("the client sent something that is not a CDP command"),
            Self::ChromeGone(why) => write!(f, "the browser is gone: {why}"),
        }
    }
}

type HangUp = Box<dyn FnOnce(&Gone) + Send>;

#[derive(Default)]
struct Queue {
    items: VecDeque<Vec<u8>>,
    bytes: usize,
    /// Set once: nothing more is queued.
    end: Option<Gone>,
    hang_up: Option<HangUp>,
    drained: bool,
}

pub(crate) struct Outbox {
    queue: Mutex<Queue>,
    wake: Condvar,
    max_messages: usize,
    max_bytes: usize,
}

impl Outbox {
    pub fn new(max_messages: usize, max_bytes: usize, hang_up: HangUp) -> Arc<Self> {
        let queue = Queue {
            hang_up: Some(hang_up),
            ..Queue::default()
        };
        Arc::new(Self {
            queue: Mutex::new(queue),
            wake: Condvar::new(),
            max_messages,
            max_bytes,
        })
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// False when the bound is passed: the queue is thrown away and the connection hung up. One message larger than
    /// the byte bound still goes to a client that has nothing waiting.
    pub fn push(self: &Arc<Self>, message: Vec<u8>) -> bool {
        let mut q = self.lock();
        if q.end.is_some() {
            return true;
        }
        let over = q.items.len() >= self.max_messages
            || (!q.items.is_empty() && q.bytes + message.len() > self.max_bytes);
        if over {
            q.end = Some(Gone::SlowReader);
            q.items.clear();
            q.bytes = 0;
            drop(q);
            self.wake.notify_all();
            // Now, not after the writer: it is blocked in a write to a peer that does not read.
            let me = Arc::clone(self);
            std::thread::spawn(move || me.hang_up());
            return false;
        }
        q.bytes += message.len();
        q.items.push_back(message);
        drop(q);
        self.wake.notify_all();
        true
    }

    /// No more messages: write what is queued, then hang up, or hang up anyway after [`DRAIN`].
    pub fn finish(self: &Arc<Self>, why: Gone) {
        let mut q = self.lock();
        if q.end.is_some() {
            return;
        }
        q.end = Some(why);
        drop(q);
        self.wake.notify_all();
        let me = Arc::clone(self);
        std::thread::spawn(move || {
            let q = me.lock();
            drop(me.wake.wait_timeout_while(q, DRAIN, |q| !q.drained));
            me.hang_up();
        });
    }

    /// The connection failed: nothing queued can reach it.
    pub fn fail(&self) {
        let mut q = self.lock();
        q.end.get_or_insert(Gone::Left);
        q.drained = true;
        drop(q);
        self.wake.notify_all();
        self.hang_up();
    }

    fn hang_up(&self) {
        let mut q = self.lock();
        let (hang_up, why) = (q.hang_up.take(), q.end.clone());
        drop(q);
        if let (Some(hang_up), Some(why)) = (hang_up, why) {
            hang_up(&why);
        }
    }

    /// The writer thread: returns when the queue has ended (true) or a write failed (false).
    pub fn drain(&self, w: &mut impl Write) -> bool {
        loop {
            let mut q = self.lock();
            while q.items.is_empty() && q.end.is_none() {
                q = self.wake.wait(q).unwrap_or_else(PoisonError::into_inner);
            }
            let Some(message) = q.items.pop_front() else {
                q.drained = true;
                drop(q);
                self.wake.notify_all();
                return true;
            };
            q.bytes -= message.len();
            drop(q);
            if framing::write(w, &message).is_err() {
                return false;
            }
        }
    }
}
