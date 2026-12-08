//! T6.2, the PR step of the sweep's per-goal pass: for each tracked PR, at most one `gh pr view` per 10 minutes (the time is
//! stored on the item row, so a restart does not read again at once), and each result is delivered through the existing
//! delivery (`store::team_deliver`: notice and mark in one transaction, then the lead's kick), keyed by `(item, PR, kind, head)`:
//!
//! - `pr-merged` and `pr-closed`, once; the PR is then resolved and read no more;
//! - `pr-red`, once per head, when a check of an open PR failed;
//! - `pr-stalled`, when head and checks have not changed for 6 h, then again every 6 h while they do not (the key's head carries
//!   the 6 h slot). A tracked open PR is in flight (the goal is not quiet, T6.3), so this notice is what keeps a goal waiting
//!   on a PR from going silently idle;
//! - a PR that reads as not found for 24 h is delivered once as `pr-closed`, "not found".
//!
//! A `gh` failure delivers nothing and is tried again at the next slot. This module only reads: it never merges, approves or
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
/// A PR whose head and checks did not change for this long is told to the lead, and again after each such stretch.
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
    let lower = err.to_lowercase();
    if lower.contains("could not resolve to a pullrequest") || lower.contains("http 404") {
        return Err(GhError::NotFound);
    }
    Err(GhError::Failed(format!("gh failed: {}", err.trim())))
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
    items.iter().any(|i| i.pr_in_flight() && !store.team_item_ended(i))
}

fn short(head: &str) -> &str {
    head.get(..7).unwrap_or(head)
}

/// T6.2 for one goal, under its lock, blocking. `None` when nothing was delivered.
pub fn pass(hub: &Hub, gh: &dyn Gh, goal: &TeamGoal, now: i64) -> Option<Delivered> {
    let lane = Lane::in_thread(&goal.room, &goal.thread);
    let mut entries: Vec<(Entry, String)> = Vec::new();
    for item in hub.store.team_items(&goal.id).ok()? {
        let Some(pr) = item.pr_ref.clone().filter(|_| item.pr_in_flight()) else { continue };
        if hub.store.team_item_ended(&item) || item.pr_checked_at.is_some_and(|at| now - at < READ_EVERY_MS) {
            continue;
        }
        let Ok((owner, repo, number)) = parse_ref(&pr) else { continue };
        if let Err(error) = hub.store.team_pr_checked(&item.id, now) {
            tracing::warn!(error = format!("{error:#}"), item = %item.id, "team: couldn't note a PR read");
            continue;
        }
        let view = match gh.view(&owner, &repo, number) {
            Ok(v) => v,
            Err(GhError::Failed(error)) => {
                tracing::warn!(error, pr, "team: couldn't read a PR");
                continue;
            }
            Err(GhError::NotFound) => {
                let since = item.pr_missing_since;
                if since.is_none() {
                    let _ = hub.store.team_pr_missing(&item.id, now);
                }
                if since.is_some_and(|s| now - s >= MISSING_MS) {
                    let seen = PrSeen {
                        state: "closed",
                        head: item.pr_head.as_deref().unwrap_or_default(),
                        checks: item.pr_checks.as_deref().unwrap_or("none"),
                        changed_at: item.pr_changed_at.unwrap_or(now),
                    };
                    let text = format!(
                        "{}'s PR {pr} for {} was not found for 24 h: treating it as closed",
                        item.member, item.title
                    );
                    match deliver(hub, goal, &lane, &item, "pr-closed", "not-found", &text, &seen, now) {
                        Step::Posted(e) => entries.push((*e, String::new())),
                        Step::Stop => break,
                        Step::Nothing => {}
                    }
                }
                continue;
            }
        };
        let checks = view.signature();
        let changed_at = match item.pr_head.as_deref() {
            Some(old) if old != view.head || item.pr_checks.as_deref() != Some(checks.as_str()) => now,
            _ => item.pr_changed_at.unwrap_or(now),
        };
        let state = match view.state {
            PrState::Open => "open",
            PrState::Merged => "merged",
            PrState::Closed => "closed",
        };
        let seen = PrSeen { state, head: &view.head, checks: &checks, changed_at };
        let who = format!("{}'s PR {pr} for {}", item.member, item.title);
        let red_told = hub.store.team_delivered(&item.id, &pr, "pr-red", &view.head);
        let due = match view.state {
            PrState::Merged => Some(("pr-merged", String::new(), format!("{who} was merged"))),
            PrState::Closed => Some(("pr-closed", String::new(), format!("{who} was closed without merging"))),
            PrState::Open if !view.failing.is_empty() && !red_told => {
                let text = format!("{who} has failing checks ({}) at {}", view.failing.join(", "), short(&view.head));
                Some(("pr-red", view.head.clone(), text))
            }
            PrState::Open if now - changed_at >= STALL_MS => {
                let slot = (now - changed_at) / STALL_MS;
                let text =
                    format!("{who} has had no change for {} h at {} (checks: {checks})", slot * 6, short(&view.head));
                Some(("pr-stalled", format!("{}#{slot}", view.head), text))
            }
            PrState::Open => None,
        };
        let step = match due {
            Some((kind, head, text)) => deliver(hub, goal, &lane, &item, kind, &head, &text, &seen, now),
            None => Step::Nothing,
        };
        match step {
            Step::Posted(e) => entries.push((*e, String::new())),
            Step::Stop => break,
            Step::Nothing => {
                // Already delivered, or nothing to tell: only what was read is kept.
                if let Err(error) = hub.store.team_pr_seen(&item.id, &seen) {
                    tracing::warn!(error = format!("{error:#}"), item = %item.id, "team: couldn't keep a PR read");
                }
            }
        }
    }
    if entries.is_empty() {
        return None;
    }
    super::verbs::reopen(&hub.store, goal);
    Some(Delivered { goal: goal.clone(), entries })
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
    seen: &PrSeen<'_>,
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
        pr: Some(seen),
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
