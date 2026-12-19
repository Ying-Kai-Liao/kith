//! Marketplace methods: connectors, credentials, Composio and skills.

use super::devices::Caller;
use super::str_arg;
use crate::hub::Hub;
use crate::market;
use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use std::ops::ControlFlow;
use std::sync::Arc;

/// Everything a bot can turn on: installed connectors and connected apps.
pub(super) fn connector_ids(store: &crate::store::Store) -> Result<Vec<String>> {
    Ok(market::list_connectors(store)?["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["id"].as_str().map(str::to_owned))
        .collect())
}

pub(super) async fn call(hub: &Arc<Hub>, caller: &Caller, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    Ok(ControlFlow::Break(match method {
        "credentialUpdateConnector" => {
            let id = str_arg(&b, "id")?;
            let fields = b["fields"].as_object().ok_or_else(|| anyhow!("Credential fields are required"))?;
            // On a blocking thread: a migrated row's account is written by a child process under the connector lock.
            let (edit_hub, edit_id, edit_fields, handle) =
                (hub.clone(), id.to_owned(), fields.clone(), tokio::runtime::Handle::current());
            tokio::task::spawn_blocking(move || {
                market::credentials::edit(&edit_hub.store, &handle, &edit_id, &edit_fields)
            })
            .await??;
            // Nothing left to check when every submitted field was cleared.
            if fields.values().all(|v| v.as_str() == Some("")) {
                json!({"status": "cleared"})
            } else {
                market::verify::verify(&hub.store, id, hub.port).await?
            }
        }
        "credentialStatus" => market::passwords::status(&hub.store)?,
        "credentialLogins" => market::logins::list(&hub.store)?,
        "credentialSaveLogin" => {
            let login = market::logins::save(
                &hub.store,
                str_arg(&b, "site")?,
                b["username"].as_str().unwrap_or_default(),
                str_arg(&b, "password")?,
            )?;
            json!({"login": login.public()})
        }
        "credentialRemoveLogin" => {
            market::logins::remove(&hub.store, str_arg(&b, "id")?)?;
            json!({})
        }
        "credentialSetOnePassword" => {
            market::passwords::set_token(&hub.store, b["token"].as_str().unwrap_or_default()).await?
        }
        "connectorRuntime" => {
            let id = str_arg(&b, "id")?;
            // R-checkedOld: every host-made call, migrated connector or not, asks the tables first.
            let held = market::access::check(hub, id, &market::access::Who::from_body(&b)).await?;
            // A guest's account is theirs and lives in the core's envelope, which exec puts in the server's own
            // environment. The connector row's environment is the owner's vault: never handed to a guest's proxy.
            if held.guest {
                return Err(anyhow!("{id} is run from this guest's own account, not from the owner's settings"));
            }
            let c = market::connectors(&hub.store)?
                .into_iter()
                .find(|c| c.id == id)
                .ok_or_else(|| anyhow!("Unknown connector"))?;
            // Plan 7.5 step 4, environment first (O5, MUST 4): a migrated row's keys are an account's. The old-form proxy
            // is given the launch with no value and fills it from its own environment, which `kith-auth exec` filled from
            // the agent's current account. Only a proxy whose environment lacks a declared name asks again with `vault`.
            if let Some(launch) = market::launch::Launch::of(&c) {
                if b["vault"].as_bool() != Some(true) {
                    return Ok(ControlFlow::Break(json!({
                        "command": c.command, "args": launch.args, "env": {},
                        "secretArgs": c.secret_args, "secrets": launch.secrets,
                    })));
                }
                market::launch::fallback_ok(&c, &held)?;
            }
            let mut env = serde_json::Map::new();
            for (k, v) in &c.env {
                env.insert(k.clone(), market::passwords::resolve(&hub.store, v).await?.into());
            }
            json!({"command":c.command,"args":c.args,"env":env,"secretArgs":c.secret_args})
        }
        "connectorInfo" => market::connector_info(&hub.store, str_arg(&b, "registryName")?).await?,
        "connectorRequestFinish" => market::requests::finish(hub, &b).await?,
        "connectorVerify" => market::verify::verify(&hub.store, str_arg(&b, "id")?, hub.port).await?,
        "composioCall" => {
            let connector = str_arg(&b, "connector")?;
            let held = market::access::check(hub, connector, &market::access::Who::from_body(&b)).await?;
            let result = market::composio::call(
                &hub.store,
                connector,
                str_arg(&b, "name")?,
                b.get("arguments").unwrap_or(&Value::Null),
                &held,
            )
            .await?;
            json!({"result": result})
        }
        "composioStatus" => {
            // The clients poll this: a connection made elsewhere (the phone's browser) shows up without the sheet open.
            let polled = hub.clone();
            tokio::spawn(async move {
                // A release that failed once finishes here, whoever asks.
                if let Err(error) = market::removal::settle_owed(&polled.store, &market::removal::AuthCli, None).await {
                    tracing::warn!(error = format!("{error:#}"), "couldn't finish releasing a Composio app");
                }
                // Guests' accounts: owed deletes, closing marks and open sign-ins, whether or not a guest calls in.
                if let Err(error) =
                    market::own_accounts::settle_all(&polled.store, &market::own_accounts::RealCore).await
                {
                    tracing::debug!(error = format!("{error:#}"), "a guest accounts pass left something for the next");
                }
                market::composio::refresh_soon(&polled.store).await;
            });
            market::composio::status(&hub.store)?
        }
        "setComposioKey" => {
            let key = b["key"].as_str().unwrap_or_default();
            let grants = market::removal::AuthCli;
            // Another key (or none) is another Composio project: what the guests made under the old one is kept, closed and
            // owed around the change (`around_key_change`); the same key again changes nothing.
            market::own_accounts::around_key_change(&hub.store, &market::own_accounts::RealCore, key, async {
                if key.trim().is_empty() {
                    // Forgetting the key drops the apps with it: no agent keeps one for a later key to bring back.
                    market::removal::release_composio(&hub.store, &grants).await?;
                    let answer = market::composio::set_key(&hub.store, key).await?;
                    market::removal::settle_owed(&hub.store, &grants, None).await?;
                    Ok(answer)
                } else {
                    // Another key may be another Composio project: apps it doesn't list are released like a removed app.
                    // The comparison is noted first and made on the first good read with the new key, which may be a later one.
                    market::removal::note_key_change(&hub.store)?;
                    let answer = market::composio::set_key(&hub.store, key).await?;
                    market::removal::settle_owed(&hub.store, &grants, None).await?;
                    Ok(answer)
                }
            })
            .await?
        }
        "composioToolkits" => {
            market::composio::toolkits(
                &hub.store,
                b["search"].as_str().unwrap_or_default(),
                b["cursor"].as_str().unwrap_or_default(),
            )
            .await?
        }
        "composioConnect" => {
            let toolkit = str_arg(&b, "toolkit")?;
            // An app being disconnected is finished first: a new account must not meet an old grant.
            market::removal::settle_owed(&hub.store, &market::removal::AuthCli, Some(&toolkit.to_lowercase())).await?;
            market::composio::connect(&hub.store, toolkit).await?
        }
        "composioConnectFields" => {
            market::removal::settle_owed(
                &hub.store,
                &market::removal::AuthCli,
                Some(&str_arg(&b, "toolkit")?.to_lowercase()),
            )
            .await?;
            let fields = b["fields"].as_object().ok_or_else(|| anyhow!("`fields` is required"))?;
            market::composio::connect_with_fields(&hub.store, str_arg(&b, "toolkit")?, str_arg(&b, "mode")?, fields)
                .await?
        }
        // All or nothing: every holder, the accounts at Composio, the app. The same as `removeConnector` on its id.
        "composioDisconnect" => {
            let own = format!("{}{}", market::composio::PREFIX, str_arg(&b, "toolkit")?);
            market::own_accounts::close_guests(&hub.store, &market::own_accounts::RealCore, Some(&own)).await;
            market::removal::remove_composio(&hub.store, str_arg(&b, "toolkit")?, &market::removal::AuthCli).await?;
            json!({})
        }
        "composioConnection" => {
            market::removal::settle_owed(&hub.store, &market::removal::AuthCli, None).await?;
            market::composio::connection(&hub.store, str_arg(&b, "id")?).await?
        }
        "marketConnectors" => {
            market::browse_connectors(
                &hub.store,
                b["search"].as_str().unwrap_or_default(),
                b["cursor"].as_str().unwrap_or_default(),
            )
            .await?
        }
        "marketSkills" => market::browse_skills(&hub.store).await?,
        "connectors" => market::list_connectors(&hub.store)?,
        "importConnectors" => market::import_connectors(&hub.store, str_arg(&b, "config")?).await?,
        "installConnector" => {
            let c = if b["registryName"].is_string() {
                market::install_connector(
                    &hub.store,
                    str_arg(&b, "registryName")?,
                    str_arg(&b, "option")?,
                    &b["inputs"],
                )
                .await?
            } else {
                market::add_custom_connector(&hub.store, &b).await?
            };
            json!({"connector": c})
        }
        // Owner-only, on no member or bot list: the one-tap connect card's steps (cards/connect.rs).
        "connectStart" => {
            crate::cards::connect::connect_start(hub, str_arg(&b, "entryId")?, matches!(caller, Caller::Local)).await?
        }
        "connectFields" => {
            let fields = b["fields"].as_object().ok_or_else(|| anyhow!("`fields` is required"))?;
            crate::cards::connect::connect_fields(hub, str_arg(&b, "entryId")?, str_arg(&b, "mode")?, fields).await?
        }
        "connectCheck" => crate::cards::connect::connect_check(hub, str_arg(&b, "entryId")?).await?,
        "connectorSignIn" => {
            // The browser can only reach this host's loopback page when it runs on this computer.
            let callback = if matches!(caller, Caller::Local) {
                market::oauth::Callback::Host
            } else {
                market::oauth::Callback::App
            };
            market::oauth::start(&hub.store, hub.port, str_arg(&b, "id")?, callback, b["account"].as_str()).await?
        }
        "connectorSignInFinish" => {
            let c =
                market::oauth::finish_for_cards(hub, str_arg(&b, "state")?, b["code"].as_str(), b["error"].as_str())
                    .await?;
            json!({"connector": c.public()})
        }
        // Owner-only, on no member or bot list: forgets the owner's own sign-in of an OAuth connector, keeps the registration.
        "connectorSignOut" => {
            let c = market::oauth::sign_out_host(&hub.store, str_arg(&b, "id")?)?;
            json!({"connector": c.public()})
        }
        "connectorTarget" => {
            let id = str_arg(&b, "id")?;
            let held = market::access::check(hub, id, &market::access::Who::from_body(&b)).await?;
            // A proxy whose environment lacks a header variable asks again with `vault` (O5, MUST 4): the vault's headers
            // go only to the account the migration copied them to.
            let vault = b["vault"].as_bool() == Some(true);
            if vault
                && let Some(c) = market::connectors(&hub.store)?.into_iter().find(|c| c.id == id)
                && market::launch::through_auth(&c)
            {
                market::launch::fallback_ok(&c, &held)?;
            }
            market::oauth::target_with_vault(&hub.store, id, b["stale"].as_bool().unwrap_or(false), &held, vault)
                .await?
        }
        "removeConnector" => {
            let id = str_arg(&b, "id")?;
            if let Some(toolkit) = id.strip_prefix(market::composio::PREFIX) {
                market::own_accounts::close_guests(&hub.store, &market::own_accounts::RealCore, Some(id)).await;
                // Every grant row first and again after (an id is reused on reconnect, so none may be left behind).
                market::removal::remove_composio(&hub.store, toolkit, &market::removal::AuthCli).await?;
            } else {
                // Key and Access cards of the connector first: its accounts are answerable cards' targets now (O5).
                crate::cards::withdraw_service(hub, id);
                market::removal::remove(&hub.store, id, &market::removal::AuthCli).await?;
            }
            json!({})
        }
        // Owner-only: not on the member or bot lists. `{id?, check}` -> `{items: [{id, from, to, applied, error?}]}`.
        "updateConnector" => {
            let items =
                market::update_connector(&hub.store, b["id"].as_str(), b["check"].as_bool().unwrap_or(true)).await?;
            json!({"items": items})
        }
        // Owner-only, like updateConnector: puts back the last version that passed its check and holds the other off.
        "rollbackConnector" => market::rollback_connector(&hub.store, str_arg(&b, "id")?)?,
        "skills" => market::list_skills(&hub.store),
        "skillDetails" => market::skill_details(&hub.store, &b).await?,
        "installSkill" => {
            let s = if b["source"].is_string() {
                market::install_skill(&hub.store, str_arg(&b, "source")?).await?
            } else {
                market::add_custom_skill(&hub.store, &b)?
            };
            json!({"skill": s})
        }
        "removeSkill" => {
            market::remove_skill(&hub.store, str_arg(&b, "id")?)?;
            json!({})
        }
        _ => return Ok(ControlFlow::Continue(b)),
    }))
}
