//! Methods about this computer itself: host updates, hello/sync, agents and setup
//! terminals, usage, folders, voice and the remote screen.

use super::devices::Caller;
use super::str_arg;
use crate::LockExt;
use crate::agent::backends;
use crate::hub::Hub;
use crate::usage;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::ops::ControlFlow;
use std::sync::Arc;

pub(super) async fn call(hub: &Arc<Hub>, caller: &Caller, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    Ok(ControlFlow::Break(match method {
        "hostUpdateStatus" => crate::update::status()?,
        "checkHostUpdate" => crate::update::check().await?,
        "setHostAutomaticUpdates" => {
            crate::update::set_automatic(b["enabled"].as_bool().context("enabled must be a boolean")?)?
        }
        "installHostUpdate" => {
            let port = hub.port;
            let force = b["force"].as_bool().unwrap_or(false);
            let skip_app_check = b["skipAppCheck"].as_bool().unwrap_or(false);
            if !force && hub.busy() {
                bail!("host is busy; retry when idle or explicitly allow interruption");
            }
            tokio::task::spawn_blocking(move || crate::update::spawn_worker(port, force, skip_app_check)).await??;
            json!({"scheduled": true})
        }
        // The owner's app reads this computer's load. Invited people and bot guests are refused by the role lists.
        "hostHealth" => crate::health::answer(hub.gate.clone()).await?,
        "routerStatus" => crate::chat::router::status(hub).await?,
        "setRouterKey" => crate::chat::router::set_key(hub, b["key"].as_str().unwrap_or_default()).await?,
        // Jev sorting a finished reply into a Result card: the owner's switch, off until turned on.
        "jevCardsStatus" => crate::rich_card::jev::status(&hub.store),
        "setJevCards" => crate::rich_card::jev::set_enabled(
            &hub.store,
            b["enabled"].as_bool().context("enabled must be a boolean")?,
        )?,
        "voiceStatus" => crate::voice::status(&hub.store)?,
        "setVoiceKey" => {
            let provider = crate::voice::Provider::parse(str_arg(&b, "provider")?)?;
            crate::voice::set_key(&hub.store, provider, b["key"].as_str().unwrap_or_default()).await?
        }
        "voiceSession" => {
            let provider = crate::voice::Provider::parse(str_arg(&b, "provider")?)?;
            crate::voice::session(&hub.store, provider, str_arg(&b, "model")?, str_arg(&b, "voice")?).await?
        }
        "voiceModels" => {
            crate::voice::models(&hub.store, crate::voice::Provider::parse(str_arg(&b, "provider")?)?).await?
        }
        "voiceTranscribe" => {
            let provider = crate::voice::Provider::parse(str_arg(&b, "provider")?)?;
            crate::voice::transcribe(&hub.store, provider, str_arg(&b, "model")?, str_arg(&b, "audio")?).await?
        }
        "voiceSpeak" => {
            let provider = crate::voice::Provider::parse(str_arg(&b, "provider")?)?;
            crate::voice::speak(
                &hub.store,
                provider,
                str_arg(&b, "model")?,
                str_arg(&b, "voice")?,
                str_arg(&b, "text")?,
            )
            .await?
        }
        // On this computer, no key: the vault stays locked for these (see `route`).
        "voiceLocalStatus" => crate::voice_local::status().await,
        "voiceLocalPrepare" => crate::voice_local::prepare().await,
        "voiceLocalSpeak" => crate::voice_local::speak(str_arg(&b, "text")?, b["voice"].as_str()).await?,
        "hello" => {
            let port = hub.port;
            // C5: how many host-native rows this Mac still has (left out when none).
            let native = hub.store.bots().map(|rows| crate::store::native_ids(&rows).len()).unwrap_or_default();
            let mut hello = json!({
                "hostId": hub.host_id,
                "computerId": hub.identity.computer_id(),
                "signKey": hub.identity.sign_pub_b64(),
                "boxKey": hub.identity.box_pub_b64(),
                "cloud": crate::remote::cloud::url(&hub.store),
                "name": crate::service::host_name(),
                "version": env!("CARGO_PKG_VERSION"),
                "protocol": crate::compat::PROTOCOL,
                "minProtocol": crate::compat::MIN_PROTOCOL,
                "os": std::env::consts::OS,
                "device": tokio::task::spawn_blocking(crate::service::device).await?,
                "home": dirs::home_dir().map(|p| p.to_string_lossy().into_owned()),
                "backends": backends::list(),
                "rev": hub.store.current_rev(),
                // `writable: false` while the disk is full or read-only; entries wait in memory meanwhile.
                "store": hub.store_health(true),
                "screen": hub.screen.state(),
                "analytics": hub.analytics.state(),
                // Which kith CLI agent runs use and whether it passes the version gate; reads the kernel's VERSION.
                "cli": tokio::task::spawn_blocking(crate::kernel::current_cli).await?.json(),
                // Shells out to `tailscale`: keep it off the async workers.
                "urls": tokio::task::spawn_blocking(move || crate::service::addresses(port)).await?,
            });
            if native > 0 {
                hello["nativeBots"] = native.into();
            }
            // This host drives the wake queue's clock and runs its turns by id (`cards/resume/wake_clock.rs`) with the ask bridge
            // after each tick: the `wake` module's step reads it (design 2026-11-21-wake-s4 section 4).
            hello["wakeRunner"] = true.into();
            // This host's pull forgets a member who left (`remote::left`): the app shows Leave only to a computer that does.
            hello["memberLeave"] = true.into();
            // `createBot` takes a `requestId`, and people can join a group: an app offers people in a new group only then.
            hello["newGroupPeople"] = crate::chat::room_people::enabled(&hub.store).into();
            hello
        }
        "refreshBackends" => {
            tokio::task::spawn_blocking(backends::hydrate_path).await?;
            backends::refresh_sign_in().await;
            json!({"backends": backends::list()})
        }
        "usageReport" | "agentUsage" | "setAgentLimit" | "agentPeople" | "setPersonBudget" | "botsCap"
        | "setBotsCap" | "personLimit" | "setPersonLimit" => {
            crate::limits::call(method, &b).await?.ok_or_else(|| anyhow::anyhow!("unknown usage method"))?
        }
        "usage" => {
            if b["refresh"].as_bool().unwrap_or(false) {
                usage::refresh(hub).await;
            }
            serde_json::to_value(&*hub.usage.locked())?
        }
        "agentSetup" => {
            let step: crate::agent::term::Step =
                serde_json::from_value(b["step"].clone()).context("`step` is install or login")?;
            let (cols, rows) = term_size(&b);
            // Node.js belongs to the computer, not to one agent.
            let backend = if step == crate::agent::term::Step::Node { "" } else { str_arg(&b, "backend")? };
            json!({"term": hub.terms.start(backend, step, b["method"].as_str(), cols, rows).await?})
        }
        "agentModels" => crate::agent::auth::models(&hub.store, str_arg(&b, "backend")?).await?,
        "agentAuth" | "agentAuthenticate" | "setAgentEnv" => {
            let backend = str_arg(&b, "backend")?;
            let status = match method {
                "agentAuth" => crate::agent::auth::check(&hub.store, backend).await?,
                "agentAuthenticate" => {
                    crate::agent::auth::authenticate(&hub.store, backend, str_arg(&b, "method")?).await?
                }
                _ => {
                    let vars = b["vars"].as_object().ok_or_else(|| anyhow!("`vars` is required"))?;
                    crate::agent::auth::set_env(&hub.store, backend, vars).await?
                }
            };
            // Chats that asked the user to sign in get their messages answered now.
            if status["signedIn"] == true {
                crate::market::requests::agent_signed_in(hub, backend).await?;
            }
            status
        }
        "termInput" => {
            hub.terms.write(str_arg(&b, "term")?, str_arg(&b, "data")?)?;
            json!({})
        }
        "termResize" => {
            let (cols, rows) = term_size(&b);
            hub.terms.resize(str_arg(&b, "term")?, cols, rows)?;
            json!({})
        }
        "termClose" => {
            hub.terms.close(str_arg(&b, "term")?);
            json!({})
        }
        "screenStatus" => hub.screen.state(),
        "requestScreenPermission" => hub.screen.request_permission(&b).await?,
        "screenPrepare" => {
            if !hub.screen.enabled() {
                bail!("Remote screen is turned off on this computer.");
            }
            let ice = if b["relay"].as_bool().unwrap_or(false) {
                crate::remote::cloud::screen_ice(hub, caller.device_key()).await?
            } else {
                crate::screen::local_ice()
            };
            let result = hub.screen.prepare(caller.device_key(), ice)?;
            let session = result["session"].as_str().context("missing screen session")?.to_owned();
            tokio::spawn(crate::screen::watch_viewer(hub.clone(), session, caller.device_key().to_owned()));
            result
        }
        "screenOffer" => {
            let display = b["display"].as_u64().and_then(|d| u32::try_from(d).ok());
            hub.screen.offer(caller.device_key(), str_arg(&b, "sdp")?, str_arg(&b, "session")?, display).await?
        }
        "screenClose" => {
            let session = str_arg(&b, "session")?;
            if hub.screen.owns_session(session, caller.device_key()) {
                hub.screen.close(session).await?;
            }
            json!({})
        }
        "screenTakeover" => {
            hub.screen.takeover(b["on"].as_bool().unwrap_or(false));
            hub.screen.state()
        }
        "setAnalytics" => {
            hub.analytics.set_enabled(&hub.store, b["enabled"].as_bool().unwrap_or(false))?;
            json!({"enabled": hub.analytics.state()})
        }
        "track" => {
            crate::analytics::track(hub, &b)?;
            json!({})
        }
        "reportError" => {
            crate::analytics::errors::report(hub, &b)?;
            json!({})
        }
        "setScreenEnabled" => {
            hub.screen.set_enabled(&hub.store, b["enabled"].as_bool().unwrap_or(false)).await?;
            hub.screen.state()
        }
        // Owner only: on no guest list.
        "sampleCards" => crate::samples::post(hub)?,
        _ => return Ok(ControlFlow::Continue(b)),
    }))
}

fn term_size(b: &Value) -> (u16, u16) {
    let dim = |k: &str, default: u16| b[k].as_u64().and_then(|v| u16::try_from(v).ok()).unwrap_or(default);
    (dim("cols", 80), dim("rows", 24))
}
