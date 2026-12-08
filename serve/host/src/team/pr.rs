//! T6.2, the PR step of the sweep's per-goal pass: for each tracked PR, at most one `gh pr view` per 10 minutes (the time is
//! stored on the item row, so a restart does not read again at once), and each result is delivered through the existing
//! delivery (`store::team_deliver`: notice and mark in one transaction, then the lead's kick), keyed by `(item, PR, kind, head)`:
//!
//! - `pr-merged` and `pr-closed`, once; the PR is then resolved and read no more;
//! - `pr-red`, once per head, when a check of an open PR failed;
//! - `pr-stalled`, once per head, when head and checks have not changed for 6 h, whatever the reads said (a PR `gh` cannot read
//!   stalls too, and the notice names the error). A tracked open PR is in flight (the goal is not quiet, T6.3), so after 12 h
//!   unchanged the goal turns `stuck` (`stuck_due`, which the sweep posts) instead of waiting for ever;
//! - a PR that reads as not found for 24 h is delivered once as `pr-closed`, "not found".
//!
//! The reads run before the goal lock (`read_due`); `pass` applies them under it. A `gh` failure delivers nothing and is tried
//! again at the next slot. This module only reads: it never merges, approves or
//! comments (the reviewer and `kith-merge` own merges, T3). `gh` stands behind a trait so tests stand in for it.

use super::deliver::Delivered;
use crate::LockExt;
use crate::hub::Hub;
use crate::store::{Delivery, Entry, Lane, PrSeen, TeamGoal, TeamItem};
use serde_json::{Value, json};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Between two reads of one PR.
pub const READ_EVERY_MS: i64 = 10 * 60_000;
/// A PR whose head and checks did not change for this long is told to the lead, once per head; twice this long, the goal is stuck.
pub const STALL_MS: i64 = 6 * 3_600_000;
/// A PR that reads as not found for this long is closed.
pub const MISSING_MS: i64 = 24 * 3_600_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrState {
    Open,
    Merged,
    Closed,
}

/// What one `gh pr view` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrView {
    pub state: PrState,
    pub head: String,
    /// The names of the checks that failed.
    pub failing: Vec<String>,
    /// A check has not finished.
    pub pending: bool,
    pub checks: usize,
}

impl PrView {
    /// The stored form: `fail:<names>`, `pending`, `pass` or `none`. A change of it is a change of the checks.
    pub fn signature(&self) -> String {
        if !self.failing.is_empty() {
            format!("fail:{}", self.failing.join(","))
        } else if self.pending {
            "pending".into()
        } else if self.checks == 0 {
            "none".into()
        } else {
            "pass".into()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GhError {
    /// The PR (or its repo) does not exist for this host's `gh`.
    NotFound,
    Failed(String),
}

/// The one thing the sweep asks of GitHub.
pub trait Gh: Send + Sync {
    fn view(&self, owner: &str, repo: &str, number: u64) -> Result<PrView, GhError>;
}

/// `OWNER/REPO#N`: a GitHub login, a repo name and a number. Nothing else reaches `gh`'s argument list.
pub fn parse_ref(text: &str) -> Result<(String, String, u64), String> {
    let bad = || "the PR is not OWNER/REPO#N".to_owned();
    let (repo_path, number) = text.trim().split_once('#').ok_or_else(bad)?;
    let (owner, repo) = repo_path.split_once('/').ok_or_else(bad)?;
    let name = |s: &str, max: usize, dots: bool| {
        !s.is_empty()
            && s.len() <= max
            && !s.starts_with('-')
            && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || (dots && matches!(c, '.' | '_')))
    };
    let number = (number.len() <= 9 && number.chars().all(|c| c.is_ascii_digit()))
        .then(|| number.parse::<u64>().ok())
        .flatten()
        .filter(|n| *n > 0)
        .ok_or_else(bad)?;
    if !name(owner, 39, false) || !name(repo, 100, true) || repo == "." || repo == ".." {
        return Err(bad());
    }
    Ok((owner.to_owned(), repo.to_owned(), number))
}

/// The real `gh`, read only: `gh pr view`, run with the host's own sign-in.
pub struct KernelGh;

const GH_BUDGET: Duration = Duration::from_secs(30);

impl Gh for KernelGh {
    fn view(&self, owner: &str, repo: &str, number: u64) -> Result<PrView, GhError> {
        let repo_arg = format!("{owner}/{repo}");
        let number = number.to_string();
        let out =
            run_gh(&["pr", "view", &number, "--repo", &repo_arg, "--json", "state,headRefOid,statusCheckRollup"])?;
        parse_view(&out).map_err(GhError::Failed)
    }
}

fn run_gh(args: &[&str]) -> Result<String, GhError> {
    let mut child = Command::new("gh")
        .args(args)
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| GhError::Failed(format!("gh: {e}")))?;
    let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
    let (o, e) = (
        std::thread::spawn(move || super::asks::read_all(out.as_mut())),
        std::thread::spawn(move || super::asks::read_all(err.as_mut())),
    );
    let deadline = Instant::now() + GH_BUDGET;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(GhError::Failed("gh took too long".into()));
            }
        }
    };
    let (out, err) = (o.join().unwrap_or_default(), e.join().unwrap_or_default());
    if status.success() {
        return Ok(out);
    }
    Err(classify(&err))
}

/// `gh`'s refusal: a PR or repo that does not exist for this sign-in is `NotFound`, anything else a failure to retry.
fn classify(stderr: &str) -> GhError {
    let lower = stderr.to_lowercase();
    if lower.contains("could not resolve to a pullrequest")
        || lower.contains("could not resolve to a repository")
        || lower.contains("http 404")
    {
        return GhError::NotFound;
    }
    GhError::Failed(format!("gh failed: {}", stderr.trim()))
}

/// `gh pr view --json state,headRefOid,statusCheckRollup`.
pub fn parse_view(json: &str) -> Result<PrView, String> {
    let v: Value = serde_json::from_str(json.trim()).map_err(|e| format!("gh pr view: {e}"))?;
    let state = match v["state"].as_str() {
        Some("OPEN") => PrState::Open,
        Some("MERGED") => PrState::Merged,
        Some("CLOSED") => PrState::Closed,
        other => return Err(format!("gh pr view: unknown state {other:?}")),
    };
    let head = v["headRefOid"].as_str().filter(|h| !h.is_empty()).ok_or("gh pr view: no head")?.to_owned();
    let rollup = v["statusCheckRollup"].as_array().cloned().unwrap_or_default();
    let (mut failing, mut pending) = (Vec::new(), false);
    for c in &rollup {
        // A check run has `status` and `conclusion`; a commit status has `state`.
        let name = c["name"].as_str().or_else(|| c["context"].as_str()).unwrap_or("check").to_owned();
        let bad =
            matches!(c["conclusion"].as_str(), Some("FAILURE" | "TIMED_OUT" | "STARTUP_FAILURE" | "ACTION_REQUIRED"))
                || matches!(c["state"].as_str(), Some("FAILURE" | "ERROR"));
        let open = c["status"].as_str().is_some_and(|s| s != "COMPLETED")
            || matches!(c["state"].as_str(), Some("PENDING" | "EXPECTED"));
        if bad {
            failing.push(name);
        } else if open {
            pending = true;
        }
    }
    failing.sort();
    failing.dedup();
    Ok(PrView { state, head, failing, pending, checks: rollup.len() })
}

/// The goal has a tracked PR nobody has resolved, on an item still working (T6.3: not quiet).
pub fn in_flight(store: &crate::store::Store, items: &[TeamItem]) -> bool {
    items.iter().any(|i| live(store, i))
}

/// A PR the sweep still looks after: tracked, not merged or closed, its item not ended or dropped.
fn live(store: &crate::store::Store, item: &TeamItem) -> bool {
    item.pr_in_flight() && !store.team_item_ended(item)
}

fn short(head: &str) -> &str {
    head.get(..7).unwrap_or(head)
}

/// What one `gh pr view` of a due PR answered, and when it was asked.
pub struct PrRead {
    pub item: String,
    pub pr: String,
    pub at: i64,
    pub result: Result<PrView, GhError>,
}

/// The PRs of a goal that are due a read (10 minutes since the last one), read now. Blocking, and run BEFORE the goal lock is taken
/// (like the delegations of a round): a slow `gh` never holds up a lead's verb. `pass` applies what was read, under the lock.
pub fn read_due(hub: &Hub, gh: &dyn Gh, goal_id: &str, now: i64) -> Vec<PrRead> {
    let Some(goal) = hub.store.team_goal(goal_id).filter(|g| matches!(g.state.as_str(), "open" | "stuck")) else {
        return Vec::new();
    };
    // A person in the room pauses the goal at its pass: nothing is read for it meanwhile.
    if !hub.store.room_open_people(&goal.room).is_empty() {
        return Vec::new();
    }
    let mut reads = Vec::new();
    for item in hub.store.team_items(&goal.id).unwrap_or_default() {
        let Some(pr) = item.pr_ref.clone().filter(|_| live(&hub.store, &item)) else { continue };
        if item.pr_checked_at.is_some_and(|at| now - at < READ_EVERY_MS) {
            continue;
        }
        let Ok((owner, repo, number)) = parse_ref(&pr) else { continue };
        reads.push(PrRead { item: item.id, pr, at: now, result: gh.view(&owner, &repo, number) });
    }
    reads
}

/// The stall notice's key: the head last read, or `unread` for a PR no read has ever found.
fn stall_head(item: &TeamItem) -> String {
    item.pr_head.clone().unwrap_or_else(|| "unread".into())
}

/// T6.2 for one goal, under its lock, blocking: applies the reads (a read older than one already applied is dropped, so the
/// stored state never goes back) and then, for every live PR whatever its read said, the stall rule from the stored
/// `pr_changed_at`: one `pr-stalled` per head after 6 h unchanged. `None` when nothing was delivered.
pub fn pass(hub: &Hub, goal: &TeamGoal, reads: &[PrRead], now: i64) -> Option<Delivered> {
    let lane = Lane::in_thread(&goal.room, &goal.thread);
    let mut entries: Vec<(Entry, String)> = Vec::new();
    for item in hub.store.team_items(&goal.id).ok()? {
        let Some(pr) = item.pr_ref.clone().filter(|_| live(&hub.store, &item)) else { continue };
        let read =
            reads.iter().find(|r| r.item == item.id && r.pr == pr && item.pr_checked_at.is_none_or(|c| c <= r.at));
        let step = match read {
            Some(r) => apply(hub, goal, &lane, &item, &pr, r),
            None => Step::Nothing,
        };
        match step {
            Step::Posted(e) => {
                entries.push((*e, String::new()));
                continue;
            }
            Step::Stop => break,
            Step::Nothing => {}
        }
        // The item as the read left it: the stall is judged from what is stored, even when no read worked.
        let Some(item) = hub.store.team_item(&item.id).filter(TeamItem::pr_in_flight) else { continue };
        let since = item.pr_changed_at.unwrap_or(now);
        let head = stall_head(&item);
        if now - since >= STALL_MS && !hub.store.team_delivered(&item.id, &pr, "pr-stalled", &head) {
            let who = format!("{}'s PR {pr} for {}", item.member, item.title);
            let text = match item.pr_error.as_deref() {
                Some(error) => format!("couldn't read {who} for 6 h: {error}"),
                None => format!(
                    "{who} has had no change for 6 h at {} (checks: {})",
                    short(&head),
                    item.pr_checks.as_deref().unwrap_or("none")
                ),
            };
            match deliver(hub, goal, &lane, &item, "pr-stalled", &head, &text, None, now) {
                Step::Posted(e) => entries.push((*e, String::new())),
                Step::Stop => break,
                Step::Nothing => {}
            }
        }
    }
    if entries.is_empty() {
        return None;
    }
    super::verbs::reopen(&hub.store, goal);
    Some(Delivered { goal: goal.clone(), entries })
}

/// T6.5 for a PR: an open PR whose stall was told and that has not moved for 12 h turns the goal stuck, the way the quiet bound
/// does (no `stuck_reason`: `hand`, `more` and any progress open it again). The key and the text of the notice.
pub fn stuck_due(hub: &Hub, goal: &TeamGoal, now: i64) -> Option<(String, String)> {
    hub.store.team_items(&goal.id).ok()?.into_iter().find_map(|item| {
        let pr = item.pr_ref.clone().filter(|_| live(&hub.store, &item))?;
        let head = stall_head(&item);
        let late = now - item.pr_changed_at? >= 2 * STALL_MS;
        (late && hub.store.team_delivered(&item.id, &pr, "pr-stalled", &head)).then(|| {
            (
                format!("prstall-{}-{head}-{}", item.id, goal.progress_seq),
                format!("Stuck: {}'s PR {pr} unchanged 12 h", item.member),
            )
        })
    })
}

/// One read of a PR applied to its item: merged and closed (once), red checks (once per head), a PR not found for 24 h, a failed
/// read (kept for the stall notice), or just what was seen.
fn apply(hub: &Hub, goal: &TeamGoal, lane: &Lane, item: &TeamItem, pr: &str, read: &PrRead) -> Step {
    let who = format!("{}'s PR {pr} for {}", item.member, item.title);
    let view = match &read.result {
        Ok(v) => v,
        Err(GhError::Failed(error)) => {
            tracing::warn!(error, pr, "team: couldn't read a PR");
            let _ = hub.store.team_pr_failed(&item.id, error, false, read.at);
            return Step::Nothing;
        }
        Err(GhError::NotFound) => {
            let since = item.pr_missing_since.unwrap_or(read.at);
            let _ = hub.store.team_pr_failed(&item.id, "not found", true, read.at);
            if read.at - since < MISSING_MS {
                return Step::Nothing;
            }
            let seen = PrSeen {
                state: "closed",
                head: item.pr_head.as_deref().unwrap_or_default(),
                checks: item.pr_checks.as_deref().unwrap_or("none"),
                changed_at: item.pr_changed_at.unwrap_or(read.at),
                at: read.at,
            };
            let text = format!("{who} was not found for 24 h: treating it as closed");
            return deliver(hub, goal, lane, item, "pr-closed", "not-found", &text, Some(&seen), read.at);
        }
    };
    let checks = view.signature();
    let changed_at = match item.pr_head.as_deref() {
        Some(old) if old != view.head || item.pr_checks.as_deref() != Some(checks.as_str()) => read.at,
        _ => item.pr_changed_at.unwrap_or(read.at),
    };
    let state = match view.state {
        PrState::Open => "open",
        PrState::Merged => "merged",
        PrState::Closed => "closed",
    };
    let seen = PrSeen { state, head: &view.head, checks: &checks, changed_at, at: read.at };
    // A merge or a close is keyed by the head too: a PR that was reopened and closed again at a new head is told again.
    let due = match view.state {
        PrState::Merged => Some(("pr-merged", format!("{who} was merged"))),
        PrState::Closed => Some(("pr-closed", format!("{who} was closed without merging"))),
        PrState::Open if !view.failing.is_empty() => {
            let text = format!("{who} has failing checks ({}) at {}", view.failing.join(", "), short(&view.head));
            Some(("pr-red", text))
        }
        PrState::Open => None,
    };
    if let Some((kind, text)) = due {
        match deliver(hub, goal, lane, item, kind, &view.head, &text, Some(&seen), read.at) {
            Step::Nothing => {}
            other => return other,
        }
    }
    // Already told, or nothing to tell: only what was read is kept.
    if let Err(error) = hub.store.team_pr_seen(&item.id, &seen) {
        tracing::warn!(error = format!("{error:#}"), item = %item.id, "team: couldn't keep a PR read");
    }
    Step::Nothing
}

enum Step {
    Posted(Box<Entry>),
    /// Already delivered (the same key), or the write failed: nothing was posted.
    Nothing,
    /// A person is in the room: nothing more is delivered this pass.
    Stop,
}

/// One PR result: the notice, its mark and the item's PR columns in one transaction (T5), the room checked under the
/// membership lock as `deliver::pass_goal` does.
#[allow(clippy::too_many_arguments)]
fn deliver(
    hub: &Hub,
    goal: &TeamGoal,
    lane: &Lane,
    item: &TeamItem,
    kind: &str,
    head: &str,
    text: &str,
    seen: Option<&PrSeen<'_>>,
    now: i64,
) -> Step {
    let pr = item.pr_ref.as_deref().unwrap_or_default();
    let data = json!({"text": text, "style": "info",
        "team": {"goal": goal.id, "item": item.id, "ask": pr, "cause": kind, "pr": pr}});
    let d = Delivery {
        goal: &goal.id,
        item: &item.id,
        ask: pr,
        kind,
        head,
        lane,
        topic: goal.topic.as_deref(),
        data: &data,
        result: None,
        pr: seen,
    };
    let _members = crate::chat::group::membership_lock();
    if !hub.store.room_open_people(&goal.room).is_empty() {
        return Step::Stop;
    }
    let _g = hub.emit_lock.locked();
    match hub.store.team_deliver(&d, now) {
        Ok(Some(e)) => {
            let _ = hub.events.send(json!({"type": "entry", "rev": e.rev, "entry": e}));
            Step::Posted(Box::new(e))
        }
        Ok(None) => Step::Nothing,
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), pr, "team: couldn't deliver a PR result");
            Step::Nothing
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ref_is_owner_repo_number_and_nothing_else() {
        assert_eq!(parse_ref("Ying-Kai-Liao/kith#12"), Ok(("Ying-Kai-Liao".into(), "kith".into(), 12)));
        assert_eq!(parse_ref(" o/r.x_y#3 "), Ok(("o".into(), "r.x_y".into(), 3)));
        for bad in [
            "",
            "o/r",
            "o/r#",
            "o/r#0",
            "o/r#x",
            "o/r#-1",
            "#3",
            "/r#3",
            "o/#3",
            "o/r/s#3",
            "-o/r#3",
            "o/r#1234567890",
            "o/..#3",
            "o p/r#3",
            "o/r;x#3",
            "o/r#3 --web",
        ] {
            assert!(parse_ref(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn gh_says_a_missing_pr_or_repo_is_not_found_and_anything_else_is_a_failure() {
        for e in [
            "GraphQL: Could not resolve to a PullRequest with the number of 9. (repository.pullRequest)",
            "GraphQL: Could not resolve to a Repository with the name 'o/nope'. (repository)",
            "gh: Not Found (HTTP 404)",
        ] {
            assert_eq!(classify(e), GhError::NotFound, "{e}");
        }
        assert!(matches!(classify("HTTP 502: bad gateway"), GhError::Failed(_)));
    }

    #[test]
    fn a_view_reads_state_head_and_the_failing_checks() {
        let json = r#"{"state":"OPEN","headRefOid":"abc1234def","statusCheckRollup":[
            {"__typename":"CheckRun","name":"clippy","status":"COMPLETED","conclusion":"FAILURE"},
            {"__typename":"CheckRun","name":"test","status":"IN_PROGRESS","conclusion":""},
            {"__typename":"CheckRun","name":"fmt","status":"COMPLETED","conclusion":"SUCCESS"},
            {"__typename":"StatusContext","context":"ci/x","state":"ERROR"}]}"#;
        let v = parse_view(json).unwrap();
        assert_eq!(v.state, PrState::Open);
        assert_eq!(v.failing, ["ci/x", "clippy"]);
        assert!(v.pending);
        assert_eq!(v.signature(), "fail:ci/x,clippy");
        let ok = parse_view(
            r#"{"state":"MERGED","headRefOid":"a","statusCheckRollup":[{"name":"t","status":"COMPLETED","conclusion":"SUCCESS"}]}"#,
        )
        .unwrap();
        assert_eq!((ok.state, ok.signature().as_str()), (PrState::Merged, "pass"));
        let none = parse_view(r#"{"state":"OPEN","headRefOid":"a","statusCheckRollup":[]}"#).unwrap();
        assert_eq!(none.signature(), "none");
        assert!(parse_view(r#"{"state":"DRAFT","headRefOid":"a"}"#).is_err());
        assert!(parse_view("nope").is_err());
    }
}
