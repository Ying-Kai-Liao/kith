//! Marketplace methods: connectors, credentials, Composio and skills.

use super::devices::Caller;
use super::str_arg;
use crate::hub::Hub;
use crate::market;
use anyhow::{Result, anyhow, bail};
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
            market::update_connectors(&hub.store, |all| {
                let c = all.iter_mut().find(|c| c.id == id).ok_or_else(|| anyhow!("Unknown connector"))?;
                let values = if c.command.is_some() { &mut c.env } else { &mut c.headers };
                for (key, value) in fields {
                    if !values.contains_key(key) {
                        bail!("Unknown credential field");
                    }
                    // An empty value clears the field (the Keys screen's Delete).
                    let value = value
                        .as_str()
                        .filter(|s| s.len() <= 64 * 1024)
                        .ok_or_else(|| anyhow!("Invalid credential value"))?;
                    values.insert(key.clone(), value.to_owned());
                }
                Ok(())
            })?;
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
            market::access::check(id, &market::access::Who::from_body(&b)).await?;
            let c = market::connectors(&hub.store)?
                .into_iter()
                .find(|c| c.id == id)
                .ok_or_else(|| anyhow!("Unknown connector"))?;
            // Plan 7.5 step 4: from here its keys are an account's, and the host serves no value for it.
            if market::launch::through_auth(&c) {
                bail!(
                    "{} now starts through kith-auth with its account's keys; connect it to the agent instead",
                    c.name
                );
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
            market::access::check(connector, &market::access::Who::from_body(&b)).await?;
            let result = market::composio::call(
                &hub.store,
                connector,
                str_arg(&b, "name")?,
                b.get("arguments").unwrap_or(&Value::Null),
            )
            .await?;
            json!({"result": result})
        }
        "composioStatus" => market::composio::status(&hub.store)?,
        "setComposioKey" => market::composio::set_key(&hub.store, b["key"].as_str().unwrap_or_default()).await?,
        "composioToolkits" => {
            market::composio::toolkits(
                &hub.store,
                b["search"].as_str().unwrap_or_default(),
                b["cursor"].as_str().unwrap_or_default(),
            )
            .await?
        }
        "composioConnect" => market::composio::connect(&hub.store, str_arg(&b, "toolkit")?).await?,
        "composioConnectFields" => {
            let fields = b["fields"].as_object().ok_or_else(|| anyhow!("`fields` is required"))?;
            market::composio::connect_with_fields(&hub.store, str_arg(&b, "toolkit")?, str_arg(&b, "mode")?, fields)
                .await?
        }
        "composioConnection" => market::composio::connection(&hub.store, str_arg(&b, "id")?).await?,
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
            let c = market::oauth::finish(&hub.store, str_arg(&b, "state")?, b["code"].as_str(), b["error"].as_str())
                .await?;
            json!({"connector": c.public()})
        }
        "connectorTarget" => {
            let id = str_arg(&b, "id")?;
            let held = market::access::check(id, &market::access::Who::from_body(&b)).await?;
            market::oauth::target(&hub.store, id, b["stale"].as_bool().unwrap_or(false), &held).await?
        }
        "removeConnector" => {
            let id = str_arg(&b, "id")?;
            match id.strip_prefix(market::composio::PREFIX) {
                Some(toolkit) => {
                    // Grants first: an agent must not keep a connector that is gone (a failure names the agent).
                    super::kith_tools::disconnect_everywhere(id).await?;
                    market::composio::disconnect(&hub.store, toolkit).await?;
                }
                None => market::removal::remove(&hub.store, id, &market::removal::AuthCli).await?,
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
