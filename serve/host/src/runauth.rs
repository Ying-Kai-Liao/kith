//! Who is asking, for a run that is not the owner's.
//!
//! An invited person's (or a bot guest's) agent run holds `KITH_RUN_TOKEN`, a random per-run secret the host issues
//! at launch and keeps only in memory, bound to the person, agent and room it was issued for. `kith recall` inside
//! such a run does not read the memory index and does not believe `KITH_PERSON` (an env var the run can change);
//! it asks the host over a unix socket (`KITH_RUN_SOCKET`) with the token. The host runs the kernel's own
//! `kith recall` as the identity the token names, so forging the env var gains nothing.
//!
//! One request per connection: a JSON line `{"token", "method": "recall", "args": [..]}`, answered by one JSON line
//! `{"ok": true, "stdout", "stderr", "code"}` or `{"ok": false, "error"}`.
//!
//! A second method, `requestPermission` (`{"token", "method": "requestPermission", "tool", "input"}`), is the host half of
//! Claude Code's `--permission-prompt-tool`: the run asks the host whether it may do something its limits would refuse,
//! the host makes a card for the approver (see `cards`) and answers `{"ok": true, "behavior": "allow"|"deny", "message"}`
//! after a short live window. It is open to a guest's token and to an owner token (`TokenScope::OwnerAsk`), which
//! carries no recall audience at all: `recall` with it is refused.
//!
//! Two more methods belong to the guest sandbox's way out (F11 step 2b, `cards::access`): `requestAccess` (`{"token",
//! "method": "requestAccess", "kind": "path"|"domain", "target", "reason"}`) makes an escape card and answers at once
//! `{"ok": true, "carded": true, "message"}` or `{"ok": false, "error"}`; `consumeAccess` (`{"token", "method"}`) is the
//! kernel's call at a guest run's launch and returns `{"ok": true, "grants": {"read", "write", "domains"}}`, once per run.
//! Both are for a guest token only.
//!
//! `requestSecret` (`{"token", "method": "requestSecret", "service", "purpose"}`) is the owner run's way to ask for a
//! service's key (`cards::secret`): it makes a card in the owner's chat and answers at once `{"ok": true, "carded":
//! true, "message"}` or `{"ok": false, "error"}`. An owner token only (`TokenScope::OwnerAsk`); a guest's is "not authorized", but a room's run is told why
//! ([`room_secret_refusal`]).
//!
//! `requestConnection` (`{"token", "method": "requestConnection", "service", "why"}`) is the `request_connection` permit tool: the
//! owner run asks the owner to connect an app (`cards::connect`), a one-tap card in the owner's chat, and the answer is at
//! once `{"ok": true, "carded": true|false, "message"}` or `{"ok": false, "error"}`. An owner token only, and not a room's: any
//! other run is told "ask the owner to connect it" and gets no card.
//!
//! `feedPost` (`{"token", "method": "feedPost", "kind", "title", "line"?, "file"? | "url"? | "number"? | "blocks"?, "fold"?, "pr"?}`)
//! is the owner run's `feed_post` tool: one card on the owner's Feed (`feed::agent_post`). An owner token, or a room person's (a group room turn with people in it, `is_room_run`); the
//! author is the token's agent and the chat comes from its session, neither from the request. On a topic (a post with a
//! `fold`) it may also carry `basis` (the `contentRev` the run read: an older one is refused) and `until` (when the topic
//! ends by itself). `feedTopics` (`{"token", "method": "feedTopics"}`) lists the token's agent's own topics and `feedEnd`
//! (`{"token", "method": "feedEnd", "topic"}`) ends one (`feed::topics`): an owner token alone, a room person's is refused.
//!
//! `routineAdd`, `routines` and `routineRemove` are the routine tools of an owner run that has no owner socket (a Codex lane in
//! its box): an owner token alone, never a room's, answered through the same jobs as the follow-ups (`routines.rs`). They are
//! on no member or bot list and no device method calls them; the run's agent is the token's, and it may change only its own
//! `rt-*` jobs unless it is answering the owner.
//!
//! `askAgent` is the `ask_agent` tool of the same kind of run: an owner token alone, never a room's, that starts `kith ask --bg` as
//! the token's agent (`ask_agent.rs`). An agent that works with full access is asked of the owner on a card first. It is on no
//! member or bot list and no device method calls it.
//!
//! `consumeOnce` (`{"token", "method": "consumeOnce", "tool", "input"}`) is the owner run's `PreToolUse` hook using up the
//! yes of an auto-mode card ("Allow once"): the host noted it when `requestPermission` with `autoMode` ended in allow, under
//! the run and the call's key, and answers `{"ok": true, "allowed": bool}`, true once. An owner token only, and only its own
//! run's yeses; nothing in the run's folder can stand in for it.
//!
//! `recall`, `memorySearch` and `projectId` (the kernel tools a guest's sandbox keeps it from running itself) are not methods
//! here: the core answers them on its own run socket (`core/runtime/src/runtools.rs`), and a guest is recognised by its token alone.
//!
//! The token also has to come from the run it was issued to: on macOS a process of the same user can read another
//! process's environment (`ps eww` shows a Python or Node child's), so a token alone could be lifted from a
//! neighbouring run. The peer pid of the connection must descend from the pid the run's process was started as.

use crate::LockExt as _;
use crate::channels::ThreadRoom;
use anyhow::{Context, Result};
use kith_kernel::permit;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};

pub const TOKEN_ENV: &str = "KITH_RUN_TOKEN";
/// The host's socket (`host.sock`): the cards a guest's run may ask. Recall, memory search and project-id are on the core's.
pub const SOCKET_ENV: &str = "KITH_RUN_SOCKET";
/// The core's run socket (`<machine>/core/run.sock`), where the same token reads recall, memory search and project-id.
pub const CORE_SOCKET_ENV: &str = "KITH_CORE_RUN_SOCKET";
/// The owner's runs get a token of their own kind under their own names: `KITH_RUN_TOKEN` in the environment means "not
/// the owner" to `kith recall`, and an owner token must not change that.
pub const ASK_TOKEN_ENV: &str = "KITH_ASK_TOKEN";
pub const ASK_SOCKET_ENV: &str = "KITH_ASK_SOCKET";
/// An owner token handed out over the API lives this long at most (a run is far shorter).
pub const ASK_TOKEN_TTL: Duration = Duration::from_secs(6 * 60 * 60);

/// The file in the host's data folder that keeps owner tokens handed out over the API across a restart.
pub const ASK_TOKENS_FILE: &str = "ask-tokens.json";

/// A request line longer than this is refused unread.
const MAX_REQUEST: usize = 64 * 1024;
const MAX_ARG_LEN: usize = 4096;
const READ_BUDGET: Duration = Duration::from_secs(5);
/// How far up the process tree a peer is followed before it counts as not descending.
#[cfg(unix)]
const MAX_HOPS: usize = 64;

/// What a token may ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenScope {
    /// An invited person's or a bot guest's run: `recall` as them, and cards.
    Guest,
    /// The owner's run: cards only. The owner reads the index directly; this token reads nothing.
    OwnerAsk,
}

/// Whom a token stands for. Everything the host decides about a request comes from here, never from its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunIdentity {
    pub person: String,
    pub agent: String,
    pub room: Option<String>,
    pub run_id: String,
    pub scope: TokenScope,
    /// What a card of this run belongs to (A6, C8): fixed when the token is issued, never taken from a request.
    pub session: String,
    /// The project the run was launched in (`project-id` answers about this one only): fixed when the token is issued,
    /// never taken from a request.
    pub project: Option<String>,
    /// The `kith ask` this run answers (an owner run only): its cards carry it, so a card it parks on answers that ask.
    pub reply: Option<AskReply>,
    /// A room person's run (`room`): the people the turn is for, its basis. The token's audience is the room cut to what
    /// every one of them may see: `kith recall` for it gets them as `KITH_ROOM_MEMBERS` (`run_kernel`), never from a
    /// request. Empty for everyone else's.
    pub members: Vec<String>,
    /// A room person's run: the room message the turn answers (`feed_post` points the post at it), fixed when the token
    /// is minted, never taken from a request. `None` for everyone else's.
    pub trigger: Option<String>,
    /// An owner run of an interactive terminal session (the kernel says so when it issues the token, only for a tty launch):
    /// one of the signals the host takes for "the owner asked" (`followups`). Fixed when the token is issued, never from a
    /// request; false for everything else.
    pub interactive: bool,
    /// An owner run that is a turn of a job: `<agent>:<job>:<engine>`, the core's conversation `schedule:...` without its
    /// prefix. Said by the kernel when it issues the token, fixed there, never from a request. The token's `session` stays the
    /// run's own (a card's resume reads it as a Claude session), so the follow-ups' routine signal reads this instead.
    pub schedule: Option<String>,
    /// An owner run of a chat channel's one-to-one thread (Telegram, Slack, Discord) answering a message the owner sent:
    /// the channels decide it when they start the run (the thread's person resolves to the owner, the thread is private and the
    /// batch holds a line the owner sent, not only a wake's note). One of the signals the host takes for "the owner asked"
    /// (`followups`); fixed when the token is issued, never from a request; false for everything else.
    pub owner_channel: bool,
    /// A lead's owner run (team agents T8): the goal, room and thread its turn works in. Set by the host from its own rows when
    /// the token is minted and at the start of each turn (`RunGrant::set_team`), never from a request; `None` for every
    /// other token (a member run, a guest, a room person, `issueAskToken`, a nested launch).
    pub team: Option<crate::team::TeamScope>,
}

/// The `kith ask` a run was started by: its id (the asker's mailbox) and the agent that asked, none for a terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskReply {
    pub to: String,
    pub asked_by: Option<String>,
}

impl AskReply {
    /// An ask id and asking agent as the kernel writes them (kith-ask, kith-permit): `None` for an id that isn't one; an
    /// asker that isn't an agent name is a terminal.
    pub fn parse(to: &str, asked_by: Option<&str>) -> Option<Self> {
        let id_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
        if to.is_empty() || to.len() > 64 || !to.chars().all(id_char) {
            return None;
        }
        let agent = asked_by.filter(|a| {
            a.len() <= 64
                && a.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
                && a.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
        });
        Some(Self { to: to.to_owned(), asked_by: agent.map(str::to_owned) })
    }
}

/// What the host learned about the connection's other end.
#[derive(Debug, Clone, Copy, Default)]
pub struct PeerInfo {
    pub pid: Option<u32>,
}

struct Entry {
    identity: RunIdentity,
    /// The process the run was started as; the peer must be it or below it. Not bound yet: nobody matches.
    pid: Option<u32>,
    /// Tokens handed out over the API have an end; a run's own ends with its process.
    expires: Option<Instant>,
}

/// The live tokens, by the SHA-256 of the token (the map never holds a token itself).
pub struct TokenTable {
    entries: Mutex<HashMap<[u8; 32], Entry>>,
    /// The "Allow once" yeses of auto-mode cards (`kith-permit denied`) waiting for the retry: `(run id, call key)` and
    /// the end of each. Held here, not in a file of the run's folder, which the run can write itself. A restart loses them:
    /// the retry is then refused, as if the card had been answered no.
    onces: Mutex<HashMap<(String, String), Instant>>,
    /// The runs that may set their person's routines: run id to the digest of the key that run's process was given
    /// ([`RunGrant::offer_routines`]). The token alone is not enough: a run started by this one inherits it.
    routine_keys: Mutex<HashMap<String, [u8; 32]>>,
    /// `(peer, ancestor)`: whether `peer` is `ancestor` or one of its descendants. Replaceable for tests.
    ancestry: fn(u32, u32) -> bool,
    /// Where the tokens of [`Self::insert_ask`] are kept so a host restart does not end them ([`ASK_TOKENS_FILE`]): the
    /// owner's runs that hold one outlive the host, and their next card would otherwise be refused "not authorized". The
    /// file holds digests, never a token. `None`: memory only. The lock keeps writes in the order of their snapshots.
    saved: Option<(PathBuf, Mutex<()>)>,
}

/// Whether a process is still there.
pub fn pid_alive(pid: u32) -> bool {
    std::process::Command::new("ps")
        .args(["-p", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

impl TokenTable {
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            onces: Mutex::new(HashMap::new()),
            routine_keys: Mutex::new(HashMap::new()),
            ancestry: descends,
            saved: None,
        }
    }

    /// A table that keeps its API-issued owner tokens in `path` and starts with the ones there that have not ended and
    /// whose process is still `alive`.
    pub fn persisted(path: PathBuf, alive: fn(u32) -> bool) -> Self {
        let entries = load_saved(&path, alive);
        Self { entries: Mutex::new(entries), saved: Some((path, Mutex::new(()))), ..Self::new() }
    }

    /// Writes the API-issued owner tokens to the file, if this table keeps one. A failed write is logged: the tokens
    /// still work until the host restarts. The room is kept because it is what refuses a group's run: a token reloaded
    /// without it would be the owner's own again.
    fn save(&self) {
        let Some((path, order)) = &self.saved else { return };
        let _order = order.locked();
        let (now, wall) = (Instant::now(), SystemTime::now());
        let records: Vec<Value> = self
            .entries
            .locked()
            .iter()
            .filter_map(|(key, e)| {
                let (expires, pid) = (e.expires?, e.pid?);
                (e.identity.scope == TokenScope::OwnerAsk).then(|| {
                    let ends = wall + expires.saturating_duration_since(now);
                    let reply = e.identity.reply.as_ref();
                    json!({
                        "digest": hex(key),
                        "pid": pid,
                        "expires": ends.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
                        "agent": e.identity.agent,
                        "room": e.identity.room,
                        "session": e.identity.session,
                        "runId": e.identity.run_id,
                        "interactive": e.identity.interactive,
                        "schedule": e.identity.schedule,
                        "ownerChannel": e.identity.owner_channel,
                        "replyTo": reply.map(|r| &r.to),
                        "askedBy": reply.and_then(|r| r.asked_by.as_ref()),
                    })
                })
            })
            .collect();
        if let Err(e) = write_saved(path, &Value::Array(records)) {
            tracing::warn!(path = %path.display(), "keeping owner ask tokens: {e:#}");
        }
    }

    fn set_team(&self, key: &[u8; 32], team: Option<crate::team::TeamScope>) {
        if let Some(e) = self.entries.locked().get_mut(key).filter(|e| e.identity.scope == TokenScope::OwnerAsk) {
            e.identity.team = team;
        }
    }

    /// Records the owner's yes to a blocked call of run `run_id`, for the retry of exactly that call (`key` is
    /// `permit::host_once_key`). A yes to a call the classifier gave no verdict on is only good for the next
    /// few minutes: Claude Code never retries those. Yeses past their end are dropped on the way.
    pub fn keep_once(&self, run_id: &str, key: String, short: bool) {
        let now = Instant::now();
        let keep = if short { permit::SHORT_ONCE_S } else { permit::ONCE_KEEP_S };
        let mut onces = self.onces.locked();
        onces.retain(|_, end| *end > now);
        onces.insert((run_id.to_owned(), key), now + Duration::from_secs_f64(keep));
    }

    /// Uses up the yes for this call of run `run_id`: true once, then false (the map's remove is the one step, under the
    /// lock, so two calls at once get one yes between them).
    pub fn take_once(&self, run_id: &str, key: &str) -> bool {
        let end = self.onces.locked().remove(&(run_id.to_owned(), key.to_owned()));
        end.is_some_and(|end| end > Instant::now())
    }

    #[cfg(test)]
    fn with_ancestry(ancestry: fn(u32, u32) -> bool) -> Self {
        Self { ancestry, ..Self::new() }
    }

    /// A fresh token for `identity`: 256 random bits as hex.
    fn insert(&self, identity: RunIdentity) -> Result<(String, [u8; 32])> {
        let mut raw = [0u8; 32];
        getrandom::fill(&mut raw).map_err(|_| anyhow::anyhow!("random bytes unavailable"))?;
        let token = hex(&raw);
        let key = digest(&token);
        self.entries.locked().insert(key, Entry { identity, pid: None, expires: None });
        Ok((token, key))
    }

    fn bind(&self, key: &[u8; 32], pid: u32) {
        if let Some(e) = self.entries.locked().get_mut(key) {
            e.pid = Some(pid);
        }
    }

    fn revoke(&self, key: &[u8; 32]) {
        let gone = self.entries.locked().remove(key);
        if let Some(e) = gone {
            self.drop_onces(&e.identity.run_id);
        }
    }

    /// A run that lost its token keeps no yes (nothing could ask for it, and it would only sit until it expires) and no
    /// routine key.
    pub(crate) fn drop_onces(&self, run_id: &str) {
        self.onces.locked().retain(|(run, _), _| run != run_id);
        self.routine_keys.locked().remove(run_id);
    }

    /// A token for an owner run the kernel starts itself (over the API): bound to the process that will start the
    /// run, ends at `ttl`. Not tied to a [`RunGrant`]; [`Self::reap`] and [`Self::revoke_token`] end it.
    pub fn insert_ask(&self, identity: RunIdentity, pid: u32, ttl: Duration) -> Result<String> {
        let (token, key) = self.insert(identity)?;
        if let Some(e) = self.entries.locked().get_mut(&key) {
            e.pid = Some(pid);
            e.expires = Some(Instant::now() + ttl);
        }
        self.save();
        Ok(token)
    }

    /// Ends a token handed out by [`Self::insert_ask`]; false when it was not there.
    pub fn revoke_token(&self, token: &str) -> bool {
        let gone = self.entries.locked().remove(&digest(token));
        let was_there = gone.is_some();
        if let Some(e) = gone {
            self.drop_onces(&e.identity.run_id);
            self.save();
        }
        was_there
    }

    /// Drops API-issued tokens past their end or whose process is gone (`alive`); returns the run ids that lost one,
    /// so their cards can park (C6). A run's own token ends with its [`RunGrant`] instead. `alive` may be slow (it
    /// asks `ps`), so it runs on a snapshot of the pids with the table unlocked; call this off the async workers.
    pub fn reap(&self, alive: fn(u32) -> bool) -> Vec<String> {
        let now = Instant::now();
        let snapshot: Vec<([u8; 32], String, Option<u32>, bool)> = self
            .entries
            .locked()
            .iter()
            .filter(|(_, e)| e.expires.is_some())
            .map(|(k, e)| (*k, e.identity.run_id.clone(), e.pid, e.expires.is_some_and(|t| t <= now)))
            .collect();
        let dead: Vec<([u8; 32], String)> = snapshot
            .into_iter()
            .filter(|(_, _, pid, expired)| *expired || pid.is_some_and(|p| !alive(p)))
            .map(|(k, run, _, _)| (k, run))
            .collect();
        let mut entries = self.entries.locked();
        let reaped: Vec<String> = dead.into_iter().filter_map(|(k, run)| entries.remove(&k).map(|_| run)).collect();
        drop(entries);
        for run in &reaped {
            self.drop_onces(run);
        }
        if !reaped.is_empty() {
            self.save();
        }
        reaped
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.locked().len()
    }

    /// The one place a token becomes an identity: the token must be live and the peer must be the run's own process
    /// or below it. Unknown, revoked, unbound and foreign peers are all `None`.
    pub fn resolve(&self, token: &str, peer: PeerInfo) -> Option<RunIdentity> {
        let (identity, pid) = {
            let entries = self.entries.locked();
            let e = entries.get(&digest(token))?;
            if e.expires.is_some_and(|t| t <= Instant::now()) {
                return None;
            }
            (e.identity.clone(), e.pid?)
        };
        let peer = peer.pid?;
        (self.ancestry)(peer, pid).then_some(identity)
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut acc, b| {
        let _ = write!(acc, "{b:02x}");
        acc
    })
}

/// The owner tokens kept in `path` that have not ended and whose process is still `alive`, as table entries. A missing
/// or unreadable file is an empty table: those runs are refused as before and get no card.
fn load_saved(path: &Path, alive: fn(u32) -> bool) -> HashMap<[u8; 32], Entry> {
    let Ok(text) = std::fs::read_to_string(path) else { return HashMap::new() };
    let Ok(Value::Array(records)) = serde_json::from_str::<Value>(&text) else {
        tracing::warn!(path = %path.display(), "owner ask tokens unreadable; starting without them");
        return HashMap::new();
    };
    let (now, wall) = (Instant::now(), SystemTime::now());
    let mut entries = HashMap::new();
    for r in records {
        let field = |name: &str| r[name].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
        let key: Option<[u8; 32]> = r["digest"].as_str().filter(|d| d.len() == 64).and_then(|d| {
            let bytes: Option<Vec<u8>> =
                (0..32).map(|i| d.get(i * 2..i * 2 + 2).and_then(|b| u8::from_str_radix(b, 16).ok())).collect();
            bytes?.try_into().ok()
        });
        let pid = r["pid"].as_u64().and_then(|p| u32::try_from(p).ok()).filter(|p| *p > 1);
        let left = r["expires"]
            .as_u64()
            .and_then(|s| (UNIX_EPOCH + Duration::from_secs(s)).duration_since(wall).ok())
            .filter(|d| !d.is_zero() && *d <= ASK_TOKEN_TTL);
        let (Some(key), Some(pid), Some(left), Some(agent), Some(session), Some(run_id)) =
            (key, pid, left, field("agent"), field("session"), field("runId"))
        else {
            continue;
        };
        // Not `field`: "" is a room too (the checks ask `is_some`). No key is a record from before the room was kept;
        // any other type is not ours, so the token is not restored.
        let room = match &r["room"] {
            Value::Null => None,
            Value::String(s) => Some(s.clone()),
            _ => continue,
        };
        if !alive(pid) {
            continue;
        }
        let reply = field("replyTo").and_then(|to| AskReply::parse(&to, r["askedBy"].as_str()));
        let identity = RunIdentity {
            person: String::new(),
            agent,
            room,
            run_id,
            scope: TokenScope::OwnerAsk,
            session,
            project: None,
            reply,
            members: Vec::new(),
            trigger: None,
            interactive: r["interactive"].as_bool() == Some(true),
            schedule: field("schedule"),
            owner_channel: r["ownerChannel"].as_bool() == Some(true),
            team: None,
        };
        entries.insert(key, Entry { identity, pid: Some(pid), expires: Some(now + left) });
    }
    entries
}

/// Replaces `path` with `value`, readable by this user only, through a temporary file so a reader never sees half of it.
fn write_saved(path: &Path, value: &Value) -> Result<()> {
    use std::io::Write as _;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp).with_context(|| format!("creating {}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    f.write_all(value.to_string().as_bytes())?;
    drop(f);
    std::fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))
}

impl Default for TokenTable {
    fn default() -> Self {
        Self::new()
    }
}

/// A token's lifetime: revoked when this is dropped, which is when the run's process is gone.
pub struct RunGrant {
    table: Arc<TokenTable>,
    key: [u8; 32],
    token: String,
    run_id: String,
    scope: TokenScope,
    /// Set when the core minted the token (`KITH_RUN_TOKENS_VIA_CORE`): the host's table holds nothing for it, binding
    /// and ending go to the core, and the run is told the core's socket.
    core: Option<Box<crate::core_front::CoreRun>>,
}

impl RunGrant {
    /// Issues a token on `table`.
    pub fn issue(table: &Arc<TokenTable>, identity: RunIdentity) -> Result<Self> {
        let (run_id, scope) = (identity.run_id.clone(), identity.scope);
        let (token, key) = table.insert(identity)?;
        Ok(Self { table: table.clone(), key, token, run_id, scope, core: None })
    }

    /// A grant for a token the core minted. The host's table is not involved.
    pub fn from_core(run: Box<crate::core_front::CoreRun>) -> Self {
        Self {
            table: table().clone(),
            key: [0; 32],
            token: run.token.clone(),
            run_id: run.run_id.clone(),
            scope: TokenScope::Guest,
            core: Some(run),
        }
    }

    /// Sets what the lead's turn works on (`identity.team`), at the start of each turn: the process lives across turns and
    /// lanes, the scope is the turn's. Only an owner token the host's own table holds takes one; nothing else ever does.
    pub fn set_team(&self, team: Option<crate::team::TeamScope>) {
        if self.core.is_none() && self.scope == TokenScope::OwnerAsk {
            self.table.set_team(&self.key, team);
        }
    }

    /// Binds a table-held token (the host's own) to a process, for the tests that stand in for the core's.
    #[cfg(test)]
    pub(crate) fn bind_local(&self, pid: u32) {
        self.table.bind(&self.key, pid);
    }

    /// Binds the token to the process the run was started as. Until then no request resolves. The call to the core runs on a
    /// blocking thread, so a busy core holds this task and not a worker; the run is not resolvable before it lands (host.sock
    /// waits a moment for that, see `guest_identity`).
    pub async fn bind_pid(&self, pid: u32) {
        match &self.core {
            Some(run) => {
                let bind = run.bind_job();
                if !tokio::task::spawn_blocking(move || bind(pid)).await.unwrap_or(false) {
                    tracing::warn!(run = %self.run_id, "the core did not bind this run's token");
                }
            }
            None => self.table.bind(&self.key, pid),
        }
    }

    /// Binds a guest's token again, to the process that replaced the run's (a resident stub restarted on the same launch keeps
    /// its environment): the token answers only from the process it is bound to, so its cards, recall and routine tools
    /// would stop. An owner grant is left as it is.
    pub async fn rebind_guest(&self, pid: u32) {
        if self.scope == TokenScope::Guest {
            self.bind_pid(pid).await;
        }
    }

    /// The run's id: what its requests are known by (a once grant reserved for its launch, the cards it parks).
    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    /// Lets this guest run set its person's routines, and gives the name and value of the key its process needs for it (the
    /// kernel drops that name from every run it launches itself, so a run started by this one has no key). `None` for an owner
    /// grant. Only [`person_routines::offer_to_chat`] calls this.
    fn offer_routines(&self) -> Option<(String, String)> {
        if self.scope != TokenScope::Guest {
            return None;
        }
        let key = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        self.table.routine_keys.locked().insert(self.run_id.clone(), digest(&key));
        Some((person_routines::KEY_ENV.to_owned(), key))
    }

    /// The environment the run gets. The only place the token leaves this module. A guest's run gets the token, the core's
    /// run socket (recall, memory search, project id) and, when it is listening, the host's (cards).
    pub fn env(&self, socket: &Path) -> Vec<(String, String)> {
        if let Some(run) = &self.core {
            let mut env = vec![
                (TOKEN_ENV.into(), self.token.clone()),
                (CORE_SOCKET_ENV.into(), run.socket.to_string_lossy().into_owned()),
            ];
            if !socket.as_os_str().is_empty() {
                env.push((SOCKET_ENV.into(), socket.to_string_lossy().into_owned()));
            }
            return env;
        }
        let (token, sock) = match self.scope {
            TokenScope::Guest => (TOKEN_ENV, SOCKET_ENV),
            TokenScope::OwnerAsk => (ASK_TOKEN_ENV, ASK_SOCKET_ENV),
        };
        vec![(token.into(), self.token.clone()), (sock.into(), socket.to_string_lossy().into_owned())]
    }
}

impl Drop for RunGrant {
    fn drop(&mut self) {
        match &self.core {
            Some(run) => {
                run.end_detached();
                // The core holds no "allow once" yeses; the host's table does, under the run's id.
                self.table.drop_onces(&self.run_id);
            }
            None => self.table.revoke(&self.key),
        }
        // The process is gone: what it was waiting on parks (C6).
        if let Some(hub) = hub() {
            crate::cards::run_exited(&hub, &self.run_id);
        }
    }
}

static TABLE: OnceLock<Arc<TokenTable>> = OnceLock::new();
static SOCKET: OnceLock<PathBuf> = OnceLock::new();
static HUB: OnceLock<std::sync::Weak<crate::hub::Hub>> = OnceLock::new();

/// Lets the socket reach the card store. Before this, `requestPermission` answers no.
pub fn attach(hub: &Arc<crate::hub::Hub>) {
    let _ = HUB.set(Arc::downgrade(hub));
}

pub(crate) fn hub() -> Option<Arc<crate::hub::Hub>> {
    HUB.get()?.upgrade()
}

/// The socket path once it is listening.
pub fn socket() -> Option<&'static Path> {
    SOCKET.get().map(PathBuf::as_path)
}

pub fn table() -> &'static Arc<TokenTable> {
    TABLE.get_or_init(|| Arc::new(TokenTable::persisted(crate::service::data_dir().join(ASK_TOKENS_FILE), pid_alive)))
}

/// A grant for a run of `person` (an invited person's or a bot guest's id) on `agent`, with the environment to give
/// it. The token is the core's (`run.mint`): `None` when the core refuses (a revoked person) or does not answer, and such
/// a run gets no token and no socket, so its recall reads nothing. The host's own table is never asked in its place.
pub fn grant_for(
    person: &str,
    agent: &str,
    room: Option<&str>,
    session: &str,
    project: Option<&str>,
) -> Option<(RunGrant, Vec<(String, String)>)> {
    grant_via_core(person, agent, room, &[], None, session, project)
}

/// [`grant_for`] for async code: minting asks the core and may wait for it, so it runs on a blocking thread.
pub async fn grant_for_async(
    person: &str,
    agent: &str,
    room: Option<&str>,
    session: &str,
    project: Option<&str>,
) -> Option<(RunGrant, Vec<(String, String)>)> {
    let (person, agent, room) = (person.to_owned(), agent.to_owned(), room.map(str::to_owned));
    let (session, project) = (session.to_owned(), project.map(str::to_owned));
    tokio::task::spawn_blocking(move || grant_for(&person, &agent, room.as_deref(), &session, project.as_deref()))
        .await
        .ok()
        .flatten()
}

/// [`grant_for`] with a room turn's basis: `person` is a room person's id and `members` the people the turn is for.
pub(crate) fn grant_via_core(
    person: &str,
    agent: &str,
    room: Option<&str>,
    members: &[String],
    trigger: Option<&str>,
    session: &str,
    project: Option<&str>,
) -> Option<(RunGrant, Vec<(String, String)>)> {
    let conversation = session_of(person, session);
    let who = crate::core_front::RunWho { person, agent, conversation: &conversation, room, project, members, trigger };
    match crate::core_front::mint_run(&who) {
        crate::core_front::Minted::Run(run) => {
            let grant = RunGrant::from_core(run);
            // The host's socket is for the cards a guest's run may ask; without it the run still reads.
            let env = grant.env(SOCKET.get().map_or(Path::new(""), PathBuf::as_path));
            Some((grant, env))
        }
        crate::core_front::Minted::Refused | crate::core_front::Minted::Unavailable => None,
    }
}

/// The session a guest -p run's cards belong to: the person and the conversation (thread or Claude session) it
/// continues, so another thread of one chat can't use a once grant. The `run:g:` and `run:o:` prefixes (and `acp:`)
/// can't overlap, whatever a person id or a session id looks like.
fn session_of(person: &str, session: &str) -> String {
    format!("run:g:{}:{person}:{session}", person.len())
}

/// The identity of an owner run of `agent` under `session` (cards only, see [`TokenScope::OwnerAsk`]), answering the
/// `kith ask` in `reply` when it was started by one.
pub fn ask_identity(agent: &str, session: &str, reply: Option<AskReply>) -> RunIdentity {
    RunIdentity {
        person: String::new(),
        agent: agent.to_owned(),
        room: None,
        run_id: uuid::Uuid::new_v4().simple().to_string(),
        scope: TokenScope::OwnerAsk,
        session: format!("run:o:{session}"),
        project: None,
        reply,
        members: Vec::new(),
        trigger: None,
        interactive: false,
        schedule: None,
        owner_channel: false,
        team: None,
    }
}

/// An owner token (cards only) for a run of `agent` under `session`, with the environment to give it. `None` when the
/// socket isn't listening.
pub fn owner_ask_grant(
    agent: &str,
    session: &str,
    reply: Option<AskReply>,
) -> Option<(RunGrant, Vec<(String, String)>)> {
    owner_ask_grant_for(agent, session, reply, false, None)
}

/// [`owner_ask_grant`] for a lead's turn in a room (team agents T8): the token carries `team` from the start. The host sets
/// it from its own rows; no other mint passes one.
pub fn owner_ask_grant_team(
    agent: &str,
    session: &str,
    team: Option<crate::team::TeamScope>,
) -> Option<(RunGrant, Vec<(String, String)>)> {
    let socket = SOCKET.get()?;
    let identity = RunIdentity { team, ..ask_identity(agent, session, None) };
    let grant = RunGrant::issue(table(), identity).ok()?;
    let vars = grant.env(socket);
    Some((grant, vars))
}

/// [`owner_ask_grant`] with the channels' say-so that the run answers the owner's own message in a one-to-one thread, and
/// the group room the run is in (`room`, see [`owner_group_room`]).
fn owner_ask_grant_for(
    agent: &str,
    session: &str,
    reply: Option<AskReply>,
    owner_channel: bool,
    room: Option<String>,
) -> Option<(RunGrant, Vec<(String, String)>)> {
    let socket = SOCKET.get()?;
    let identity = owner_env_identity(agent, session, reply, owner_channel, room);
    let grant = RunGrant::issue(table(), identity).ok()?;
    let vars = grant.env(socket);
    Some((grant, vars))
}

/// The identity of an owner run started from an environment list: [`ask_identity`] with the channels' `owner_channel` and
/// the group room it is in. A group's text is other people's, so the room goes into the token and what refuses a room run
/// (a follow-up, `followups::parse`) refuses this one too.
fn owner_env_identity(
    agent: &str,
    session: &str,
    reply: Option<AskReply>,
    owner_channel: bool,
    room: Option<String>,
) -> RunIdentity {
    RunIdentity { room, owner_channel, ..ask_identity(agent, session, reply) }
}

/// The group room an owner run is in. A channel thread's (`thread`, from `channels::owner_thread_room`) wins, so a card's
/// resume and the wake clock, which set no `KITH_ROOM`, carry the same room as the thread's own run. Otherwise any room
/// `KITH_ROOM` names but a one-to-one (`1:1:<agent>:<person>`, `agent::hq::room_of`); an empty or missing one is none.
pub(crate) fn owner_group_room(thread: Option<ThreadRoom>, kith_room: Option<String>) -> Option<String> {
    match thread {
        Some(ThreadRoom::Private) => None,
        Some(ThreadRoom::Group(room)) => Some(room),
        None => kith_room.filter(|r| !r.is_empty() && !r.starts_with("1:1:")),
    }
}

/// For a run started from an environment list (channel runs): when it names a person, issues a grant and adds the
/// token and socket to the list. The owner's list (no `KITH_PERSON`) gets an owner token (cards only) under its own
/// names. `session` is the conversation the run continues (the work key of a channel thread): a card and a once
/// grant belong to it. `reply` is the `kith ask` an owner run answers (a resumed run's, from its card).
pub fn grant_for_env(
    env: &mut Vec<(std::ffi::OsString, std::ffi::OsString)>,
    agent: &str,
    session: &str,
    reply: Option<AskReply>,
) -> Option<RunGrant> {
    grant_for_env_with(env, agent, session, reply, false)
}

/// [`grant_for_env`] with `owner_channel`: only the owner's list (no `KITH_PERSON`) takes it; a person's run never does.
fn grant_for_env_with(
    env: &mut Vec<(std::ffi::OsString, std::ffi::OsString)>,
    agent: &str,
    session: &str,
    reply: Option<AskReply>,
    owner_channel: bool,
) -> Option<RunGrant> {
    let get = |name: &str| env.iter().rev().find(|(k, _)| k == name).and_then(|(_, v)| v.to_str()).map(str::to_owned);
    let (grant, vars) = if let Some(person) = get("KITH_PERSON").filter(|p| !p.is_empty()) {
        // A room person's turn names its basis; for anyone else the core takes none.
        let members: Vec<String> = match get("KITH_ROOM_MEMBERS") {
            Some(m) if crate::chat::room_turn::is_room_person(&person) => {
                m.split(',').filter(|p| !p.is_empty()).map(str::to_owned).collect()
            }
            _ => Vec::new(),
        };
        grant_via_core(
            &person,
            agent,
            get("KITH_ROOM").as_deref(),
            &members,
            None,
            session,
            get("KITH_PROJECT").as_deref(),
        )?
    } else {
        let room = owner_group_room(crate::channels::owner_thread_room(session), get("KITH_ROOM"));
        owner_ask_grant_for(agent, session, reply, owner_channel, room)?
    };
    env.extend(vars.into_iter().map(|(k, v)| (k.into(), v.into())));
    Some(grant)
}

/// [`grant_for_env`] for async code: it asks the core (which may take a moment), so it runs on a blocking thread.
pub async fn grant_for_env_async(
    env: &mut Vec<(std::ffi::OsString, std::ffi::OsString)>,
    agent: &str,
    session: &str,
    reply: Option<AskReply>,
) -> Option<RunGrant> {
    grant_for_env_async_with(env, agent, session, reply, false).await
}

/// [`grant_for_env_async`] for a chat channel's run, which says whether it answers the owner's own message (`owner_channel`).
pub async fn grant_for_env_async_with(
    env: &mut Vec<(std::ffi::OsString, std::ffi::OsString)>,
    agent: &str,
    session: &str,
    reply: Option<AskReply>,
    owner_channel: bool,
) -> Option<RunGrant> {
    let (mut own, agent, session) = (std::mem::take(env), agent.to_owned(), session.to_owned());
    let done = tokio::task::spawn_blocking(move || {
        let grant = grant_for_env_with(&mut own, &agent, &session, reply, owner_channel);
        (grant, own)
    })
    .await;
    match done {
        Ok((grant, own)) => {
            *env = own;
            grant
        }
        // The task panicked: the env went with it, and the run starts with none of the token's names.
        Err(_) => None,
    }
}

/// `$KITH_MACHINE/run/host.sock`: outside the serve data folder, which a guest's sandbox denies.
///
/// The kernel's `KITH_MACHINE` is the source of truth, because bin/kith allows exactly this path in a guest's sandbox:
/// ~/.kith on this Mac's own layout, ~/.config/kith under the old link layout. Read in process by the kernel's rules
/// (`kith-kernel` paths, what `kith kernel paths` prints).
#[cfg(unix)]
pub fn socket_path() -> PathBuf {
    crate::kernel::machine_dir(&kith_kernel::paths::known_home().unwrap_or_default()).join("run").join("host.sock")
}

/// On Windows the run socket is a named pipe, `\\.\pipe\kith-host-<hash>`: pipe names are one namespace for the machine, so the
/// run folder it would have been in is hashed into it, as the core does for its own pipes (`core/runtime/src/owner.rs`).
#[cfg(not(unix))]
pub fn socket_path() -> PathBuf {
    let dir = crate::kernel::machine_dir(&kith_kernel::paths::known_home().unwrap_or_default()).join("run");
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for b in dir.to_string_lossy().to_lowercase().bytes() {
        hash = (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    PathBuf::from(format!(r"\\.\pipe\kith-host-{hash:016x}"))
}

// ---- requests

#[derive(Debug, PartialEq, Eq)]
pub enum Response {
    /// The answer to `requestPermission`.
    Decision {
        allow: bool,
        message: String,
        /// Denied for now: the card outlived the live window and the run is to end its turn on it.
        waiting: bool,
    },
    /// The answer to `requestAccess` and `consumeAccess`: the line as built.
    Line(Value),
    Refused(String),
}

impl Response {
    fn refused(why: &str) -> Self {
        Self::Refused(why.to_owned())
    }

    fn to_line(&self) -> String {
        let v = match self {
            Self::Decision { allow, message, waiting } => {
                let mut v = json!({"ok": true, "behavior": if *allow { "allow" } else { "deny" }, "message": message});
                if *waiting {
                    v["waiting"] = true.into();
                }
                v
            }
            Self::Line(v) => v.clone(),
            Self::Refused(error) => json!({"ok": false, "error": error}),
        };
        format!("{v}\n")
    }
}

/// Whether the token is a room person's run: a guest token of a room turn, minted by the core for a room person's id, with a
/// room and the people the turn is for. Nothing else of a guest's is one.
fn is_room_run(identity: &RunIdentity) -> bool {
    identity.scope == TokenScope::Guest
        && identity.room.is_some()
        && !identity.members.is_empty()
        && crate::chat::room_turn::is_room_person(&identity.person)
}

/// What a request is allowed to do: the identity (from the token alone) and the card or access call it makes.
#[derive(Debug, PartialEq, Eq)]
pub struct Authorized {
    pub identity: RunIdentity,
    /// Set for `requestPermission`: what the run wants to do.
    pub ask: Option<Ask>,
    /// Set for `requestAccess` and `consumeAccess`.
    pub access: Option<AccessCall>,
}

/// The access methods of a run: the two guest-only ones, and `requestSecret` for an owner run.
#[derive(Debug, PartialEq, Eq)]
pub enum AccessCall {
    Request(Value),
    Consume,
    /// An owner run asks for a service's key (`{"service", "purpose"}`): a card in the owner's chat, `cards::secret`.
    Secret(Value),
    /// An owner run asks the owner to connect an app (`{"service", "why"}`): a one-tap card in the owner's chat, `cards::connect`.
    Connect(Value),
    /// An owner run posts to the owner's Feed (`feed_post`): the arguments, only the known ones, each string capped.
    /// `feed::agent_post` judges them; the author and the chat come from the token, never from here.
    Post(Value),
    /// An owner run reads its own Feed topics (`feedTopics`).
    Topics,
    /// An owner run ends one of its own Feed topics (`feedEnd`): the topic's slug.
    EndTopic(String),
    /// An owner run asks for the card history (`kith cards history`): answered only for an agent whose package says
    /// `cards: read`, `cards::history`.
    History(usize),
    /// An owner run's follow-up call (`followUp`, `followUps`, `followUpCancel`): see `followups.rs`.
    FollowUp(followups::Call),
    /// An owner run's routine call (`routineAdd`, `routines`, `routineRemove`): see `routines.rs`.
    Routine(routines::Call),
    /// The same three from a guest's own chat, for that guest's routines alone: see `person_routines.rs`.
    PersonRoutine(person_routines::Call),
    /// An owner run's `ask_agent` (`askAgent`): see `ask_agent.rs`.
    AskAgent(ask_agent::Call),
    /// A lead's team verb (`teamGoal`, `teamHand`, ...): see `team.rs`.
    Team(crate::team::verbs::Verb),
    /// The `PreToolUse` hook asks to use up the yes of an auto-mode card for this call (`consumeOnce`): the key of the call,
    /// `None` for an input that gets no yes.
    ConsumeOnce(Option<String>),
}

/// What a run asks to do: a tool name and its input, as Claude Code's permission prompt tool is given them.
#[derive(Debug, PartialEq, Eq)]
pub struct Ask {
    pub tool: String,
    pub input: Value,
    /// Set by kith-permit's `denied` hook: the auto-mode classifier's reason for blocking this call in the owner's run.
    /// Only an owner token may send it (`authorize`).
    pub auto_denied: Option<String>,
    /// With `auto_denied`: the Claude session id the hook was given ('' when it had none). A "This session" grant
    /// belongs to it, inside the token's conversation.
    pub claude_session: String,
}

/// [`authorize_with`] for the host's own table alone (the owner's tokens): no guest is known.
#[cfg(test)]
pub fn authorize(table: &TokenTable, line: &[u8], peer: PeerInfo) -> Result<Authorized, Response> {
    authorize_with(table, line, peer, |_| None)
}

/// What an owner run in a group room is told when it asks for the owner's Feed (`feedPost`, `feedTopics`, `feedEnd`).
const FEED_ROOM_REFUSAL: &str = "the Feed can't be used from a group room";

/// What a room's run is told when it asks for a key: its token holds the room's people, so a key given to it would work
/// for them as well. `authorize_with` is sync and says "the owner"; `handle_request` puts the owner's name in.
/// The owner as a refusal names them when the host has no name for them.
const OWNER_FALLBACK: &str = "the owner";

pub fn room_secret_refusal(owner: &str) -> String {
    format!(
        "Keys can't be asked for in a room with guests: the key would work for them too. Don't ask again or try another way. Say in the room that this step needs {owner}, and that {owner} can give you the key in your own chat with {owner}."
    )
}

/// Checks a request line without running anything. Every token failure reads the same to the caller, so a probe
/// learns nothing about which tokens exist. `guest` is asked for a token the host's own table does not hold: the
/// core's `run.resolve` (`handle_request`), the only place a guest's token is known.
pub fn authorize_with(
    table: &TokenTable,
    line: &[u8],
    peer: PeerInfo,
    guest: impl FnOnce(&str) -> Option<RunIdentity>,
) -> Result<Authorized, Response> {
    if line.len() > MAX_REQUEST {
        return Err(Response::refused("request too large"));
    }
    let Ok(req) = serde_json::from_slice::<Value>(line) else {
        return Err(Response::refused("malformed request"));
    };
    let (Some(token), Some(method)) = (req["token"].as_str(), req["method"].as_str()) else {
        return Err(Response::refused("malformed request"));
    };
    let Some(identity) = table.resolve(token, peer).or_else(|| guest(token)) else {
        return Err(Response::refused("not authorized"));
    };
    match method {
        "requestPermission" => {
            let (Some(tool), input) = (req["tool"].as_str(), &req["input"]) else {
                return Err(Response::refused("a tool is needed"));
            };
            if tool.len() > MAX_ARG_LEN || !(input.is_object() || input.is_null()) {
                return Err(Response::refused("bad request"));
            }
            // A card for a call the auto-mode classifier blocked is the owner's own run's: a guest's token never opens one.
            let (auto_denied, claude_session) = match &req["autoMode"] {
                Value::Null => (None, String::new()),
                _ if identity.scope != TokenScope::OwnerAsk => return Err(Response::refused("not authorized")),
                mode => {
                    let session = match &mode["session"] {
                        Value::Null => "",
                        v => match v.as_str().filter(|s| s.len() <= MAX_ARG_LEN) {
                            Some(s) => s,
                            None => return Err(Response::refused("bad request")),
                        },
                    };
                    match mode["reason"].as_str().filter(|r| r.len() <= MAX_ARG_LEN) {
                        Some(reason) => (Some(reason.to_owned()), session.to_owned()),
                        None => return Err(Response::refused("bad request")),
                    }
                }
            };
            Ok(Authorized {
                identity,
                ask: Some(Ask { tool: tool.to_owned(), input: input.clone(), auto_denied, claude_session }),
                access: None,
            })
        }
        "requestAccess" | "consumeAccess" => {
            // An owner token has no sandbox to leave.
            if identity.scope != TokenScope::Guest {
                return Err(Response::refused("not authorized"));
            }
            let call = if method == "consumeAccess" {
                AccessCall::Consume
            } else {
                for k in ["kind", "target", "reason"] {
                    if req[k].as_str().is_none_or(|s| s.len() > MAX_ARG_LEN) {
                        return Err(Response::refused("bad request"));
                    }
                }
                AccessCall::Request(json!({"kind": req["kind"], "target": req["target"], "reason": req["reason"],
                                           "write": req["write"].as_bool() == Some(true)}))
            };
            Ok(Authorized { identity, ask: None, access: Some(call) })
        }
        "requestSecret" => {
            // The owner's run asks the owner for a key; a guest's never does (v1: only the owner's agents hold keys), and
            // neither does an owner run in a group room (`room` set, as for `requestConnection`): the group's text is
            // other people's.
            if identity.scope != TokenScope::OwnerAsk || identity.room.is_some() {
                // A room's run is told why (no card is opened): a key asked for there would work for the guests too.
                if !identity.members.is_empty() || identity.scope == TokenScope::OwnerAsk {
                    return Err(Response::refused(&room_secret_refusal(OWNER_FALLBACK)));
                }
                return Err(Response::refused("not authorized"));
            }
            let (Some(service), purpose) = (req["service"].as_str(), req["purpose"].as_str().unwrap_or_default())
            else {
                return Err(Response::refused("bad request"));
            };
            if service.len() > MAX_ARG_LEN || purpose.len() > MAX_ARG_LEN {
                return Err(Response::refused("bad request"));
            }
            let call = AccessCall::Secret(json!({"service": service, "purpose": purpose}));
            Ok(Authorized { identity, ask: None, access: Some(call) })
        }
        "requestConnection" => {
            // Only the owner's own run asks the owner for a connection. A guest's, a member's, a room person's or a bot
            // guest's is told to ask the owner and gets no card: the owner's accounts are not theirs to ask for, and nothing
            // says here whose run it was. `room` is set for a room turn (an owner channel run's too, once the core says so),
            // and the owner's own chats never name one.
            if identity.scope != TokenScope::OwnerAsk || identity.room.is_some() {
                return Err(Response::refused("ask the owner to connect it"));
            }
            let (Some(service), why) = (req["service"].as_str(), req["why"].as_str().unwrap_or_default()) else {
                return Err(Response::refused("bad request"));
            };
            if service.len() > MAX_ARG_LEN || why.len() > MAX_ARG_LEN {
                return Err(Response::refused("bad request"));
            }
            let call = AccessCall::Connect(json!({"service": service, "why": why}));
            Ok(Authorized { identity, ask: None, access: Some(call) })
        }
        "feedPost" => {
            // The Feed is the owner's: a guest's run never posts, and it is not told why (as for `requestSecret`). The one
            // guest that may is a room person's run (a turn of a group room with people in it): its post is the room's,
            // by the token (`feed::agent_post`), and an invitee's own run or a bot guest's still gets nothing. An owner run
            // in a group room (`room` set, as for `requestConnection`) does not post as the owner: the group's text is
            // other people's.
            if identity.scope == TokenScope::OwnerAsk && identity.room.is_some() {
                return Err(Response::refused(FEED_ROOM_REFUSAL));
            }
            if identity.scope != TokenScope::OwnerAsk && !is_room_run(&identity) {
                return Err(Response::refused("not authorized"));
            }
            let mut post = serde_json::Map::new();
            for k in ["kind", "title", "line", "file", "url", "fold", "pr"] {
                match &req[k] {
                    Value::Null => {}
                    Value::String(s) if s.len() <= MAX_ARG_LEN => {
                        post.insert(k.to_owned(), Value::String(s.clone()));
                    }
                    _ => return Err(Response::refused("bad request")),
                }
            }
            // A topic's revision and end: whole numbers or text, judged by `feed::agent_post`.
            match &req["basis"] {
                Value::Null => {}
                b @ Value::Number(_) => {
                    post.insert("basis".to_owned(), b.clone());
                }
                _ => return Err(Response::refused("bad request")),
            }
            match &req["until"] {
                Value::Null => {}
                u @ Value::Number(_) => {
                    post.insert("until".to_owned(), u.clone());
                }
                Value::String(s) if s.len() <= MAX_ARG_LEN => {
                    post.insert("until".to_owned(), Value::String(s.clone()));
                }
                _ => return Err(Response::refused("bad request")),
            }
            // A list of blocks is checked by the Feed (`feed::fold`); here only its shape. The whole line is held to
            // MAX_REQUEST above, so the 4 KiB of a string argument does not apply to it.
            match &req["blocks"] {
                Value::Null => {}
                b @ Value::Array(_) => {
                    post.insert("blocks".to_owned(), b.clone());
                }
                _ => return Err(Response::refused("bad request")),
            }
            match &req["number"] {
                Value::Null => {}
                Value::Object(n)
                    if n.get("unit").is_none_or(|u| u.as_str().is_some_and(|u| u.len() <= MAX_ARG_LEN)) =>
                {
                    let (value, delta) = (n.get("value"), n.get("delta"));
                    if value.is_none_or(|v| !v.is_number()) || delta.is_some_and(|d| !d.is_number()) {
                        return Err(Response::refused("bad request"));
                    }
                    post.insert("number".to_owned(), json!({"value": value, "unit": n.get("unit"), "delta": delta}));
                }
                _ => return Err(Response::refused("bad request")),
            }
            Ok(Authorized { identity, ask: None, access: Some(AccessCall::Post(Value::Object(post))) })
        }
        "feedTopics" | "feedEnd" => {
            // The owner run's own topics (the agent is the token's): a room person's run posts but reads and ends nothing,
            // and any other guest is not told why. An owner run in a group room reads and ends nothing either.
            if identity.scope == TokenScope::OwnerAsk && identity.room.is_some() {
                return Err(Response::refused(FEED_ROOM_REFUSAL));
            }
            if identity.scope != TokenScope::OwnerAsk {
                return Err(Response::refused("not authorized"));
            }
            let call = match (method, req["topic"].as_str()) {
                ("feedTopics", _) => AccessCall::Topics,
                ("feedEnd", Some(topic)) if topic.len() <= MAX_ARG_LEN => AccessCall::EndTopic(topic.to_owned()),
                _ => return Err(Response::refused("bad request")),
            };
            Ok(Authorized { identity, ask: None, access: Some(call) })
        }
        "consumeOnce" => {
            // The owner's run only, and only the yes its own token asked for (the table is keyed by the run).
            if identity.scope != TokenScope::OwnerAsk {
                return Err(Response::refused("not authorized"));
            }
            let (Some(tool), input) = (req["tool"].as_str(), &req["input"]) else {
                return Err(Response::refused("a tool is needed"));
            };
            if tool.len() > MAX_ARG_LEN || !input.is_object() {
                return Err(Response::refused("bad request"));
            }
            let key = permit::host_once_key(tool, input);
            Ok(Authorized { identity, ask: None, access: Some(AccessCall::ConsumeOnce(key)) })
        }
        "cardsHistory" => {
            // The owner's run only; whether its agent may read the history is the host's check (`cards::history`).
            if identity.scope != TokenScope::OwnerAsk {
                return Err(Response::refused("not authorized"));
            }
            let limit = req["limit"].as_u64().unwrap_or(50).clamp(1, 500) as usize;
            Ok(Authorized { identity, ask: None, access: Some(AccessCall::History(limit)) })
        }
        m if team::is_team_method(m) => {
            let verb = team::parse(m, &req, &identity)?;
            Ok(Authorized { identity, ask: None, access: Some(AccessCall::Team(verb)) })
        }
        "followUp" | "followUps" | "followUpCancel" => {
            let call = followups::parse(method, &req, &identity)?;
            Ok(Authorized { identity, ask: None, access: Some(AccessCall::FollowUp(call)) })
        }
        // A guest's call goes to the person's path alone: the owner's names no caller to the core.
        m if routines::is_routine_method(m) && identity.scope == TokenScope::Guest => {
            let call = person_routines::parse(table, method, &req, &identity)?;
            Ok(Authorized { identity, ask: None, access: Some(AccessCall::PersonRoutine(call)) })
        }
        m if routines::is_routine_method(m) => {
            let call = routines::parse(method, &req, &identity)?;
            Ok(Authorized { identity, ask: None, access: Some(AccessCall::Routine(call)) })
        }
        m if ask_agent::is_ask_agent_method(m) => {
            let call = ask_agent::parse(&req, &identity)?;
            Ok(Authorized { identity, ask: None, access: Some(AccessCall::AskAgent(call)) })
        }
        _ => Err(Response::refused("unknown method")),
    }
}

/// Answers one request line: refuses it, or makes the card or access call the token's run is allowed to make.
pub async fn handle_request(table: &TokenTable, line: &[u8], peer: PeerInfo) -> Response {
    // A guest's token is known to the core alone: ask it, off the async workers, unless the host's own table (the owner's
    // tokens) has it. The core being down is "not authorized", never a guess.
    let token = serde_json::from_slice::<Value>(line).ok().and_then(|v| v["token"].as_str().map(str::to_owned));
    let guest = match &token {
        // Guests are refused on a Windows host (windows-owner WI6): no token of the core's is asked about there.
        Some(t) if line.len() <= MAX_REQUEST && !cfg!(windows) && table.resolve(t, peer).is_none() => {
            guest_identity(t, peer, true, crate::core_front::resolve_run).await
        }
        _ => None,
    };
    let guest_agent = guest.as_ref().map(|g| g.agent.clone());
    match authorize_with(table, line, peer, |_| guest) {
        Ok(Authorized { identity, ask: Some(ask), .. }) => match hub() {
            Some(hub) => {
                let d = match &ask.auto_denied {
                    Some(reason) => {
                        let auto = crate::cards::AutoDenied { reason, claude_session: &ask.claude_session };
                        crate::cards::request_auto_denied(&hub, &identity, &ask.tool, &ask.input, auto).await
                    }
                    None => crate::cards::request_permission(&hub, &identity, &ask.tool, &ask.input).await,
                };
                if d.allow
                    && let Some(reason) = &ask.auto_denied
                    && let Some(key) = permit::host_once_key(&ask.tool, &ask.input)
                {
                    let short = permit::NO_VERDICT.iter().any(|p| reason.starts_with(p));
                    table.keep_once(&identity.run_id, key, short);
                }
                // The card had a live window, long enough for a revoke to land in it: a guest's yes counts only if the core
                // still stands behind the run.
                if d.allow && identity.scope == TokenScope::Guest {
                    let still = match &token {
                        Some(t) => guest_identity(t, peer, false, crate::core_front::resolve_run)
                            .await
                            .is_some_and(|now| now.run_id == identity.run_id),
                        None => false,
                    };
                    if !still {
                        crate::cards::run_exited(&hub, &identity.run_id);
                        return Response::Decision {
                            allow: false,
                            message: "This run is no longer allowed.".into(),
                            waiting: false,
                        };
                    }
                }
                Response::Decision { allow: d.allow, message: d.message, waiting: d.waiting }
            }
            None => Response::Decision {
                allow: false,
                message: "Approvals aren't available right now, so no card could be shown.".into(),
                waiting: false,
            },
        },
        // Looks in the token table only: no hub, no card.
        Ok(Authorized { identity, access: Some(AccessCall::ConsumeOnce(key)), .. }) => {
            let allowed = key.is_some_and(|key| table.take_once(&identity.run_id, &key));
            Response::Line(json!({"ok": true, "allowed": allowed}))
        }
        Ok(Authorized { identity, access: Some(call), .. }) => match (hub(), call) {
            // Not reached: the arm above takes every ConsumeOnce that authorized. Kept so the match stays total
            // and a future change to that arm cannot turn this into a card or a hub call.
            (_, AccessCall::ConsumeOnce(_)) => Response::refused("not authorized"),
            (Some(hub), AccessCall::Request(req)) => {
                Response::Line(crate::cards::access::request(&hub, &identity, &req).await)
            }
            (Some(hub), AccessCall::Consume) => Response::Line(crate::cards::access::consume(&hub, &identity).await),
            (Some(hub), AccessCall::Secret(req)) => {
                let origin = crate::cards::secret::Origin::run(&identity);
                let service = req["service"].as_str().unwrap_or_default();
                let purpose = req["purpose"].as_str().unwrap_or_default();
                Response::Line(crate::cards::secret::request(&hub, &origin, service, purpose).await)
            }
            (Some(hub), AccessCall::Connect(req)) => Response::Line(
                crate::cards::connect::request(
                    &hub,
                    &identity,
                    req["service"].as_str().unwrap_or_default(),
                    req["why"].as_str().unwrap_or_default(),
                )
                .await,
            ),
            (Some(hub), AccessCall::Post(args)) => {
                Response::Line(crate::feed::agent_post(&hub, &identity, &args).await)
            }
            (Some(hub), AccessCall::Topics) => Response::Line(crate::feed::topics::topics(&hub, &identity)),
            (Some(hub), AccessCall::EndTopic(topic)) => {
                Response::Line(crate::feed::topics::end(&hub, &identity, &topic))
            }
            (Some(hub), AccessCall::History(limit)) => {
                Response::Line(crate::cards::history::list(&hub, &identity, limit).await)
            }
            (Some(hub), AccessCall::FollowUp(call)) => Response::Line(followups::answer(&hub, &identity, call).await),
            (Some(hub), AccessCall::Routine(call)) => Response::Line(routines::answer(&hub, &identity, call).await),
            (Some(hub), AccessCall::PersonRoutine(call)) => Response::Line(person_routines::answer(&hub, call).await),
            (Some(hub), AccessCall::AskAgent(call)) => Response::Line(ask_agent::answer(&hub, &identity, call).await),
            (Some(hub), AccessCall::Team(verb)) => Response::Line(team::answer(&hub, &identity, verb).await),
            (None, _) => Response::refused("Approvals aren't available right now."),
        },
        // `authorize_with` makes no other kind of job: a method either asks for a card or makes an access call.
        Ok(Authorized { ask: None, access: None, .. }) => Response::refused("unknown method"),
        // A room's refused key ask names the owner as the owner record has them (the sync refusal said "the owner").
        Err(refused) if refused == Response::refused(&room_secret_refusal(OWNER_FALLBACK)) => {
            let owner = match &guest_agent {
                Some(agent) => crate::api::roles::owner_name(agent).await,
                None => None,
            };
            Response::refused(&room_secret_refusal(owner.as_deref().unwrap_or(OWNER_FALLBACK)))
        }
        Err(refused) => refused,
    }
}

/// The identity the core gives a guest's token for a connection from `peer`, `None` for anything it does not stand behind
/// (no answer, a revoked person, a stranger's process). One short, blocking question to the core's owner socket, asked on a
/// blocking thread. `patient` asks again twice (after 100 and 300 ms) when the answer is no: the host binds a run to its
/// process with a call to the core after the process started, and the run's first card call (`consumeAccess`, at its own
/// launch) can arrive before that bind lands. A no that stays a no stays one, and a re-check (`patient` off) never waits.
pub(crate) async fn guest_identity(
    token: &str,
    peer: PeerInfo,
    patient: bool,
    ask: impl Fn(&str, u32) -> Option<RunIdentity> + Clone + Send + 'static,
) -> Option<RunIdentity> {
    let (token, pid) = (token.to_owned(), peer.pid?);
    let waits: &[u64] = if patient { &[0, 100, 300] } else { &[0] };
    for wait in waits {
        if *wait > 0 {
            tokio::time::sleep(Duration::from_millis(*wait)).await;
        }
        let (t, ask) = (token.clone(), ask.clone());
        let asked = tokio::task::spawn_blocking(move || ask(&t, pid));
        match tokio::time::timeout(READ_BUDGET, asked).await {
            Ok(Ok(Some(identity))) => return Some(identity),
            // Only an answered no is worth another try (the bind may not have landed yet); a core that hangs or a task
            // that failed would just stall the run's first call by the budget again.
            Ok(Ok(None)) => {}
            _ => return None,
        }
    }
    None
}

// ---- the socket

#[cfg(unix)]
async fn serve_one(table: Arc<TokenTable>, stream: tokio::net::UnixStream) {
    let peer = PeerInfo { pid: stream.peer_cred().ok().and_then(|c| c.pid()).and_then(|p| u32::try_from(p).ok()) };
    let (read, mut write) = stream.into_split();
    let mut line = Vec::new();
    let read = tokio::time::timeout(READ_BUDGET, async {
        // One byte past the cap tells an oversized line from one that is exactly at it.
        BufReader::new(read.take(MAX_REQUEST as u64 + 1)).read_until(b'\n', &mut line).await
    })
    .await;
    let response = match read {
        Ok(Ok(n)) if n > 0 => {
            if line.last() == Some(&b'\n') {
                line.pop();
            }
            handle_request(&table, &line, peer).await
        }
        _ => Response::refused("malformed request"),
    };
    let _ = write.write_all(response.to_line().as_bytes()).await;
}

/// Binds the socket (`dir` 0700, the socket 0600, a stale file from an earlier host removed) and answers requests in
/// the background. A failure leaves the host running and runs without tokens (see [`grant_for`]).
#[cfg(unix)]
pub fn start() {
    let path = socket_path();
    match bind(&path) {
        Ok(listener) => {
            let _ = SOCKET.set(path.clone());
            tracing::info!(socket = %path.display(), "run socket listening");
            let table = table().clone();
            tokio::spawn(async move {
                loop {
                    match listener.accept().await {
                        Ok((stream, _)) => {
                            tokio::spawn(serve_one(table.clone(), stream));
                        }
                        Err(error) => {
                            tracing::warn!(%error, "run socket accept failed");
                            tokio::time::sleep(Duration::from_millis(200)).await;
                        }
                    }
                }
            });
        }
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "run socket not started: guests' recall stays empty");
        }
    }
}

#[cfg(unix)]
fn bind(path: &Path) -> Result<tokio::net::UnixListener> {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = path.parent().context("socket path has no folder")?;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    // A file left by a host that didn't shut down cleanly; the host lock means no other host is using it.
    let _ = std::fs::remove_file(path);
    let listener = tokio::net::UnixListener::bind(path).with_context(|| format!("binding {}", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Makes the run pipe and answers requests on it in the background: the owner's ask tokens (cards), never a guest's (WI6).
///
/// The pipe is owner-only (access for this account and SYSTEM, set as the pipe is made, `kith_winsys::pipe`), the first
/// instance of the name is made with `FILE_FLAG_FIRST_PIPE_INSTANCE` so nothing else can already hold it, and remote clients
/// are refused. A name that is taken, or any other failure, leaves the host running and runs without tokens (see
/// [`grant_for`]). The access list alone keeps other accounts out; the token and the peer's process ancestry are checked
/// after that, as on the Unix socket.
#[cfg(not(unix))]
pub fn start() {
    let path = socket_path();
    let listener = match kith_winsys::pipe::listen(&path.to_string_lossy()) {
        Ok(l) => Arc::new(l),
        Err(error) => {
            tracing::warn!(%error, "run pipe not started: runs get no ask token and no cards");
            return;
        }
    };
    let _ = SOCKET.set(path.clone());
    tracing::info!(pipe = %path.display(), "run pipe listening");
    let (table, rt) = (table().clone(), tokio::runtime::Handle::current());
    let live = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    std::thread::spawn(move || {
        loop {
            match listener.accept() {
                Ok(stream) => {
                    use std::sync::atomic::Ordering::SeqCst;
                    if live.fetch_add(1, SeqCst) >= MAX_PIPE_CONNECTIONS {
                        live.fetch_sub(1, SeqCst);
                        continue;
                    }
                    let (table, rt, live) = (table.clone(), rt.clone(), live.clone());
                    std::thread::spawn(move || {
                        serve_pipe(&table, &rt, stream);
                        live.fetch_sub(1, SeqCst);
                    });
                }
                Err(error) => {
                    tracing::warn!(%error, "run pipe accept failed");
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        }
    });
}

/// Connections served at once on the pipe; one past it is dropped unread.
#[cfg(not(unix))]
const MAX_PIPE_CONNECTIONS: usize = 64;

/// One request line and its answer, as `serve_one` does on the Unix socket. A client that does not send a line in the
/// read budget, or sends too long a one, is refused as malformed.
#[cfg(not(unix))]
fn serve_pipe(table: &TokenTable, rt: &tokio::runtime::Handle, mut stream: kith_winsys::pipe::Stream) {
    use std::io::{BufRead as _, Read as _, Write as _};
    let peer = PeerInfo { pid: stream.peer_pid() };
    stream.set_read_timeout(Some(READ_BUDGET));
    stream.set_write_timeout(Some(READ_BUDGET));
    let mut line = Vec::new();
    // One byte past the cap tells an oversized line from one that is exactly at it.
    let read = std::io::BufReader::new((&mut stream).take(MAX_REQUEST as u64 + 1)).read_until(b'\n', &mut line);
    let response = match read {
        Ok(n) if n > 0 => {
            if line.last() == Some(&b'\n') {
                line.pop();
            }
            rt.block_on(handle_request(table, &line, peer))
        }
        _ => Response::refused("malformed request"),
    };
    let _ = stream.write_all(response.to_line().as_bytes());
}

// ---- process ancestry

/// Whether `pid` is `ancestor` or has it among its parents. Asks `ps`, which both macOS and Linux have; any failure
/// (a process gone, `ps` missing) is "no".
#[cfg(not(unix))]
fn descends(pid: u32, ancestor: u32) -> bool {
    kith_winsys::tree::descends(pid, ancestor)
}

#[cfg(unix)]
fn descends(pid: u32, ancestor: u32) -> bool {
    let mut cur = pid;
    for _ in 0..MAX_HOPS {
        if cur == ancestor {
            return true;
        }
        if cur <= 1 {
            return false;
        }
        let Ok(out) = std::process::Command::new("ps").args(["-o", "ppid=", "-p", &cur.to_string()]).output() else {
            return false;
        };
        let Some(parent) = String::from_utf8_lossy(&out.stdout).trim().parse::<u32>().ok() else { return false };
        cur = parent;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(person: &str) -> RunIdentity {
        RunIdentity {
            person: person.into(),
            agent: "echo".into(),
            room: Some("1:1:echo:sam".into()),
            run_id: "r1".into(),
            scope: TokenScope::Guest,
            session: "run:1:1:echo:sam".into(),
            project: Some("alpha".into()),
            reply: None,
            members: Vec::new(),
            trigger: None,
            interactive: false,
            schedule: None,
            owner_channel: false,
            team: None,
        }
    }

    fn open_table() -> Arc<TokenTable> {
        Arc::new(TokenTable::with_ancestry(|peer, run| peer == run))
    }

    fn req(token: &str, method: &str, args: &Value) -> Vec<u8> {
        json!({"token": token, "method": method, "args": args}).to_string().into_bytes()
    }

    fn peer(pid: u32) -> PeerInfo {
        PeerInfo { pid: Some(pid) }
    }

    #[test]
    fn issue_lookup_revoke() {
        let t = open_table();
        let g = RunGrant::issue(&t, id("sam")).unwrap();
        let token = g.token.clone();
        assert_eq!(token.len(), 64, "256 bits as hex");
        assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(t.resolve(&token, peer(7)), None, "unbound: nobody matches");
        g.bind_local(7);
        assert_eq!(t.resolve(&token, peer(7)), Some(id("sam")));
        assert_eq!(t.resolve(&token, peer(8)), None, "another process");
        assert_eq!(t.resolve(&token, PeerInfo::default()), None, "no peer pid");
        drop(g);
        assert_eq!(t.resolve(&token, peer(7)), None, "revoked with the run");
        assert_eq!(t.len(), 0);
    }

    #[test]
    fn tokens_are_distinct_and_the_table_holds_no_token() {
        let t = open_table();
        let (a, b) = (RunGrant::issue(&t, id("sam")).unwrap(), RunGrant::issue(&t, id("eve")).unwrap());
        assert_ne!(a.token, b.token);
        a.bind_local(1);
        b.bind_local(2);
        assert_eq!(t.resolve(&a.token, peer(1)).unwrap().person, "sam");
        assert_eq!(t.resolve(&b.token, peer(2)).unwrap().person, "eve");
        assert_eq!(t.resolve(&a.token, peer(2)), None, "one run's token from another run's process");
        assert!(!t.entries.locked().keys().any(|k| k.as_slice() == a.token.as_bytes()));
    }

    #[test]
    fn unknown_revoked_and_malformed_requests_are_refused() {
        let t = open_table();
        let g = RunGrant::issue(&t, id("sam")).unwrap();
        g.bind_local(5);
        let ok = req(&g.token, "consumeAccess", &json!([]));
        assert!(authorize(&t, &ok, peer(5)).is_ok());
        assert!(authorize(&t, &req("nope", "consumeAccess", &json!([])), peer(5)).is_err());
        assert!(authorize(&t, &req(&g.token, "shell", &json!(["ls"])), peer(5)).is_err(), "unknown method");
        assert!(authorize(&t, &req(&g.token, "forget", &json!(["x"])), peer(5)).is_err(), "no write methods");
        for moved in ["recall", "memorySearch", "projectId"] {
            assert!(
                authorize(&t, &req(&g.token, moved, &json!(["x"])), peer(5)).is_err(),
                "{moved} is on the core's run socket"
            );
        }
        assert!(authorize(&t, b"not json", peer(5)).is_err());
        assert!(authorize(&t, b"{\"method\":\"consumeAccess\"}", peer(5)).is_err(), "no token");
        assert!(authorize(&t, b"[1,2]", peer(5)).is_err());
        let big = req(&g.token, "consumeAccess", &json!(["x".repeat(MAX_REQUEST)]));
        assert_eq!(authorize(&t, &big, peer(5)), Err(Response::refused("request too large")));
        drop(g);
        assert!(authorize(&t, &ok, peer(5)).is_err(), "after the run is gone");
    }

    #[tokio::test]
    async fn handle_request_refuses_without_running_anything() {
        let t = open_table();
        let r = handle_request(&t, &req("nope", "consumeAccess", &json!([])), peer(1)).await;
        assert_eq!(r, Response::refused("not authorized"));
        assert!(r.to_line().contains("\"ok\":false"));
    }

    #[tokio::test]
    async fn a_core_that_does_not_answer_is_asked_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        // A timeout is not an answered no: retrying it would hold the run's first call for the budget again and again.
        let calls = Arc::new(AtomicUsize::new(0));
        let hung = {
            let calls = calls.clone();
            move |_: &str, _: u32| {
                calls.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(READ_BUDGET + Duration::from_millis(300));
                None
            }
        };
        assert!(guest_identity("t", peer(5), true, hung).await.is_none());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_run_whose_bind_lands_late_is_let_in_and_a_recheck_never_waits() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        // The host binds a run to its process after the process started: the run's first card call can arrive before the
        // core knows the process, and the second asking, a moment later, finds it.
        let calls = Arc::new(AtomicUsize::new(0));
        let late = {
            let calls = calls.clone();
            move |_: &str, _: u32| (calls.fetch_add(1, Ordering::SeqCst) >= 1).then(|| id("sam"))
        };
        let got = guest_identity("t", peer(5), true, late).await;
        assert_eq!(got.map(|g| g.person), Some("sam".to_owned()));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        // A no that stays a no is three askings, a re-check after a card's yes is one and never waits.
        let never = {
            let calls = calls.clone();
            move |_: &str, _: u32| {
                calls.fetch_add(1, Ordering::SeqCst);
                None
            }
        };
        calls.store(0, Ordering::SeqCst);
        assert!(guest_identity("t", peer(5), true, never.clone()).await.is_none());
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        calls.store(0, Ordering::SeqCst);
        assert!(guest_identity("t", peer(5), false, never).await.is_none());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        // No peer pid: nothing to ask about.
        assert!(guest_identity("t", PeerInfo { pid: None }, true, |_: &str, _: u32| Some(id("sam"))).await.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn the_socket_lives_under_the_kernels_machine_folder() {
        assert!(socket_path().ends_with("run/host.sock"));
    }

    // On Windows the run channel is a named pipe since W5b (#1189), so the folder test above is Unix-only.
    #[cfg(windows)]
    #[test]
    fn the_run_channel_is_a_named_pipe_hashed_from_the_machine_run_folder() {
        assert!(socket_path().to_string_lossy().starts_with(r"\\.\pipe\kith-host-"));
    }

    fn consume_line(token: &str, command: &str) -> Vec<u8> {
        json!({"token": token, "method": "consumeOnce", "tool": "Bash", "input": {"command": command}})
            .to_string()
            .into_bytes()
    }

    fn allowed(r: &Response) -> Option<bool> {
        match r {
            Response::Line(v) if v["ok"] == true => v["allowed"].as_bool(),
            _ => None,
        }
    }

    #[cfg_attr(
        windows,
        ignore = "the host.sock run tokens bind a peer pid and are guest-only: core run tokens until W22b, run pipes for guests W23; ancestry reads ps until W12"
    )]
    #[tokio::test]
    async fn a_card_yes_is_used_up_once_and_belongs_to_the_run_that_asked() {
        let t = open_table();
        let (a, b) = (ask_identity("echo", "s1", None), ask_identity("echo", "s1", None));
        let (ta, tb) = (
            t.insert_ask(a.clone(), 5, Duration::from_secs(60)).unwrap(),
            t.insert_ask(b, 5, Duration::from_secs(60)).unwrap(),
        );
        let key = |c: &str| permit::host_once_key("Bash", &json!({"command": c})).unwrap();
        // no yes yet: a hint file or a guess gets nothing
        assert_eq!(allowed(&handle_request(&t, &consume_line(&ta, "rm x"), peer(5)).await), Some(false));
        t.keep_once(&a.run_id, key("rm x"), false);
        // another run's token, another call: no
        assert_eq!(allowed(&handle_request(&t, &consume_line(&tb, "rm x"), peer(5)).await), Some(false));
        assert_eq!(allowed(&handle_request(&t, &consume_line(&ta, "rm y"), peer(5)).await), Some(false));
        // the Bash description is the model's wording, not part of the call
        let reworded = json!({"token": ta, "method": "consumeOnce", "tool": "Bash",
                              "input": {"command": "rm x", "description": "again"}});
        assert_eq!(allowed(&handle_request(&t, reworded.to_string().as_bytes(), peer(5)).await), Some(true));
        assert_eq!(allowed(&handle_request(&t, &consume_line(&ta, "rm x"), peer(5)).await), Some(false));
    }

    #[cfg_attr(
        windows,
        ignore = "the host.sock run tokens bind a peer pid and are guest-only: core run tokens until W22b, run pipes for guests W23; ancestry reads ps until W12"
    )]
    #[tokio::test]
    async fn consume_once_is_the_owner_runs_and_only_from_its_own_process() {
        let t = open_table();
        let g = RunGrant::issue(&t, id("guest")).unwrap();
        let line = consume_line(&g.token, "ls");
        g.bind_local(5);
        assert_eq!(handle_request(&t, &line, peer(5)).await, Response::refused("not authorized"));
        let owner = ask_identity("echo", "s1", None);
        let token = t.insert_ask(owner.clone(), 5, Duration::from_secs(60)).unwrap();
        t.keep_once(&owner.run_id, permit::host_once_key("Bash", &json!({"command": "ls"})).unwrap(), false);
        // a neighbour process holding the token gets nothing, and does not use the yes up
        assert!(authorize(&t, &consume_line(&token, "ls"), peer(6)).is_err());
        assert_eq!(allowed(&handle_request(&t, &consume_line(&token, "ls"), peer(5)).await), Some(true));
        // a call that is no object is refused
        let bad = json!({"token": token, "method": "consumeOnce", "tool": "Bash", "input": "ls"});
        assert_eq!(handle_request(&t, bad.to_string().as_bytes(), peer(5)).await, Response::refused("bad request"));
    }

    #[test]
    fn two_callers_for_one_yes_get_one_between_them() {
        let t = open_table();
        for round in 0..50 {
            t.keep_once("run", format!("k{round}"), false);
            let wins: usize = (0..8)
                .map(|_| {
                    let t = t.clone();
                    std::thread::spawn(move || t.take_once("run", &format!("k{round}")))
                })
                .collect::<Vec<_>>()
                .into_iter()
                .map(|h| usize::from(h.join().unwrap()))
                .sum();
            assert_eq!(wins, 1);
        }
    }

    fn a_second_ago() -> Instant {
        Instant::now().checked_sub(Duration::from_secs(1)).expect("the clock is older than a second")
    }

    #[test]
    fn a_run_that_loses_its_token_keeps_no_yes() {
        let t = open_table();
        let (a, b) = (ask_identity("echo", "s1", None), ask_identity("echo", "s1", None));
        let (ta, tb) = (
            t.insert_ask(a.clone(), 5, Duration::from_secs(60)).unwrap(),
            t.insert_ask(b.clone(), 5, Duration::from_secs(60)).unwrap(),
        );
        t.keep_once(&a.run_id, "k".into(), false);
        t.keep_once(&b.run_id, "k".into(), false);
        assert!(t.revoke_token(&ta));
        assert!(!t.onces.locked().keys().any(|(run, _)| *run == a.run_id));
        assert!(t.onces.locked().keys().any(|(run, _)| *run == b.run_id));
        // a token past its end is reaped, and takes the run's yes with it
        t.entries.locked().values_mut().for_each(|e| e.expires = Some(a_second_ago()));
        assert_eq!(t.reap(|_| true), vec![b.run_id.clone()]);
        assert!(t.onces.locked().is_empty());
        let _ = tb;
    }

    fn saved_file() -> PathBuf {
        std::env::temp_dir().join(format!("kith-ask-tokens-{}", uuid::Uuid::new_v4().simple())).join(ASK_TOKENS_FILE)
    }

    #[test]
    fn an_owner_token_outlives_a_host_restart() {
        let path = saved_file();
        let me = std::process::id();
        let reply = AskReply::parse("bg-20261124-abc", Some("designer"));
        let ask = ask_identity("echo", "s1", reply);
        let token = {
            let before = TokenTable::persisted(path.clone(), |_| true);
            before.insert_ask(ask.clone(), me, Duration::from_secs(60)).unwrap()
        };
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains(&token), "the file holds a digest, never the token");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let after = TokenTable::persisted(path.clone(), |_| true);
        assert_eq!(after.resolve(&token, PeerInfo { pid: Some(me) }), Some(ask.clone()));
        // still bound to its process: a stranger holding the token gets nothing
        assert_eq!(after.resolve(&token, PeerInfo { pid: Some(1) }), None);
        // ended after the restart: gone from the file too
        assert!(after.revoke_token(&token));
        assert_eq!(TokenTable::persisted(path.clone(), |_| true).resolve(&token, PeerInfo { pid: Some(me) }), None);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    // A group's owner run stays one across a host restart: the reloaded token refuses what it refused before, also after the
    // file is written again from the reloaded table.
    #[test]
    fn a_group_runs_token_keeps_its_room_across_host_restarts() {
        let path = saved_file();
        let me = std::process::id();
        let group = crate::agent::hq::room_of("echo", None, Some("telegram:-1001"));
        let roomed = owner_env_identity("echo", "wk#1", None, false, owner_group_room(None, Some(group)));
        assert!(roomed.room.is_some());
        let plain = ask_identity("echo", "s1", None);
        let before = TokenTable::persisted(path.clone(), |_| true);
        let token = before.insert_ask(roomed.clone(), me, Duration::from_secs(60)).unwrap();
        let plain_token = before.insert_ask(plain, me, Duration::from_secs(60)).unwrap();
        let lines: Vec<Value> = standing_lines()
            .into_iter()
            .map(|(_, line)| line)
            .chain(key_and_feed_lines().into_iter().map(|(line, _)| line))
            .chain([json!({"method": "requestConnection", "service": "googlecalendar"})])
            .collect();
        let call = |t: &TokenTable, token: &str, line: &Value| {
            let mut l = line.clone();
            l["token"] = json!(token);
            authorize(t, l.to_string().as_bytes(), peer(me))
        };
        let refusals: Vec<_> = lines.iter().map(|line| call(&before, &token, line)).collect();
        assert!(refusals.iter().all(Result::is_err), "{refusals:?}");
        let check = |after: &TokenTable| {
            assert_eq!(after.resolve(&token, peer(me)), Some(roomed.clone()));
            for (line, refusal) in lines.iter().zip(&refusals) {
                assert_eq!(&call(after, &token, line), refusal, "{line}");
                assert!(call(after, &plain_token, line).is_ok(), "a run in no room: {line}");
            }
        };
        let after = TokenTable::persisted(path.clone(), |_| true);
        check(&after);
        after.insert_ask(ask_identity("echo", "s3", None), me, Duration::from_secs(60)).unwrap();
        check(&TokenTable::persisted(path.clone(), |_| true));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    // What `load_saved` makes of the `room` of a record: none for a record without one, the string as it is (empty too),
    // and no token at all for anything else.
    #[test]
    fn a_kept_records_room_loads_as_written_or_not_at_all() {
        let path = saved_file();
        let me = std::process::id();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let load = |room: Option<Value>| {
            let ends = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() + 60;
            let mut record = json!({"digest": hex(&digest("tok")), "pid": me, "expires": ends, "agent": "echo",
                "session": "run:o:s1", "runId": "r1"});
            if let Some(room) = room {
                record["room"] = room;
            }
            std::fs::write(&path, json!([record]).to_string()).unwrap();
            TokenTable::persisted(path.clone(), |_| true).resolve("tok", peer(me)).map(|i| i.room)
        };
        assert_eq!(load(None), Some(None));
        assert_eq!(load(Some(Value::Null)), Some(None));
        assert_eq!(load(Some(json!("grp1"))), Some(Some("grp1".to_owned())));
        assert_eq!(load(Some(json!(""))), Some(Some(String::new())));
        for wrong in [json!(1), json!(false), json!(["grp1"]), json!({"room": "grp1"})] {
            assert_eq!(load(Some(wrong.clone())), None, "{wrong}");
        }
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_kept_token_whose_run_ended_or_expired_does_not_come_back() {
        let path = saved_file();
        let me = std::process::id();
        let t = TokenTable::persisted(path.clone(), |_| true);
        let gone = t.insert_ask(ask_identity("echo", "s1", None), me, Duration::from_secs(60)).unwrap();
        // a run whose process ended while the host was down
        assert_eq!(TokenTable::persisted(path.clone(), |_| false).len(), 0);
        // a reaped token leaves the file
        t.entries.locked().values_mut().for_each(|e| e.expires = Some(a_second_ago()));
        assert_eq!(t.reap(|_| true).len(), 1);
        assert_eq!(TokenTable::persisted(path.clone(), |_| true).resolve(&gone, PeerInfo { pid: Some(me) }), None);
        // a record past its end, or garbage, is skipped
        let ended = json!([{"digest": hex(&digest(&gone)), "pid": me, "expires": 1, "agent": "echo",
            "session": "run:o:s1", "runId": "r1"}]);
        std::fs::write(&path, ended.to_string()).unwrap();
        assert_eq!(TokenTable::persisted(path.clone(), |_| true).len(), 0);
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(TokenTable::persisted(path.clone(), |_| true).len(), 0);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_run_owned_token_is_never_kept() {
        let path = saved_file();
        let t = Arc::new(TokenTable::persisted(path.clone(), |_| true));
        let grant = RunGrant::issue(&t, ask_identity("echo", "s1", None)).unwrap();
        grant.bind_local(std::process::id());
        t.insert_ask(ask_identity("echo", "s2", None), std::process::id(), Duration::from_secs(60)).unwrap();
        assert_eq!(TokenTable::persisted(path.clone(), |_| true).len(), 1);
        drop(grant);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_yes_lasts_a_day_and_a_no_verdict_one_a_few_minutes() {
        let t = open_table();
        t.keep_once("run", "long".into(), false);
        t.keep_once("run", "short".into(), true);
        let ends = t.onces.locked().clone();
        let left = |k: &str| ends[&("run".to_owned(), k.to_owned())] - Instant::now();
        assert!(left("long") > Duration::from_secs(23 * 3600) && left("long") <= Duration::from_secs(24 * 3600));
        assert!(left("short") > Duration::from_secs(590) && left("short") <= Duration::from_secs(600));
        // an end that has passed is no yes, and is dropped by the next one
        t.onces.locked().insert(("run".into(), "old".into()), a_second_ago());
        assert!(!t.take_once("run", "old"));
        t.onces.locked().insert(("run".into(), "old".into()), a_second_ago());
        t.keep_once("run", "new".into(), false);
        assert!(!t.onces.locked().contains_key(&("run".to_owned(), "old".to_owned())));
    }

    #[test]
    fn an_owner_token_can_ask_for_a_card_but_reads_nothing() {
        let t = open_table();
        let owner = ask_identity("echo", "s1", None);
        let token = t.insert_ask(owner.clone(), 5, Duration::from_secs(60)).unwrap();
        let line = json!({"token": token, "method": "requestPermission", "tool": "Bash", "input": {"command": "ls"}});
        let job = authorize(&t, line.to_string().as_bytes(), peer(5)).unwrap();
        assert_eq!(job.identity, owner);
        assert_eq!(
            job.ask,
            Some(Ask {
                tool: "Bash".into(),
                input: json!({"command": "ls"}),
                auto_denied: None,
                claude_session: String::new()
            })
        );
        assert!(authorize(&t, &req(&token, "requestPermission", &json!([])), peer(5)).is_err(), "no tool, no ask");
        // Recall is not a host.sock method at all (the core's run socket answers it, for a guest's token only).
        assert_eq!(
            authorize(&t, &req(&token, "recall", &json!(["zebra"])), peer(5)),
            Err(Response::refused("unknown method"))
        );
        // Only from the process it was issued for, and not after it ends.
        assert!(authorize(&t, line.to_string().as_bytes(), peer(6)).is_err());
        assert!(t.revoke_token(&token) && !t.revoke_token(&token));
        assert!(authorize(&t, line.to_string().as_bytes(), peer(5)).is_err());
        // Its own environment names: `KITH_RUN_TOKEN` stays the sign of a guest to `kith recall`.
        let g = RunGrant::issue(&t, owner).unwrap();
        let env = g.env(Path::new("/s"));
        assert_eq!((env[0].0.as_str(), env[1].0.as_str()), (ASK_TOKEN_ENV, ASK_SOCKET_ENV));
    }

    #[test]
    fn only_an_owner_token_asks_for_the_card_history() {
        let t = open_table();
        let token = t.insert_ask(ask_identity("echo", "s1", None), 5, Duration::from_secs(60)).unwrap();
        let line = json!({"token": token, "method": "cardsHistory", "limit": 9000});
        let job = authorize(&t, line.to_string().as_bytes(), peer(5)).unwrap();
        assert_eq!(job.access, Some(AccessCall::History(500)), "the limit is capped");
        assert_eq!(job.identity.agent, "echo", "the agent is the token's");
        let g = RunGrant::issue(&t, id("sam")).unwrap();
        g.bind_local(6);
        let guest = json!({"token": g.token, "method": "cardsHistory"});
        assert_eq!(authorize(&t, guest.to_string().as_bytes(), peer(6)), Err(Response::refused("not authorized")));
    }

    #[test]
    fn only_an_owner_token_can_ask_about_a_call_auto_mode_blocked() {
        let t = open_table();
        let owner = ask_identity("echo", "s1", None);
        let token = t.insert_ask(owner, 5, Duration::from_secs(60)).unwrap();
        let line = |extra: Value| {
            let mut v =
                json!({"token": token, "method": "requestPermission", "tool": "Bash", "input": {"command": "ls"}});
            v["autoMode"] = extra;
            v.to_string()
        };
        let job = authorize(&t, line(json!({"reason": "[Data Exfiltration]"})).as_bytes(), peer(5)).unwrap();
        assert_eq!(job.ask.unwrap().auto_denied.as_deref(), Some("[Data Exfiltration]"));
        let job = authorize(&t, line(json!({"reason": "[Data Exfiltration]", "session": "c-1"})).as_bytes(), peer(5))
            .unwrap();
        assert_eq!(job.ask.unwrap().claude_session, "c-1");
        for bad in [
            json!({}),
            json!({"reason": 1}),
            json!("x"),
            json!({"reason": "x".repeat(MAX_ARG_LEN + 1)}),
            json!({"reason": "x", "session": 1}),
        ] {
            assert_eq!(authorize(&t, line(bad).as_bytes(), peer(5)), Err(Response::refused("bad request")));
        }
        // A guest's token (an invited person's or a bot guest's) never opens one, and gets the same refusal as any other
        // token failure.
        let g = RunGrant::issue(&t, id("sam")).unwrap();
        g.bind_local(6);
        let guest = json!({"token": g.token, "method": "requestPermission", "tool": "Bash", "input": {"command": "ls"},
                           "autoMode": {"reason": "[Data Exfiltration]"}});
        assert_eq!(authorize(&t, guest.to_string().as_bytes(), peer(6)), Err(Response::refused("not authorized")));
        let plain =
            json!({"token": g.token, "method": "requestPermission", "tool": "Bash", "input": {"command": "ls"}});
        assert!(authorize(&t, plain.to_string().as_bytes(), peer(6)).is_ok(), "an ordinary ask of a guest still works");
    }

    #[test]
    fn only_an_owner_token_can_ask_for_a_key() {
        let t = open_table();
        let owner = ask_identity("echo", "s1", None);
        let token = t.insert_ask(owner.clone(), 5, Duration::from_secs(60)).unwrap();
        let line = json!({"token": token, "method": "requestSecret", "service": "github", "purpose": "pull requests"});
        let job = authorize(&t, line.to_string().as_bytes(), peer(5)).unwrap();
        assert_eq!(job.identity, owner);
        assert_eq!(job.access, Some(AccessCall::Secret(json!({"service": "github", "purpose": "pull requests"}))));
        let no_service = json!({"token": token, "method": "requestSecret"});
        assert_eq!(authorize(&t, no_service.to_string().as_bytes(), peer(5)), Err(Response::refused("bad request")));
        let long = json!({"token": token, "method": "requestSecret", "service": "x".repeat(MAX_ARG_LEN + 1)});
        assert!(authorize(&t, long.to_string().as_bytes(), peer(5)).is_err());
        // Blocks pass as a list (the Feed checks them), over the 4 KiB a string argument may be; anything else is refused.
        let big = "x".repeat(MAX_ARG_LEN * 4);
        let blocks = json!([{"type": "text", "md": big}]);
        let stack = json!({"token": token, "method": "feedPost", "kind": "k", "title": "t", "blocks": blocks});
        let job = authorize(&t, stack.to_string().as_bytes(), peer(5)).unwrap();
        assert_eq!(job.access, Some(AccessCall::Post(json!({"kind": "k", "title": "t", "blocks": blocks}))));
        for bad in [json!("x"), json!({"type": "text"}), json!(5)] {
            let line = json!({"token": token, "method": "feedPost", "kind": "k", "title": "t", "blocks": bad});
            assert_eq!(authorize(&t, line.to_string().as_bytes(), peer(5)), Err(Response::refused("bad request")));
        }
        let huge = json!([{"type": "text", "md": "x".repeat(MAX_REQUEST)}]);
        let line = json!({"token": token, "method": "feedPost", "kind": "k", "title": "t", "blocks": huge});
        assert_eq!(authorize(&t, line.to_string().as_bytes(), peer(5)), Err(Response::refused("request too large")));
        // A guest's run (an invited person's or a bot guest's) is not authorized, whatever it sends.
        let g = RunGrant::issue(&t, id("sam")).unwrap();
        g.bind_local(6);
        let guest = json!({"token": g.token, "method": "requestSecret", "service": "github", "purpose": "x"});
        assert_eq!(authorize(&t, guest.to_string().as_bytes(), peer(6)), Err(Response::refused("not authorized")));
    }

    #[test]
    fn only_an_owner_run_outside_a_room_can_ask_for_a_connection() {
        let t = open_table();
        let owner = ask_identity("echo", "s1", None);
        let token = t.insert_ask(owner.clone(), 5, Duration::from_secs(60)).unwrap();
        let line = json!({"token": token, "method": "requestConnection", "service": "googlecalendar", "why": "plan"});
        let job = authorize(&t, line.to_string().as_bytes(), peer(5)).unwrap();
        assert_eq!(job.identity, owner);
        assert_eq!(job.access, Some(AccessCall::Connect(json!({"service": "googlecalendar", "why": "plan"}))));
        let no_service = json!({"token": token, "method": "requestConnection"});
        assert_eq!(authorize(&t, no_service.to_string().as_bytes(), peer(5)), Err(Response::refused("bad request")));
        // An owner channel run in a group carries its room (`owner_env_identity`, as the channels start it): told to ask the
        // owner, no card.
        let roomed = owner_env_identity("echo", "s2", None, true, Some("grp1".into()));
        assert_eq!(roomed.room.as_deref(), Some("grp1"));
        let token = t.insert_ask(roomed, 7, Duration::from_secs(60)).unwrap();
        let line = json!({"token": token, "method": "requestConnection", "service": "googlecalendar"});
        assert_eq!(
            authorize(&t, line.to_string().as_bytes(), peer(7)),
            Err(Response::refused("ask the owner to connect it"))
        );
        // A guest's run (an invited person's, a member's, a room person's or a bot guest's) gets the same words.
        let g = RunGrant::issue(&t, id("sam")).unwrap();
        g.bind_local(6);
        let guest = json!({"token": g.token, "method": "requestConnection", "service": "googlecalendar"});
        assert_eq!(
            authorize(&t, guest.to_string().as_bytes(), peer(6)),
            Err(Response::refused("ask the owner to connect it"))
        );
    }

    #[test]
    fn only_an_owner_token_can_post_to_the_feed_and_only_its_known_arguments_get_through() {
        let t = open_table();
        let token = t.insert_ask(ask_identity("echo", "s1", None), 5, Duration::from_secs(60)).unwrap();
        let line = json!({"token": token, "method": "feedPost", "kind": "number", "title": "Users", "line": "up",
                          "number": {"value": 3, "unit": "k", "extra": 1}, "agent": "someone-else", "chat": "c1"});
        let job = authorize(&t, line.to_string().as_bytes(), peer(5)).unwrap();
        assert_eq!(job.identity.agent, "echo", "the author is the token's");
        assert_eq!(
            job.access,
            Some(AccessCall::Post(json!({
                "kind": "number", "title": "Users", "line": "up",
                "number": {"value": 3, "unit": "k", "delta": null}
            }))),
            "agent, chat and anything unknown are dropped"
        );
        let long = json!({"token": token, "method": "feedPost", "kind": "k", "title": "x".repeat(MAX_ARG_LEN + 1)});
        assert_eq!(authorize(&t, long.to_string().as_bytes(), peer(5)), Err(Response::refused("bad request")));
        let not_text = json!({"token": token, "method": "feedPost", "kind": "k", "title": 5});
        assert_eq!(authorize(&t, not_text.to_string().as_bytes(), peer(5)), Err(Response::refused("bad request")));
        let bad_number =
            json!({"token": token, "method": "feedPost", "kind": "k", "title": "t", "number": {"value": "3"}});
        assert_eq!(authorize(&t, bad_number.to_string().as_bytes(), peer(5)), Err(Response::refused("bad request")));
        // A guest's run (an invited person's or a bot guest's) is not authorized, whatever it sends.
        let g = RunGrant::issue(&t, id("sam")).unwrap();
        g.bind_local(6);
        let guest = json!({"token": g.token, "method": "feedPost", "kind": "k", "title": "t"});
        assert_eq!(authorize(&t, guest.to_string().as_bytes(), peer(6)), Err(Response::refused("not authorized")));
    }

    #[test]
    fn a_room_person_run_may_post_and_nothing_of_the_request_names_where() {
        let t = open_table();
        let room_id = |person: &str, members: &[&str]| RunIdentity {
            room: Some("grp1".into()),
            members: members.iter().map(|m| (*m).to_owned()).collect(),
            trigger: Some("e-1".into()),
            interactive: false,
            schedule: None,
            owner_channel: false,
            team: None,
            ..id(person)
        };
        let g = RunGrant::issue(&t, room_id("room-grp1-9", &["ann"])).unwrap();
        g.bind_local(6);
        let line = json!({"token": g.token, "method": "feedPost", "kind": "number", "title": "Cut", "line": "ready",
                          "agent": "other", "chat": "grp2", "room": "grp2", "entry": "e-9", "trigger": "e-9"});
        let job = authorize(&t, line.to_string().as_bytes(), peer(6)).unwrap();
        assert_eq!(job.identity.agent, "echo", "the author is the token's");
        assert_eq!(job.identity.room.as_deref(), Some("grp1"), "the room is the token's");
        assert_eq!(job.identity.trigger.as_deref(), Some("e-1"), "the source message is the token's");
        assert_eq!(
            job.access,
            Some(AccessCall::Post(json!({"kind": "number", "title": "Cut", "line": "ready"}))),
            "the request's agent, chat, room and entry are dropped"
        );
        // An invitee's own run, a room-shaped token with nobody it is for, and a room person without a room are refused.
        let refused: [(&str, &[&str], Option<&str>); 3] =
            [("sam", &["ann"], Some("grp1")), ("room-grp1-9", &[], Some("grp1")), ("room-grp1-9", &["ann"], None)];
        for (i, (person, members, room)) in refused.into_iter().enumerate() {
            let mut who = room_id(person, members);
            who.room = room.map(str::to_owned);
            who.run_id = format!("r-{i}");
            let g = RunGrant::issue(&t, who).unwrap();
            g.bind_local(7);
            let line = json!({"token": g.token, "method": "feedPost", "kind": "k", "title": "t"});
            assert_eq!(authorize(&t, line.to_string().as_bytes(), peer(7)), Err(Response::refused("not authorized")));
        }
    }

    fn follow_up_line() -> Value {
        json!({"method": "followUp", "at": 1_900_000_000_000_i64, "reason": "r", "task": "t"})
    }

    // Each line a group's text must not reach: a follow-up, asking another agent (`ask_agent`) and a standing job
    // (`routine_add`).
    fn standing_lines() -> [(&'static str, Value); 3] {
        [
            ("followUp", follow_up_line()),
            ("askAgent", json!({"method": "askAgent", "agent": "coder", "task": "t"})),
            ("routineAdd", json!({"method": "routineAdd", "every": 3600, "task": "t"})),
        ]
    }

    // A key card and the Feed, each with what a group's run is told.
    fn key_and_feed_lines() -> [(Value, String); 4] {
        [
            (json!({"method": "requestSecret", "service": "github", "purpose": "x"}), room_secret_refusal("the owner")),
            (json!({"method": "feedPost", "kind": "k", "title": "t"}), FEED_ROOM_REFUSAL.to_owned()),
            (json!({"method": "feedTopics"}), FEED_ROOM_REFUSAL.to_owned()),
            (json!({"method": "feedEnd", "topic": "x"}), FEED_ROOM_REFUSAL.to_owned()),
        ]
    }

    // An owner run of a group channel thread carries the room in its token, so a follow-up, an ask of another agent and a
    // routine set from it are refused: its own channel run (KITH_ROOM is the group's `<connection>:<chat>`), a card's
    // resume or a wake (no KITH_ROOM; the room comes from the thread record), and a thread with no private mark and no
    // chat (`channel:<key>`). The owner's private thread (KITH_ROOM its 1:1, or a resume of it) still sets a follow-up.
    #[test]
    fn an_owner_run_in_a_group_carries_the_room_and_cannot_set_a_follow_up() {
        let t = open_table();
        let group = crate::agent::hq::room_of("echo", None, Some("telegram:-1001"));
        let private = crate::agent::hq::room_of("echo", None, None);
        assert_eq!(owner_group_room(None, Some(private.clone())), None, "a 1:1 is no group");
        assert_eq!(owner_group_room(None, Some(String::new())), None);
        assert_eq!(owner_group_room(None, None), None);
        assert_eq!(owner_group_room(Some(ThreadRoom::Private), Some(group.clone())), None, "the thread record wins");
        let pid = std::cell::Cell::new(10);
        let call = |room: Option<String>, owner_channel: bool, line: Value| {
            pid.set(pid.get() + 1);
            let who = owner_env_identity("echo", "wk#1", None, owner_channel, room);
            let mut l = line;
            l["token"] = json!(t.insert_ask(who, pid.get(), Duration::from_secs(60)).unwrap());
            authorize(&t, l.to_string().as_bytes(), peer(pid.get()))
        };
        let follow_up = follow_up_line();
        let ask = |room: Option<String>, owner_channel: bool| call(room, owner_channel, follow_up.clone());
        // Each is judged on the token the real mint gave.
        let lines = standing_lines();
        let refused = |room: Option<String>, what: &str| {
            for (method, line) in &lines {
                let Err(Response::Line(got)) = call(room.clone(), false, line.clone()) else {
                    panic!("{what}: {method} was not refused")
                };
                assert_eq!(
                    (got["ok"].clone(), got["reason"].as_str()),
                    (json!(false), Some("room")),
                    "{what}: {method}"
                );
            }
        };
        refused(owner_group_room(None, Some(group.clone())), "the group's channel run");
        refused(owner_group_room(Some(ThreadRoom::Group(group.clone())), None), "a resumed group thread");
        refused(
            owner_group_room(Some(ThreadRoom::Group("channel:t:1".to_owned())), None),
            "a thread with no mark and no chat",
        );
        let job =
            ask(owner_group_room(None, Some(private)), true).expect("the owner's private thread sets a follow-up");
        assert_eq!((job.identity.room, job.identity.owner_channel), (None, true));
        let job = ask(owner_group_room(Some(ThreadRoom::Private), None), false)
            .expect("a resumed private thread sets a follow-up");
        assert_eq!(job.identity.room, None);
    }

    // An owner run in a group room (a channel run, a resumed group thread, a `kith` run the kernel started with KITH_ROOM)
    // raises no key card and neither posts to, reads nor ends topics on the owner's Feed; the owner's private thread does.
    #[test]
    fn an_owner_run_in_a_group_asks_no_key_and_uses_no_feed() {
        let t = open_table();
        let group = crate::agent::hq::room_of("echo", None, Some("telegram:-1001"));
        let private = crate::agent::hq::room_of("echo", None, None);
        let pid = std::cell::Cell::new(40);
        let call = |room: Option<String>, line: &Value| {
            pid.set(pid.get() + 1);
            let who = owner_env_identity("echo", "wk#1", None, false, room);
            let mut l = line.clone();
            l["token"] = json!(t.insert_ask(who, pid.get(), Duration::from_secs(60)).unwrap());
            authorize(&t, l.to_string().as_bytes(), peer(pid.get()))
        };
        let lines = key_and_feed_lines();
        for room in [
            owner_group_room(None, Some(group.clone())),
            owner_group_room(Some(ThreadRoom::Group(group.clone())), None),
        ] {
            for (line, why) in &lines {
                assert_eq!(call(room.clone(), line), Err(Response::refused(why)), "{line}");
            }
        }
        for (line, _) in &lines {
            assert!(call(owner_group_room(None, Some(private.clone())), line).is_ok(), "the owner's own chat: {line}");
        }
    }

    // I6: a room's run that asks for a key opens no card and is told why; a plain guest's is still "not authorized".
    #[test]
    fn a_room_runs_secret_ask_is_refused_with_its_own_words() {
        let t = open_table();
        let room_run = |person: &str, members: &[&str]| RunIdentity {
            room: Some("grp1".into()),
            members: members.iter().map(|m| (*m).to_owned()).collect(),
            ..id(person)
        };
        let g = RunGrant::issue(&t, room_run(&crate::chat::room_turn::room_person_id("grp1", 9), &["ann"])).unwrap();
        g.bind_local(6);
        let line = json!({"token": g.token, "method": "requestSecret", "service": "github", "purpose": "x"});
        assert_eq!(
            authorize(&t, line.to_string().as_bytes(), peer(6)),
            Err(Response::refused(&room_secret_refusal("the owner"))),
            "no card, and a reason the agent can pass on"
        );
        let said = room_secret_refusal("Ann");
        assert!(said.contains("needs Ann, and that Ann can give you the key in your own chat with Ann"), "{said}");
        assert!(!said.contains("Kai"), "the owner is named from the record, never a literal");
        let mut plain = room_run("sam", &[]);
        plain.run_id = "r-plain".into();
        let g = RunGrant::issue(&t, plain).unwrap();
        g.bind_local(7);
        let line = json!({"token": g.token, "method": "requestSecret", "service": "github", "purpose": "x"});
        assert_eq!(authorize(&t, line.to_string().as_bytes(), peer(7)), Err(Response::refused("not authorized")));
    }

    // `feedTopics` and `feedEnd` are the owner run's alone: the room person's run that may `feedPost` is refused them, as
    // are an invitee's and a bot's, and the agent is the token's, never the request's.
    #[test]
    fn feed_topics_and_end_are_for_an_owner_token_alone_and_the_agent_is_the_tokens() {
        let t = open_table();
        let token = t.insert_ask(ask_identity("echo", "s1", None), 5, Duration::from_secs(60)).unwrap();
        let line = json!({"token": token, "method": "feedTopics", "agent": "other"});
        let job = authorize(&t, line.to_string().as_bytes(), peer(5)).unwrap();
        assert_eq!((job.identity.agent.as_str(), job.access), ("echo", Some(AccessCall::Topics)));
        let end = json!({"token": token, "method": "feedEnd", "topic": "trip", "agent": "other"});
        let job = authorize(&t, end.to_string().as_bytes(), peer(5)).unwrap();
        assert_eq!(job.access, Some(AccessCall::EndTopic("trip".into())));
        let no_topic = json!({"token": token, "method": "feedEnd"});
        assert_eq!(authorize(&t, no_topic.to_string().as_bytes(), peer(5)), Err(Response::refused("bad request")));
        // A room person's run (which may post), an invitee's and a bot's are all refused, and told nothing more.
        for (i, (person, room)) in
            [("room-grp1-9", Some("grp1")), ("sam", Some("grp1")), ("bot-ab12", None)].into_iter().enumerate()
        {
            let mut who = id(person);
            who.room = room.map(str::to_owned);
            who.members = vec!["ann".into()];
            who.run_id = format!("r-{i}");
            let g = RunGrant::issue(&t, who).unwrap();
            g.bind_local(7 + u32::try_from(i).unwrap());
            for l in [
                json!({"token": g.token, "method": "feedTopics"}),
                json!({"token": g.token, "method": "feedEnd", "topic": "trip"}),
            ] {
                let peer = peer(7 + u32::try_from(i).unwrap());
                assert_eq!(
                    authorize(&t, l.to_string().as_bytes(), peer),
                    Err(Response::refused("not authorized")),
                    "{person}"
                );
            }
        }
    }

    // A topic's `basis` and `until` ride on `feedPost`: whole numbers or text, nothing else.
    #[test]
    fn feed_post_carries_basis_and_until_as_numbers_or_text_and_refuses_the_rest() {
        let t = open_table();
        let token = t.insert_ask(ask_identity("echo", "s1", None), 5, Duration::from_secs(60)).unwrap();
        let ok = json!({"token": token, "method": "feedPost", "kind": "k", "title": "t", "fold": "trip", "basis": 3,
                        "until": "2026-12-20T00:00:00+11:00"});
        let job = authorize(&t, ok.to_string().as_bytes(), peer(5)).unwrap();
        let Some(AccessCall::Post(post)) = job.access else { panic!("not a post") };
        assert_eq!((post["basis"].as_i64(), post["until"].as_str()), (Some(3), Some("2026-12-20T00:00:00+11:00")));
        for bad in [json!({"basis": "3"}), json!({"basis": [1]}), json!({"until": true}), json!({"until": {"at": 1}})] {
            let mut line = json!({"token": token, "method": "feedPost", "kind": "k", "title": "t"});
            line.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
            assert_eq!(authorize(&t, line.to_string().as_bytes(), peer(5)), Err(Response::refused("bad request")));
        }
    }

    // `followUp`, `followUps`, `followUpCancel` (runauth/followups.rs) have no room exception: a guest, a room person and a
    // room-named owner token are refused, and agent, chat and `ownerRequested` in a request are never read.
    #[test]
    fn follow_up_methods_are_for_an_owner_token_alone_and_take_nothing_of_who_from_the_request() {
        let t = open_table();
        let token = t.insert_ask(ask_identity("echo", "s1", None), 5, Duration::from_secs(60)).unwrap();
        let line = json!({"token": token, "method": "followUp", "at": 1_900_000_000_000_i64, "reason": "look", "task": "t",
                          "agent": "other", "chat": "c9", "ownerRequested": true, "requestedBy": "owner"});
        let job = authorize(&t, line.to_string().as_bytes(), peer(5)).unwrap();
        assert_eq!(job.identity.agent, "echo", "the agent is the token's");
        let Some(AccessCall::FollowUp(followups::Call::Create(args))) = job.access else { panic!("not a create") };
        assert!(!args.self_only && args.at == 1_900_000_000_000, "nothing of agent, chat or ownerRequested is read");
        for method in ["followUps", "followUpCancel"] {
            let l = json!({"token": token, "method": method, "id": "x"});
            assert!(authorize(&t, l.to_string().as_bytes(), peer(5)).is_ok(), "{method}");
        }
        let bad = json!({"token": token, "method": "followUp", "at": "soon", "reason": "r", "task": "t"});
        let shape = || match authorize(&t, bad.to_string().as_bytes(), peer(5)) {
            Err(Response::Line(v)) => {
                (v["ok"].clone(), v["reason"].as_str().map(str::to_owned), v["detail"].is_string())
            }
            other => panic!("not a refusal line: {other:?}"),
        };
        assert_eq!(shape(), (json!(false), Some("bad-input".into()), true));
        // A CJK task of 2000 characters is 6000 bytes: the character cap decides, not the byte limit of the other methods.
        let cjk = json!({"token": token, "method": "followUp", "at": 1_900_000_000_000_i64, "reason": "r", "task": "字".repeat(2000)});
        assert!(authorize(&t, cjk.to_string().as_bytes(), peer(5)).is_ok());
        // A guest's token (an invited person's or a bot guest's), a room person's and a room-named owner token: refused.
        let mut room_owner = ask_identity("echo", "s2", None);
        room_owner.room = Some("grp1".into());
        let room_owner = t.insert_ask(room_owner, 8, Duration::from_secs(60)).unwrap();
        let g = RunGrant::issue(&t, id("sam")).unwrap();
        g.bind_local(6);
        let room =
            RunGrant::issue(&t, RunIdentity { room: Some("grp1".into()), run_id: "rr".into(), ..id("room-grp1-9") })
                .unwrap();
        room.bind_local(7);
        for (tok, pid, why) in [
            (g.token.as_str(), 6, "not-owner"),
            (room.token.as_str(), 7, "not-owner"),
            (room_owner.as_str(), 8, "room"),
        ] {
            for method in ["followUp", "followUps", "followUpCancel"] {
                let l = json!({"token": tok, "method": method, "at": 1_900_000_000_000_i64, "reason": "r", "task": "t", "id": "x"});
                let Err(Response::Line(got)) = authorize(&t, l.to_string().as_bytes(), peer(pid)) else {
                    panic!("{method} was not refused as a line")
                };
                assert_eq!((got["ok"].clone(), got["reason"].as_str()), (json!(false), Some(why)), "{method}");
            }
        }
    }

    // `routineAdd`, `routines`, `routineRemove` (runauth/routines.rs): the follow-ups' rules for the token, and what the request
    // may name is the task and the time alone: a webhook or event trigger, a person and a harness are not read.
    #[test]
    fn an_owners_routine_methods_take_nothing_of_who_from_the_request() {
        let t = open_table();
        let token = t.insert_ask(ask_identity("echo", "s1", None), 5, Duration::from_secs(60)).unwrap();
        let line = json!({"token": token, "method": "routineAdd", "task": "t", "cron": "0 8 * * *", "agent": "other",
                          "person": "sam", "harness": "claude", "model": "m", "effort": "max", "ownerRequested": true});
        let job = authorize(&t, line.to_string().as_bytes(), peer(5)).unwrap();
        assert_eq!(job.identity.agent, "echo", "the agent is the token's");
        let want = routines::Call::Add(Box::new(routines::AddArgs {
            task: "t".into(),
            when: routines::When::Cron { expr: "0 8 * * *".into(), tz: None },
            id: None,
            name: None,
            timeout: None,
        }));
        assert_eq!(job.access, Some(AccessCall::Routine(want)));
        for method in ["routines", "routineRemove"] {
            let l = json!({"token": token, "method": method, "id": "x"});
            assert!(authorize(&t, l.to_string().as_bytes(), peer(5)).is_ok(), "{method}");
        }
        // No webhook, no event, two times at once, no time: not a routine.
        for bad in [
            json!({"trigger": {"type": "webhook"}}),
            json!({"trigger": {"type": "event", "source": "github", "event": "push"}}),
            json!({"cron": "0 8 * * *", "every": 600}),
            json!({"every": "soon"}),
            json!({"cron": "0 8 * * *", "timeout": 0}),
            json!({}),
        ] {
            let mut l = json!({"token": token, "method": "routineAdd", "task": "t"});
            l.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
            let Err(Response::Line(got)) = authorize(&t, l.to_string().as_bytes(), peer(5)) else {
                panic!("{bad} was not refused as a line")
            };
            assert_eq!(got["reason"], "bad-input", "{bad}");
        }
        // A guest's token, a room person's and a room-named owner token: refused, as the follow-ups' are.
        let mut room_owner = ask_identity("echo", "s2", None);
        room_owner.room = Some("grp1".into());
        let room_owner = t.insert_ask(room_owner, 8, Duration::from_secs(60)).unwrap();
        let g = RunGrant::issue(&t, id("sam")).unwrap();
        g.bind_local(6);
        let room =
            RunGrant::issue(&t, RunIdentity { room: Some("grp1".into()), run_id: "rr".into(), ..id("room-grp1-9") })
                .unwrap();
        room.bind_local(7);
        // (A guest's own path, `person_routines.rs`: this run was given no key.)
        for (tok, pid, why) in
            [(g.token.as_str(), 6, "not-here"), (room.token.as_str(), 7, "room"), (room_owner.as_str(), 8, "room")]
        {
            for method in ["routineAdd", "routines", "routineRemove"] {
                let l = json!({"token": tok, "method": method, "task": "t", "cron": "0 8 * * *", "id": "x"});
                let Err(Response::Line(got)) = authorize(&t, l.to_string().as_bytes(), peer(pid)) else {
                    panic!("{method} was not refused as a line")
                };
                assert_eq!((got["ok"].clone(), got["reason"].as_str()), (json!(false), Some(why)), "{method}");
            }
        }
    }

    // `askAgent` (runauth/ask_agent.rs): an owner token alone, never a room's; the asking agent is the token's, and the request
    // names only the agent, the task and `wait`.
    #[test]
    fn ask_agent_is_for_an_owner_token_alone_and_takes_nothing_of_who_from_the_request() {
        let t = open_table();
        let token = t.insert_ask(ask_identity("echo", "s1", None), 5, Duration::from_secs(60)).unwrap();
        let line = json!({"token": token, "method": "askAgent", "agent": "coder", "task": "t", "caller": "other",
                          "person": "sam", "harness": "claude", "model": "m"});
        let job = authorize(&t, line.to_string().as_bytes(), peer(5)).unwrap();
        assert_eq!(job.identity.agent, "echo", "the asking agent is the token's");
        let want = ask_agent::Call { agent: "coder".into(), task: "t".into(), wait: false };
        assert_eq!(job.access, Some(AccessCall::AskAgent(want)));
        for bad in [
            json!({"agent": "coder"}),
            json!({"task": "t"}),
            json!({"agent": "../x", "task": "t"}),
            json!({"agent": "coder", "task": "x".repeat(4001)}),
            json!({"agent": "coder", "task": "t", "wait": "yes"}),
        ] {
            let mut l = json!({"token": token, "method": "askAgent"});
            l.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
            let Err(Response::Line(got)) = authorize(&t, l.to_string().as_bytes(), peer(5)) else {
                panic!("{bad} was not refused as a line")
            };
            assert_eq!(got["reason"], "bad-input", "{bad}");
        }
        // A guest's token, a room person's and a room-named owner token: refused.
        let mut room_owner = ask_identity("echo", "s2", None);
        room_owner.room = Some("grp1".into());
        let room_owner = t.insert_ask(room_owner, 8, Duration::from_secs(60)).unwrap();
        let g = RunGrant::issue(&t, id("sam")).unwrap();
        g.bind_local(6);
        let room =
            RunGrant::issue(&t, RunIdentity { room: Some("grp1".into()), run_id: "rr".into(), ..id("room-grp1-9") })
                .unwrap();
        room.bind_local(7);
        for (tok, pid, why) in [
            (g.token.as_str(), 6, "not-owner"),
            (room.token.as_str(), 7, "not-owner"),
            (room_owner.as_str(), 8, "room"),
        ] {
            let l = json!({"token": tok, "method": "askAgent", "agent": "coder", "task": "t"});
            let Err(Response::Line(got)) = authorize(&t, l.to_string().as_bytes(), peer(pid)) else {
                panic!("askAgent was not refused as a line")
            };
            assert_eq!((got["ok"].clone(), got["reason"].as_str()), (json!(false), Some(why)));
        }
    }

    #[test]
    fn a_room_person_run_gets_no_other_owner_method() {
        let t = open_table();
        let who = RunIdentity {
            room: Some("grp1".into()),
            members: vec!["ann".into()],
            trigger: Some("e-1".into()),
            interactive: false,
            schedule: None,
            owner_channel: false,
            team: None,
            ..id("room-grp1-9")
        };
        let g = RunGrant::issue(&t, who).unwrap();
        g.bind_local(8);
        // The one other refusal with its own words (I6): a key can't be asked for in a room with guests.
        let secret = json!({"token": g.token, "method": "requestSecret", "service": "github", "purpose": "x"});
        assert_eq!(
            authorize(&t, secret.to_string().as_bytes(), peer(8)),
            Err(Response::refused(&room_secret_refusal("the owner")))
        );
        for line in [
            json!({"token": g.token, "method": "consumeOnce", "tool": "Bash", "input": {}}),
            json!({"token": g.token, "method": "cardsHistory"}),
        ] {
            assert_eq!(authorize(&t, line.to_string().as_bytes(), peer(8)), Err(Response::refused("not authorized")));
        }
    }

    #[test]
    fn sessions_are_per_conversation_and_their_prefixes_cannot_overlap() {
        // Another thread of one chat is another session (C8).
        assert_ne!(session_of("sam", "t1"), session_of("sam", "t2"));
        // A person whose id is `owner`, or whose id ends like another's session starts, is not the owner's run or
        // another person.
        assert_ne!(session_of("owner", "x"), ask_identity("echo", "x", None).session);
        assert_ne!(session_of("a", "b:c"), session_of("a:b", "c"));
        assert!(ask_identity("echo", "g:1:sam:x", None).session.starts_with("run:o:"));
        assert!(session_of("owner", "x").starts_with("run:g:"));
    }

    #[test]
    fn an_api_issued_token_ends_with_its_process_or_its_time() {
        let t = open_table();
        let (a, b) = (ask_identity("echo", "a", None), ask_identity("echo", "b", None));
        let (run_a, run_b) = (a.run_id.clone(), b.run_id.clone());
        let ta = t.insert_ask(a, 7, Duration::from_secs(60)).unwrap();
        let tb = t.insert_ask(b, 8, Duration::from_millis(0)).unwrap();
        assert_eq!(t.resolve(&tb, peer(8)), None, "past its time");
        assert_eq!(t.reap(|pid| pid == 7), vec![run_b], "the expired one goes, the live one stays");
        assert!(t.resolve(&ta, peer(7)).is_some());
        assert_eq!(t.reap(|_| false), vec![run_a], "its process is gone");
        assert_eq!(t.len(), 0);
    }

    #[cfg_attr(
        windows,
        ignore = "the host.sock run tokens bind a peer pid and are guest-only: core run tokens until W22b, run pipes for guests W23; ancestry reads ps until W12"
    )]
    #[test]
    fn ancestry_follows_real_parents() {
        let me = std::process::id();
        let mut child = std::process::Command::new("sleep").arg("5").spawn().unwrap();
        let pid = child.id();
        assert!(descends(pid, me), "a child descends from its parent");
        assert!(descends(me, me));
        assert!(!descends(me, pid), "not the other way round");
        assert!(!descends(pid, 1 << 30));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!descends(pid, me), "a gone process descends from nothing");
    }

    #[test]
    fn env_list_gets_a_token_only_with_a_person() {
        // No socket is listening in unit tests, so no token is issued: the list is left as it was.
        let mut owner = vec![("KITH_AGENT".into(), "echo".into())];
        assert!(grant_for_env(&mut owner, "echo", "w1", None).is_none());
        assert_eq!(owner.len(), 1);
        let mut guest = vec![("KITH_PERSON".into(), "sam".into())];
        assert!(grant_for_env(&mut guest, "echo", "w1", None).is_none());
        assert!(!guest.iter().any(|(k, _)| k == TOKEN_ENV));
    }

    // host.sock is a Unix socket; Windows has no run socket until W23.
    #[cfg(unix)]
    #[tokio::test]
    async fn socket_round_trip_refuses_a_forged_token() {
        let dir = std::env::temp_dir().join(format!("kr-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
        let sock = dir.join("host.sock");
        let listener = bind(&sock).unwrap();
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
            assert_eq!(std::fs::metadata(&sock).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let t = open_table();
        let server = tokio::spawn({
            let t = t.clone();
            async move {
                let (stream, _) = listener.accept().await.unwrap();
                serve_one(t, stream).await;
            }
        });
        let mut c = tokio::net::UnixStream::connect(&sock).await.unwrap();
        c.write_all(&req("forged", "recall", &json!(["zebra"]))).await.unwrap();
        c.write_all(b"\n").await.unwrap();
        let mut reply = String::new();
        c.read_to_string(&mut reply).await.unwrap();
        let v: Value = serde_json::from_str(reply.trim()).unwrap();
        assert_eq!(v["ok"], false);
        server.await.unwrap();
        // A stale file from an earlier host is replaced.
        drop(bind(&sock).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

mod ask_agent;
mod followups;
pub(crate) mod person_routines;
pub(crate) mod room;
mod routines;
mod team;

// Property tests (method in the file); a child of this module so they reach `with_ancestry`.
#[cfg(test)]
#[path = "runauth_props.rs"]
mod runauth_props;
