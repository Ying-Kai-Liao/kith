//! Background jobs for the hq agents (tidying, thread summaries): one prompt to a throwaway agent.

use crate::agent::acp::{self, AUTH_REQUIRED, Acp, Incoming, RpcError};
use crate::agent::bot::{Adapter, Instructions};
use crate::hub::Hub;
use crate::store::BotConfig;
use anyhow::{Result, anyhow, bail};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(180);

/// What a background job answered, and what it used when the agent says.
pub struct Reply {
    pub text: String,
    /// The job's session in the agent (the cost ledger's session id).
    pub session: String,
    pub usage: Option<Usage>,
}

/// Tokens a job used, as the agent reported them in its answer to `session/prompt`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl Usage {
    /// ACP's `usage` (`inputTokens`, `outputTokens`, `cachedReadTokens`, `cachedWriteTokens`), also under `_meta`.
    fn of(result: &serde_json::Value) -> Option<Self> {
        let u = [&result["usage"], &result["_meta"]["usage"]].into_iter().find(|u| u.is_object())?;
        let n = |names: [&str; 2]| names.iter().find_map(|k| u[*k].as_u64()).unwrap_or(0);
        let usage = Self {
            input: n(["inputTokens", "input_tokens"]),
            output: n(["outputTokens", "output_tokens"]),
            cache_read: n(["cachedReadTokens", "cache_read_input_tokens"]),
            cache_write: n(["cachedWriteTokens", "cache_creation_input_tokens"]),
        };
        (usage != Self::default()).then_some(usage)
    }
}

/// Runs one prompt on a throwaway Claude and returns its reply, with what it used. Claude gets a real system
/// prompt, no tools, no settings and no saved session, so nothing remembers the job. It serves an hq agent's
/// tidying and summaries. The agent itself is not launched (no `--launch-json`, tools, servers or
/// settings of its own), so the job takes no agent slot: it is plain Claude with model haiku, whatever the agent's
/// own model. It runs on a Claude account of `agent`'s set (`background_env`), which need not be the one its turns
/// run on, and fails when the set has none to run on; without an agent it runs on the default login. A test host names the ACP command in `KITH_SERVE_HQ_ACP_COMMAND`, as it does for the agents.
pub async fn one_shot_plain(hub: &Arc<Hub>, agent: Option<&str>, system: &str, user: &str) -> Result<Reply> {
    one_shot_plain_within(hub, agent, system, user, None).await
}

/// [`one_shot_plain`] with `limit` for the whole job, start-up included (a job a person waits on, as a catch-up is).
/// The limit ends the job the way a finished one ends: the agent's stdin is closed first (`Acp::kill`) and the process
/// is never dropped, because killing Claude in the middle of a sign-in refresh loses the login.
pub async fn one_shot_plain_within(
    hub: &Arc<Hub>,
    agent: Option<&str>,
    system: &str,
    user: &str,
    limit: Option<Duration>,
) -> Result<Reply> {
    let cfg: BotConfig =
        serde_json::from_value(json!({"id": "background", "name": "background", "backend": "claude", "cwd": "/"}))?;
    run(hub, &cfg, agent, system, user, true, limit).await
}

async fn run(
    hub: &Arc<Hub>,
    cfg: &BotConfig,
    agent: Option<&str>,
    system: &str,
    user: &str,
    plain: bool,
    limit: Option<Duration>,
) -> Result<Reply> {
    let overall = limit.map(|l| tokio::time::Instant::now() + l);
    let cwd = crate::service::data_dir().join("background");
    tokio::fs::create_dir_all(&cwd).await?;
    let cwd = cwd.to_string_lossy().into_owned();
    crate::market::vault::unlock_if_sealed(hub, crate::agent::auth::env_slot(&cfg.backend)).await?;
    let mut env = crate::agent::auth::env(&hub.store, &cfg.backend)?;
    // A Claude account of the set, not the host's own login. A test host's fake command has no account to follow.
    let mut api_helper = None;
    if let Some(agent) = agent.filter(|_| std::env::var(crate::agent::hq::ACP_COMMAND_ENV).is_err()) {
        (env, api_helper) = crate::agent::bot::background_env(hub, agent, env).await?;
    }
    let mut commands = match std::env::var(crate::agent::hq::ACP_COMMAND_ENV) {
        Ok(command) if plain && !command.is_empty() => vec![command],
        _ => crate::agent::bot::launch_commands(cfg, |_| {}).await?,
    };
    // Named before the env is handed on, for the message of a refusal to sign in.
    let account = env
        .iter()
        .find_map(|(k, v)| (k == "KITH_ACCOUNT_ID").then(|| v.clone()))
        .unwrap_or_else(|| cfg.backend.clone());
    crate::agent::own_memory::turn_off(&cfg.backend, &cwd, &mut env, &mut commands).await;
    let mut conn = None;
    let mut last_err = None;
    for command in commands {
        // Start-up counts against the limit: what is left of it is the most it may take.
        let start_up = overall.map_or(Duration::from_secs(60), |at| {
            Duration::from_secs(60).min(at.saturating_duration_since(tokio::time::Instant::now()))
        });
        if start_up.is_zero() {
            last_err = Some(anyhow!("the background job timed out"));
            break;
        }
        match crate::agent::bot::start_agent(&command, &cwd, &env, start_up).await {
            Ok(c) => {
                conn = Some(c);
                break;
            }
            Err(e) => last_err = Some(e),
        }
    }
    let mut conn = conn.ok_or_else(|| last_err.unwrap_or_else(|| anyhow!("no agent to run a background job")))?;
    let acp = conn.acp.clone();
    let result = async {
        let mut params = json!({"cwd": cwd, "mcpServers": []});
        let text = match conn.instructions() {
            Instructions::ClaudeMeta => {
                params["_meta"] = json!({
                    "systemPrompt": system,
                    "claudeCode": {"options": {"tools": [], "persistSession": false, "settingSources": [], "model": "haiku"}},
                });
                if let Some(helper) = &api_helper {
                    params["_meta"]["claudeCode"]["options"]["settings"] = json!({"apiKeyHelper": helper});
                }
                user.to_owned()
            }
            Instructions::SystemPrompt => {
                params["systemPrompt"] = crate::agent::bot::system_prompt(system);
                user.to_owned()
            }
            Instructions::FirstMessage => format!("{system}\n\n---\n\n{user}"),
        };
        let res = acp.request("session/new", params).await?;
        let sid = res["sessionId"].as_str().ok_or_else(|| anyhow!("agent returned no sessionId"))?.to_owned();
        // Same model as the bot: the harness default may be another (local) model that
        // would load next to the bot's, or a cloud one the user kept these chats away from.
        if conn.adapter != Adapter::Claude {
            crate::agent::bot::select_model(&acp, &res, &sid, cfg).await?;
        }
        let prompt =
            acp.request("session/prompt", json!({"sessionId": sid, "prompt": [{"type": "text", "text": text}]}));
        tokio::pin!(prompt);
        let deadline = tokio::time::sleep(limit.unwrap_or(TIMEOUT));
        tokio::pin!(deadline);
        let mut out = String::new();
        let usage;
        loop {
            tokio::select! {
                r = &mut prompt => { usage = Usage::of(&r?); break }
                inc = conn.rx.recv() => {
                    if !collect(&acp, inc, &mut out).await {
                        bail!("the background job's agent exited");
                    }
                }
                () = &mut deadline => bail!("the background job timed out"),
            }
        }
        while let Ok(inc) = conn.rx.try_recv() {
            collect(&acp, Some(inc), &mut out).await;
        }
        Ok(Reply { text: out, session: sid, usage })
    };
    // The limit drops this future, never the agent: it is stopped below, stdin first.
    let result = match overall {
        Some(at) => {
            tokio::time::timeout_at(at, result).await.unwrap_or_else(|_| Err(anyhow!("the background job timed out")))
        }
        None => result.await,
    };
    acp.kill().await;
    result.map_err(|e| explain_refusal(&account, e))
}

/// An agent that answers "Authentication required" says nothing of which login it was run on: the error gets the
/// account and the command that signs it in again (the error stays an `RpcError` underneath).
fn explain_refusal(account: &str, error: anyhow::Error) -> anyhow::Error {
    if error.downcast_ref::<RpcError>().is_some_and(|r| r.code == AUTH_REQUIRED) {
        let fix = match account.strip_prefix("claude-api:") {
            Some(profile) => format!("set its key again with `kith auth set anthropic/{profile} ANTHROPIC_API_KEY`"),
            None => format!("sign it in with `kith account login {account}`"),
        };
        return error.context(format!(
            "the background Claude run was refused as signed out on account {account} (tidying and thread summaries \
             use it; {fix})"
        ));
    }
    error
}

/// Keeps reply text; refuses anything the agent asks of us. False once the agent is gone.
async fn collect(acp: &Acp, inc: Option<Incoming>, out: &mut String) -> bool {
    match inc {
        None | Some(Incoming::Closed { .. }) => false,
        Some(Incoming::Notification { method, params }) => {
            let u = &params["update"];
            if method == "session/update" && u["sessionUpdate"] == "agent_message_chunk" {
                out.push_str(&acp::content_text(&u["content"]));
            }
            true
        }
        Some(Incoming::Request { id, method, .. }) => {
            let _ = if method == "session/request_permission" {
                acp.respond(id, json!({"outcome": {"outcome": "cancelled"}})).await
            } else {
                acp.respond_error(id, -32601, "not supported").await
            };
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signed_out_run_says_which_account_to_sign_in() {
        let refused = anyhow::Error::new(RpcError {
            code: AUTH_REQUIRED,
            message: "Authentication required".into(),
            kind: None,
            resets_at: None,
            rejected: false,
        });
        let said = format!("{:#}", explain_refusal("claude:main", refused));
        assert!(said.contains("kith account login claude:main"), "{said}");
        assert!(said.ends_with("Authentication required"), "{said}");
        let api = anyhow::Error::new(RpcError {
            code: AUTH_REQUIRED,
            message: "Authentication required".into(),
            kind: None,
            resets_at: None,
            rejected: false,
        });
        let said = format!("{:#}", explain_refusal("claude-api:work", api));
        assert!(
            said.contains("kith auth set anthropic/work ANTHROPIC_API_KEY") && !said.contains("account login"),
            "{said}"
        );
        let other = anyhow!("the background job timed out");
        assert_eq!(format!("{:#}", explain_refusal("claude:main", other)), "the background job timed out");
    }

    #[test]
    fn usage_is_read_from_the_prompt_result_when_the_agent_reports_it() {
        let u = Usage::of(
            &json!({"stopReason": "end_turn", "usage": {"inputTokens": 7, "outputTokens": 3, "cachedReadTokens": 2}}),
        );
        assert_eq!(u, Some(Usage { input: 7, output: 3, cache_read: 2, cache_write: 0 }));
        let meta = Usage::of(&json!({"_meta": {"usage": {"input_tokens": 5, "output_tokens": 1}}}));
        assert_eq!(meta, Some(Usage { input: 5, output: 1, cache_read: 0, cache_write: 0 }));
        assert_eq!(Usage::of(&json!({"stopReason": "end_turn"})), None);
        assert_eq!(Usage::of(&json!({"usage": {}})), None);
    }
}
