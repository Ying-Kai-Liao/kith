//! The PR refresher: every ten minutes, and thirty seconds after a PR topic gets a new PR, one `gh api graphql` call per
//! repo for the PRs that are unknown or open (up to 50), with the host user's own `gh` login: Kith keeps no GitHub
//! token. It runs outside every lock with a timeout, and the answer is written in one transaction
//! (`Store::apply_pr_facts`). Without `gh`, or signed out, it logs once and tries again in an hour.

use crate::hub::Hub;
use crate::store::topic_prs::{NEW_PR, PrFact};
use anyhow::{Result, anyhow, bail};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(10 * 60);
const AFTER_NEW: Duration = Duration::from_secs(30);
const BACKOFF: Duration = Duration::from_secs(60 * 60);
const TIMEOUT: Duration = Duration::from_secs(30);

/// Starts the refresher beside the other background tasks.
pub fn start(hub: &Arc<Hub>) {
    let hub = hub.clone();
    tokio::spawn(async move {
        let mut down = false;
        loop {
            let wait = if down { BACKOFF } else { EVERY };
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                () = NEW_PR.notified() => {
                    if !down {
                        tokio::time::sleep(AFTER_NEW).await;
                    }
                }
            }
            match round(&hub, &gh_graphql).await {
                Ok(()) => down = false,
                Err(e) => {
                    // Once per outage: the next failure after a good round logs again.
                    if !down {
                        tracing::warn!(
                            error = format!("{e:#}"),
                            "the PR refresher can't reach GitHub; trying again in an hour"
                        );
                    }
                    down = true;
                }
            }
        }
    });
}

/// What asks GitHub: the GraphQL query in, the answer out. A test hands in a fake with no network.
pub type Gh<'a> =
    &'a (dyn Fn(String) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value>> + Send>> + Send + Sync);

/// One pass over every repo with PRs to look at. An error means `gh` is missing or signed out (every repo would fail
/// the same way); a repo GitHub doesn't know is left as it is.
pub async fn round(hub: &Hub, gh: Gh<'_>) -> Result<()> {
    for (repo, prs) in hub.store.pr_targets() {
        let Some(query) = query(&repo, &prs) else { continue };
        let answer = gh(query).await?;
        let (facts, missing) = parse(&answer, &prs);
        match hub.store.apply_pr_facts(&repo, &facts, &missing) {
            Ok(changes) => {
                for c in changes {
                    match c.merged_from {
                        Some(from) => hub.topic_merged(&from, &c.topic, c.rev),
                        None => hub.topic_changed(&c.topic, c.rev),
                    }
                }
            }
            Err(e) => tracing::warn!(repo, error = format!("{e:#}"), "couldn't store what GitHub says about PRs"),
        }
    }
    Ok(())
}

/// One query for the PRs of `owner/repo`, each aliased `p<number>`. `None` for a name that isn't plain owner/repo.
pub fn query(repo: &str, prs: &[i64]) -> Option<String> {
    let (owner, name) = repo.split_once('/')?;
    let plain = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !plain(owner) || !plain(name) || prs.is_empty() {
        return None;
    }
    let fields: Vec<String> =
        prs.iter().map(|n| format!("p{n}: pullRequest(number: {n}) {{ title headRefName state mergedAt }}")).collect();
    Some(format!("query {{ repository(owner: \"{owner}\", name: \"{name}\") {{ {} }} }}", fields.join(" ")))
}

/// The facts in a GraphQL answer, and the PRs it has no record of.
pub fn parse(answer: &Value, prs: &[i64]) -> (Vec<PrFact>, Vec<i64>) {
    let repo = &answer["data"]["repository"];
    let (mut facts, mut missing) = (vec![], vec![]);
    // A repo GitHub doesn't know at all is not a list of missing PRs: they stay as they are.
    if !repo.is_object() {
        return (facts, missing);
    }
    for &n in prs {
        let p = &repo[format!("p{n}")];
        let (Some(title), Some(state)) = (p["title"].as_str(), p["state"].as_str()) else {
            missing.push(n);
            continue;
        };
        let merged_at = p["mergedAt"]
            .as_str()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
            .map(|t| t.timestamp_millis());
        facts.push(PrFact {
            pr: n,
            title: title.to_owned(),
            branch: p["headRefName"].as_str().unwrap_or_default().to_owned(),
            state: state.to_owned(),
            merged_at,
        });
    }
    (facts, missing)
}

/// `gh api graphql` as the host user. An error when `gh` is missing, signed out or too slow.
pub fn gh_graphql(query: String) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value>> + Send>> {
    Box::pin(async move {
        let mut cmd = tokio::process::Command::new("gh");
        cmd.args(["api", "graphql", "-f"]).arg(format!("query={query}")).kill_on_drop(true);
        cmd.stdin(std::process::Stdio::null());
        let out = tokio::time::timeout(TIMEOUT, cmd.output())
            .await
            .map_err(|_| anyhow!("gh timed out"))?
            .map_err(|e| anyhow!("gh didn't run: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout);
        if !out.status.success() {
            // A repo or PR GitHub can't see answers with errors and partial data: treat the data as the answer.
            if let Ok(v) = serde_json::from_str::<Value>(&text)
                && v["data"].is_object()
            {
                return Ok(v);
            }
            let err = String::from_utf8_lossy(&out.stderr);
            bail!("gh failed: {}", err.lines().next().unwrap_or("no message"));
        }
        Ok(serde_json::from_str(&text)?)
    })
}
