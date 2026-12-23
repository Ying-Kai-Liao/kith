//! Durable, non-secret connection requests. Only the client submits credentials.
//! Agents no longer raise connection, secret, app or login cards; `finish` still closes
//! the ones created before that, and the agent sign-in card is posted by the host.
use crate::{
    LockExt,
    agent::bot::Cmd,
    hub::Hub,
    remote::push::AlertKind,
    store::{BotConfig, Entry, EntryKind, Lane, now_ms},
};
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashSet, sync::Arc};

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum RequestKind {
    Connection,
    Secret,
    App,
    Login,
    /// The bot's own agent (Claude Code…) needs signing in; posted by the host, not a tool.
    Agent,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum RequestStatus {
    Pending,
    Ready,
    Cancelled,
}

fn has_status(request: &Value, status: RequestStatus) -> bool {
    serde_json::from_value::<RequestStatus>(request["status"].clone()).ok() == Some(status)
}

const MAX_AGE: i64 = 24 * 60 * 60 * 1000;
static MUTATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Agent sign-in cards change from bot actors and API calls alike (no `.await` while held).
static SIGN_IN: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// `bot`'s turn failed because agent `backend` (`name`) needs signing in: a card asks the owner to, and `entries` (the
/// user messages it couldn't answer) go out again once they have. In the owner's chat the card is in `lane`. For an
/// invited person or a room the card is in a chat of the owner's own, with a push: the login is the owner's. One card
/// per bot, backend and who waits; messages that fail later join it. Whether this is a new wait.
pub fn invite_agent_sign_in(
    hub: &Hub,
    bot: &BotConfig,
    lane: &Lane,
    backend: &str,
    name: &str,
    entries: &[String],
) -> Result<bool> {
    let _guard = SIGN_IN.locked();
    let waiting = bot.person.as_deref();
    // A card past `MAX_AGE` can't be finished or send anything again, so it is not joined.
    let open = hub.store.pending_sign_ins(backend)?.into_iter().find(|card| {
        let request = &card.data["connectionRequest"];
        request["botId"] == bot.id.as_str()
            && request["waiting"].as_str() == waiting
            && now_ms() - card.created_at <= MAX_AGE
    });
    if let Some(card) = open {
        let mut data = card.data;
        let mut ids = data["connectionRequest"]["entryIds"].as_array().cloned().unwrap_or_default();
        for id in entries {
            if !ids.iter().any(|v| v == id.as_str()) {
                ids.push(json!(id));
            }
        }
        data["connectionRequest"]["entryIds"] = Value::Array(ids);
        hub.set_entry(&card.id, &data).ok_or_else(|| anyhow!("Could not update the sign-in request"))?;
        return Ok(false);
    }
    let mut request = json!({"kind": RequestKind::Agent, "status": RequestStatus::Pending, "title": name,
        "botId": bot.id, "backend": backend, "entryIds": entries});
    // The card's title names the agent. The apps show two lines of the text.
    let (owner_chat, lane, text) = match waiting {
        None => (None, lane.clone(), "Needs you to sign in. Your message goes out again once you're signed in.".into()),
        Some(person) => {
            request["waiting"] = json!(person);
            let mut chat = crate::cards::chat_for(hub, "", bot.hq_agent.as_deref().unwrap_or("kith"));
            // The agent has no chat of the owner's here: the apps show a sign-in card in a real chat, so kith's.
            if hub.store.bot(&chat.id)?.is_none() {
                chat = crate::cards::chat_for(hub, "", "kith");
            }
            let text = if crate::chat::room_turn::is_room_person(person) {
                "A group room is waiting for you to sign in.".into()
            } else {
                let who = hub.store.person(person).map(|p| p.name).filter(|n| !n.is_empty());
                let who = who.unwrap_or_else(|| person.to_owned());
                format!("{who} is waiting. Their message goes out again once you sign in.")
            };
            (Some(chat.clone()), Lane::main(&chat.id), text)
        }
    };
    hub.add_entry(
        &lane,
        EntryKind::Notice,
        hub.store.max_turn(&lane.chat),
        &json!({"text": text, "connectionRequest": request}),
    )
    .ok_or_else(|| anyhow!("Could not save the sign-in request"))?;
    if let Some(chat) = owner_chat {
        let title = format!("Sign in to {name}");
        crate::remote::push::notify(hub, &chat, Some(&chat.id), &title, &text, AlertKind::NeedsInput);
    }
    Ok(true)
}

/// What an invited person or a room reads while the owner has to sign in. `again`: a message of theirs is held.
pub fn waiting_line(owner: &str, harness: &str, again: bool) -> String {
    let after = if again { " Your message goes out again after that." } else { "" };
    format!("Waiting for {owner} to sign in to {harness}.{after}")
}

/// Marks `backend`'s pending sign-in cards ready and hands them back: under the lock, so each is taken once.
fn take_sign_ins(hub: &Hub, backend: &str) -> Result<Vec<Entry>> {
    let _guard = SIGN_IN.locked();
    let cards = hub.store.pending_sign_ins(backend)?;
    for card in &cards {
        let mut data = card.data.clone();
        data["connectionRequest"]["status"] = serde_json::to_value(RequestStatus::Ready)?;
        hub.set_entry(&card.id, &data).ok_or_else(|| anyhow!("Could not complete the sign-in request"))?;
    }
    Ok(cards)
}

/// Whether `person` still gets `agent`. A no, or nobody to ask, sends nothing for them.
async fn still_holds(hub: &Hub, person: &str, agent: Option<&str>) -> bool {
    let Some(agent) = agent else { return false };
    let held = crate::remote::core_revokes::held_under(person).await;
    if hub.store.suspended_people().is_ok_and(|s| held.iter().any(|id| s.contains(id))) {
        return false;
    }
    crate::api::roles::may_use_checked(person, agent).await == Some(true)
}

/// Agent `backend` is signed in now: its sign-in cards complete, and the messages they hold go
/// out again (a card older than a day only completes).
pub async fn agent_signed_in(hub: &Hub, backend: &str) -> Result<()> {
    let mut sent = HashSet::new();
    for card in take_sign_ins(hub, backend)? {
        let request = &card.data["connectionRequest"];
        // The bot that waits; the card itself may be in the owner's chat.
        let Some(waiting) = request["botId"].as_str() else { continue };
        // The cards are all ready by now: a failure here must not lose the later ones' messages.
        let bot = match hub.store.bot(waiting) {
            Ok(bot) => bot.filter(|b| !b.deleted),
            Err(error) => {
                tracing::warn!(bot = waiting, error = format!("{error:#}"), "signed in, but couldn't read the chat");
                continue;
            }
        };
        let Some(bot) = bot else { continue };
        let ids = request["entryIds"].as_array().cloned().unwrap_or_default();
        if ids.is_empty() || now_ms() - card.created_at > MAX_AGE {
            continue;
        }
        if let Some(person) = bot.config.person.as_deref()
            && !still_holds(hub, person, bot.config.hq_agent.as_deref()).await
        {
            tracing::warn!(bot = waiting, "signed in, but the person's messages are not sent again: no access");
            continue;
        }
        for mut entry in ids.iter().filter_map(Value::as_str).filter_map(|id| hub.store.entry(id)) {
            if !sent.insert(entry.id.clone()) {
                continue;
            }
            let attachments = entry.data["attachments"].as_array().cloned().unwrap_or_default();
            let text = entry.data["text"].as_str().unwrap_or_default();
            let call = entry.data["via"] == "call";
            let prompt = crate::chat::prompt::of_message(&hub.store, &bot.config, text, &attachments, call);
            entry.data["status"] = "queued".into();
            hub.set_entry(&entry.id, &entry.data);
            let lane = Lane { chat: entry.bot_id.clone(), thread: entry.thread_id.clone() };
            let command = Cmd::Send { lane, entry_id: entry.id, text: prompt, route: false };
            if let Err(error) = hub.send_cmd(waiting, command) {
                tracing::warn!(bot = waiting, error = format!("{error:#}"), "signed in, but couldn't send again");
            }
        }
    }
    Ok(())
}

fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key].as_str().filter(|s| !s.is_empty()).ok_or_else(|| anyhow!("{key} is required"))
}

fn pending(hub: &Hub, id: &str, cancelling: bool) -> Result<Entry> {
    let e = hub.store.entry(id).ok_or_else(|| anyhow!("Unknown connection request"))?;
    if !has_status(&e.data["connectionRequest"], RequestStatus::Pending) {
        bail!("This request is already completed or cancelled");
    }
    if !cancelling && now_ms() - e.created_at > MAX_AGE {
        bail!("This request expired. Ask the bot for a new request.");
    }
    let bot = text(&e.data["connectionRequest"], "botId")?;
    hub.store.bot(bot)?.filter(|b| !b.deleted).ok_or_else(|| anyhow!("The requesting bot was removed"))?;
    Ok(e)
}

pub async fn finish(hub: &Arc<Hub>, args: &Value) -> Result<Value> {
    let _guard = MUTATION.lock().await;
    let id = text(args, "entryId")?;
    if let Some(entry) = hub.store.entry(id)
        && has_status(&entry.data["connectionRequest"], RequestStatus::Ready)
    {
        return Ok(json!({"entry":entry}));
    }
    let e = pending(hub, id, args["cancel"] == true)?;
    let request = &e.data["connectionRequest"];
    let kind: RequestKind = serde_json::from_value(request["kind"].clone())?;
    if args["cancel"] == true {
        let mut data = e.data.clone();
        data["connectionRequest"]["status"] = serde_json::to_value(RequestStatus::Cancelled)?;
        return Ok(json!({"entry":hub.set_entry(id, &data).ok_or_else(|| anyhow!("Could not cancel request"))?}));
    }
    if kind == RequestKind::Agent {
        let backend = text(request, "backend")?;
        if crate::agent::auth::check(&hub.store, backend).await?["signedIn"] != true {
            bail!("{} isn't signed in yet.", request["title"].as_str().unwrap_or("The agent"));
        }
        agent_signed_in(hub, backend).await?;
        return Ok(json!({"entry": hub.store.entry(id)}));
    }
    if kind == RequestKind::Login {
        let login = super::logins::save(
            &hub.store,
            text(request, "site")?,
            args["username"].as_str().unwrap_or_default(),
            text(args, "value")?,
        )?;
        let note = format!(
            "[Login for {} saved as `{}`{}. The password is never shown to you. Continue the task.]",
            login.site,
            login.id,
            if login.username.is_empty() { String::new() } else { format!(" (username {})", login.username) }
        );
        return complete(hub, &e, id, note);
    }
    let connector_id = request["connectorId"]
        .as_str()
        .or(args["connectorId"].as_str())
        .ok_or_else(|| anyhow!("Choose a connector"))?;
    if kind != RequestKind::App {
        super::update_connectors(&hub.store, |all| {
            let c = all.iter_mut().find(|c| c.id == connector_id).ok_or_else(|| anyhow!("Unknown connector"))?;
            if request["connectorId"].is_null() && request["registryName"].as_str() != c.registry_name.as_deref() {
                bail!("This connector does not match the request");
            }
            if kind == RequestKind::Secret {
                if c.migrated {
                    // The vault isn't where a migrated row's keys live: a value saved there would never reach the agent.
                    bail!(
                        "{} keeps its keys in its account now; remove and add the connector again to change them",
                        c.name
                    );
                }
                let value = text(args, "value")?;
                if value.len() > 64 * 1024 {
                    bail!("Credential is too large");
                }
                let field = text(request, "field")?.to_owned();
                match text(request, "location")? {
                    "env" if c.command.is_some() => {
                        c.env.insert(field, value.to_owned());
                    }
                    "header" if c.url.is_some() => {
                        c.headers.insert(field, value.to_owned());
                    }
                    _ => bail!("Credential destination does not match this connector"),
                }
            }
            Ok(())
        })?;
    }
    super::verify::verify(&hub.store, connector_id, hub.port).await?;
    let bot = text(request, "botId")?;
    let row = hub.store.bot(bot)?.ok_or_else(|| anyhow!("Unknown bot"))?;
    if row.config.is_group() {
        bail!("A group can't be connected");
    }
    // A connector reaches a kith agent only through its grant (`kith <agent> connect`, idempotent); its error goes to
    // the card. `BotConfig.connectors` is never written.
    let agent = row.config.hq_agent.as_deref().ok_or_else(|| anyhow!("Only kith agents can be connected"))?;
    crate::api::kith_tools::connect(agent, connector_id).await?;
    let note = format!(
        "[Connection setup completed: {}. Credentials were submitted securely and are not in this conversation. Continue the task.]",
        request["title"].as_str().unwrap_or("Connector")
    );
    complete(hub, &e, id, note)
}

/// Marks a request ready and resumes its bot once with `note`.
fn complete(hub: &Arc<Hub>, e: &Entry, id: &str, note: String) -> Result<Value> {
    let bot = text(&e.data["connectionRequest"], "botId")?.to_owned();
    let mut data = e.data.clone();
    data["connectionRequest"]["status"] = serde_json::to_value(RequestStatus::Ready)?;
    let entry = hub.set_entry(id, &data).ok_or_else(|| anyhow!("Could not complete request"))?;
    let lane = Lane { chat: e.bot_id.clone(), thread: e.thread_id.clone() };
    let (ack, added) = hub.add_entry_once(
        &format!("connection-ack-{id}"),
        &lane,
        EntryKind::User,
        // Written for the user, not by them: memory doesn't take it as their words.
        &json!({"text":note,"status":"queued","from":"host"}),
    )?;
    if added {
        hub.send_cmd(&bot, Cmd::Send { lane, entry_id: ack.id, text: note, route: false })?;
    }
    Ok(json!({"entry":entry}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::connectors;
    use crate::store::{BotConfig, Store};
    use std::path::{Path, PathBuf};

    fn fixture() -> (Arc<Hub>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("kith-credentials-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(Path::new(":memory:")).unwrap();
        let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/team_agent.py");
        let cfg: BotConfig = serde_json::from_value(json!({"id":"bot","name":"bot","backend":"fixture","cwd":dir,"command":crate::shell::python(&agent),"notify":false})).unwrap();
        store.save_bot(&cfg).unwrap();
        let python = if cfg!(windows) { "python" } else { "python3" };
        let c: super::super::Connector = serde_json::from_value(json!({"id":"fixture","name":"Fixture","command":python,"args":[PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/credential_mcp.py")]})).unwrap();
        super::super::save_connectors(&store, &[c]).unwrap();
        let hub = Hub::new(
            store,
            "test".into(),
            crate::remote::identity::Identity::load_or_create(&dir).unwrap(),
            "test".into(),
            19222,
        );
        hub.start().unwrap();
        (hub, dir)
    }

    /// The cards an older host raised through the connector tools, so `finish` still closes them.
    fn old_card(hub: &Hub, text: &str, request: &Value) -> Value {
        let entry = hub
            .add_entry(
                &Lane::main("bot"),
                EntryKind::Notice,
                hub.store.max_turn("bot"),
                &json!({"text": text, "connectionRequest": request}),
            )
            .unwrap();
        json!({"requestId": entry.id, "status": "waitingForUser"})
    }

    fn old_secret_card(hub: &Hub, args: &Value) -> Value {
        old_card(
            hub,
            args["reason"].as_str().unwrap(),
            &json!({"kind": RequestKind::Secret, "status": RequestStatus::Pending, "title": "Fixture",
                "registryName": null, "connectorId": args["connectorId"], "botId": "bot",
                "field": args["field"], "location": args["location"]}),
        )
    }

    fn old_login_card(hub: &Hub, args: &Value) -> Value {
        let site = super::super::logins::normalize_site(args["site"].as_str().unwrap());
        old_card(
            hub,
            args["reason"].as_str().unwrap(),
            &json!({"kind": RequestKind::Login, "status": RequestStatus::Pending, "title": site, "site": site,
                "botId": "bot"}),
        )
    }

    /// Makes the fixture bot a kith agent on the stand-in kernel (its folder is `<dir>/bot`); hold the guard for the test.
    async fn kith_bot(hub: &Hub, dir: &Path) -> tokio::sync::MutexGuard<'static, ()> {
        let one = loop {
            match crate::remote::account::ONE_AT_A_TIME.try_lock() {
                Ok(guard) => break guard,
                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
            }
        };
        *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap() =
            Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/kernel_agents.py"));
        std::fs::create_dir_all(dir.join("bot")).unwrap();
        let mut cfg = hub.store.bot("bot").unwrap().unwrap().config;
        cfg.hq_agent =
            Some(crate::store::AgentName::new(format!("{}.bot", dir.file_name().unwrap().to_string_lossy())).unwrap());
        hub.store.save_bot(&cfg).unwrap();
        hub.send_cmd("bot", Cmd::Reconfigure(Box::new(cfg))).unwrap();
        one
    }

    #[cfg_attr(windows, ignore = "runs the Python fixtures/kernel_agents.py as the kernel")]
    #[tokio::test]
    async fn secure_submission_grants_connector_and_resumes_only_once() {
        let (hub, dir) = fixture();
        let _one = kith_bot(&hub, &dir).await;
        let r = old_secret_card(
            &hub,
            &json!({"connectorId":"fixture","field":"API_KEY","location":"env","reason":"Connect the test service"}),
        );
        let id = r["requestId"].as_str().unwrap();
        let submitted = json!({"entryId":id,"value":"test-private-key"});
        let first = finish(&hub, &submitted).await.unwrap();
        assert_eq!(first["entry"]["data"]["connectionRequest"]["status"], "ready");
        assert!(!first.to_string().contains("test-private-key"));
        // The grant went through `kith <agent> connect`; the bot's own config is untouched.
        let granted = std::fs::read_to_string(dir.join("bot/connected.log")).unwrap();
        assert_eq!(granted.trim(), "fixture");
        assert_eq!(hub.store.bot("bot").unwrap().unwrap().config.connectors.len(), 0);
        assert!(hub.store.kv_read("connectors").unwrap().is_none_or(|v| !v.contains("test-private-key")));
        finish(&hub, &submitted).await.unwrap();
        let history = hub.store.history("bot", i64::MAX, 100).unwrap();
        assert_eq!(history.iter().filter(|e| e.id == format!("connection-ack-{id}")).count(), 1);
        assert!(!serde_json::to_string(&history).unwrap().contains("test-private-key"));
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
        *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    #[tokio::test]
    async fn a_bot_that_is_not_a_kith_agent_is_refused_and_the_card_stays_open() {
        let (hub, dir) = fixture();
        let r = old_secret_card(
            &hub,
            &json!({"connectorId":"fixture","field":"API_KEY","location":"env","reason":"Connect the test service"}),
        );
        let id = r["requestId"].as_str().unwrap();
        assert!(finish(&hub, &json!({"entryId":id,"value":"test-private-key"})).await.is_err());
        assert_eq!(hub.store.entry(id).unwrap().data["connectionRequest"]["status"], "pending");
        assert_eq!(hub.store.bot("bot").unwrap().unwrap().config.connectors.len(), 0);
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn remote_control_devices_cannot_retrieve_credentials_or_forge_requests() {
        let caller =
            crate::api::devices::Caller::Device { key: "test".into(), scopes: vec![crate::store::Scope::Control] };
        for method in ["connectorRuntime", "connectorTarget"] {
            assert!(crate::api::devices::permit(&caller, method).is_err());
        }
        assert!(crate::api::devices::permit(&caller, "connectorRequestFinish").is_ok());
    }

    #[tokio::test]
    async fn saved_login_resumes_the_bot_without_its_password() {
        let (hub, dir) = fixture();
        let r = old_login_card(&hub, &json!({"site":"https://www.GitHub.com/login","reason":"Sign in to open the PR"}));
        let id = r["requestId"].as_str().unwrap();
        let done = finish(&hub, &json!({"entryId":id,"username":"kevin","value":"hunter2-private"})).await.unwrap();
        assert_eq!(done["entry"]["data"]["connectionRequest"]["status"], "ready");
        let listed = super::super::logins::list(&hub.store).unwrap();
        assert_eq!(listed["items"][0]["site"], "github.com");
        assert_eq!(listed["items"][0]["username"], "kevin");
        assert!(!listed.to_string().contains("hunter2-private"));
        assert!(hub.store.kv_read("logins").unwrap().is_none_or(|v| !v.contains("hunter2-private")));
        let history = hub.store.history("bot", i64::MAX, 100).unwrap();
        let history = serde_json::to_string(&history).unwrap();
        assert!(history.contains("saved as") && !history.contains("hunter2-private"));
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A chat of `agent` (the owner's, or `person`'s), as the hq sync keeps it.
    fn chat(hub: &Hub, id: &str, agent: &str, person: Option<&str>) -> BotConfig {
        let cfg: BotConfig = serde_json::from_value(json!({"id": id, "name": id, "backend": "fixture",
            "cwd": std::env::temp_dir(), "hqAgent": agent, "person": person}))
        .unwrap();
        hub.store.save_bot(&cfg).unwrap();
        cfg
    }

    fn said(hub: &Hub, bot: &BotConfig, text: &str) -> String {
        let data = json!({"text": text, "status": "sent"});
        hub.add_entry(&Lane::main(&bot.id), EntryKind::User, 1, &data).unwrap().id
    }

    #[tokio::test]
    async fn a_persons_sign_in_card_is_the_owners_with_one_push_per_wait() {
        let rig = crate::api::rig::Rig::new().await;
        let hub = &rig.hub;
        let name = format!("Fixture-{}", uuid::Uuid::new_v4());
        let owner = chat(hub, "owner-house", "house", None);
        let sam = chat(hub, "sam-house", "house", Some("sam"));
        let ann = chat(hub, "ann-house", "house", Some("ann"));
        let (first, second) = (said(hub, &sam, "one"), said(hub, &sam, "two"));
        let ask = |bot: &BotConfig, ids: &[String]| {
            invite_agent_sign_in(hub, bot, &Lane::main(&bot.id), "fixture", &name, ids).unwrap()
        };
        assert!(ask(&sam, std::slice::from_ref(&first)), "a new wait");
        assert!(!ask(&sam, std::slice::from_ref(&second)), "the same wait");
        assert!(ask(&ann, &[]), "another person's own wait");
        let cards = hub.store.pending_sign_ins("fixture").unwrap();
        assert_eq!(cards.len(), 2);
        assert!(cards.iter().all(|c| c.bot_id == owner.id), "never in the person's chat");
        let request = |id: &str| cards.iter().find(|c| c.data["connectionRequest"]["botId"] == id).unwrap();
        assert_eq!(request(&sam.id).data["connectionRequest"]["entryIds"], json!([first, second]));
        assert_eq!(request(&sam.id).data["text"], "sam is waiting. Their message goes out again once you sign in.");
        let title = format!("Sign in to {name}");
        let pushes = crate::remote::push::SENT.locked().iter().filter(|p| p.starts_with(&title)).count();
        assert_eq!(pushes, 2, "one push for each wait, none for a message that joins");
        // The owner's own wait stays apart from a room's, which runs as the same bot.
        let mut room = owner.clone();
        room.person = Some("room-r1".into());
        assert!(ask(&owner, &[]));
        assert!(ask(&room, &[]));
        assert_eq!(hub.store.pending_sign_ins("fixture").unwrap().len(), 4);
    }

    #[tokio::test]
    async fn without_a_chat_of_the_agent_the_card_is_in_the_owners_kith_chat() {
        let rig = crate::api::rig::Rig::new().await;
        let hub = &rig.hub;
        let kith = chat(hub, "owner-kith", "kith", None);
        let sam = chat(hub, "sam-house", "house", Some("sam"));
        invite_agent_sign_in(hub, &sam, &Lane::main(&sam.id), "fixture", "Fixture", &[]).unwrap();
        assert_eq!(hub.store.pending_sign_ins("fixture").unwrap()[0].bot_id, kith.id);
    }

    #[tokio::test]
    async fn after_sign_in_a_persons_messages_go_out_once_and_only_while_they_hold_the_agent() {
        let rig = crate::api::rig::Rig::new().await;
        let hub = &rig.hub;
        for person in ["sam", "ann", "bo"] {
            rig.auth(&["person", person]);
            rig.auth(&["member", "house", person, "preset=member"]);
        }
        chat(hub, "owner-house", "house", None);
        let held = ["sam", "ann", "bo"].map(|person| {
            let bot = chat(hub, &format!("{person}-house"), "house", Some(person));
            let id = said(hub, &bot, "hello");
            let ids = std::slice::from_ref(&id);
            invite_agent_sign_in(hub, &bot, &Lane::main(&bot.id), "fixture", "Fixture", ids).unwrap();
            id
        });
        // Meanwhile ann loses the agent and bo is revoked.
        rig.auth(&["member", "house", "ann", "--rm"]);
        // A revoke sets aside the rows this host holds; kith-auth still says yes, so this is what stops bo's message.
        let membership = crate::store::Membership {
            membership_id: "m1".into(),
            user_id: "u1".into(),
            person_id: "bo".into(),
            invite_id: "i1".into(),
            created_at: 0,
        };
        hub.store.add_membership(&membership).unwrap();
        hub.store.suspend_person("bo").unwrap();
        agent_signed_in(hub, "fixture").await.unwrap();
        let status = |id: &str| hub.store.entry(id).unwrap().data["status"].clone();
        assert_eq!(status(&held[0]), "queued");
        assert_eq!(status(&held[1]), "sent");
        assert_ne!(status(&held[2]), "queued");
        assert!(hub.store.pending_sign_ins("fixture").unwrap().is_empty());
        // A second sign-in finds nothing to send.
        let mut entry = hub.store.entry(&held[0]).unwrap();
        entry.data["status"] = "sent".into();
        hub.set_entry(&entry.id, &entry.data);
        agent_signed_in(hub, "fixture").await.unwrap();
        assert_eq!(status(&held[0]), "sent");
        hub.shutdown().await;
    }

    #[test]
    fn the_persons_line_promises_a_resend_only_for_a_held_message() {
        assert_eq!(
            waiting_line("Kai", "Claude Code", true),
            "Waiting for Kai to sign in to Claude Code. Your message goes out again after that."
        );
        assert_eq!(waiting_line("the owner", "Claude Code", false), "Waiting for the owner to sign in to Claude Code.");
    }

    #[cfg_attr(
        windows,
        ignore = "runs the Python fixtures/kernel_agents.py as the kernel (WI2); returns with retire-python P1-12"
    )]
    #[tokio::test]
    async fn signing_in_completes_the_card_and_sends_its_messages_again() {
        // This one runs turns, so the bot is a kith agent (stand-in kernel); its folder is `<dir>/bot`.
        let _one = loop {
            match crate::remote::account::ONE_AT_A_TIME.try_lock() {
                Ok(guard) => break guard,
                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
            }
        };
        *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap() =
            Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/kernel_agents.py"));
        let (hub, dir) = fixture();
        std::fs::create_dir_all(dir.join("bot")).unwrap();
        let mut cfg = hub.store.bot("bot").unwrap().unwrap().config;
        cfg.hq_agent =
            Some(crate::store::AgentName::new(format!("{}.bot", dir.file_name().unwrap().to_string_lossy())).unwrap());
        hub.store.save_bot(&cfg).unwrap();
        hub.send_cmd("bot", Cmd::Reconfigure(Box::new(cfg))).unwrap();
        let lane = Lane::main("bot");
        let user =
            |text: &str| hub.add_entry(&lane, EntryKind::User, 1, &json!({"text":text,"status":"sent"})).unwrap().id;
        let (first, second) = (user("alpha-7"), user("bravo-9"));
        let bot = hub.store.bot("bot").unwrap().unwrap().config;
        assert!(invite_agent_sign_in(&hub, &bot, &lane, "fixture", "Fixture", std::slice::from_ref(&first)).unwrap());
        assert!(
            !invite_agent_sign_in(&hub, &bot, &lane, "fixture", "Fixture", &[second.clone(), first.clone()]).unwrap()
        );
        let cards = hub.store.pending_sign_ins("fixture").unwrap();
        assert_eq!(cards.len(), 1, "a bot keeps one sign-in card");
        assert_eq!(cards[0].data["connectionRequest"]["entryIds"], json!([first, second]));
        agent_signed_in(&hub, "fixture").await.unwrap();
        assert_eq!(hub.store.entry(&cards[0].id).unwrap().data["connectionRequest"]["status"], "ready");
        let prompts = dir.join("bot/prompts.jsonl");
        let sent = tokio::time::timeout(std::time::Duration::from_secs(20), async {
            while !std::fs::read_to_string(&prompts).is_ok_and(|p| p.contains("alpha-7") && p.contains("bravo-9")) {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        });
        sent.await.expect("both messages go out again");
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
        *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    #[tokio::test]
    async fn cancellation_rejects_later_secret_submission() {
        let (hub, dir) = fixture();
        let r =
            old_secret_card(&hub, &json!({"connectorId":"fixture","field":"API_KEY","location":"env","reason":"Test"}));
        let id = &r["requestId"];
        finish(&hub, &json!({"entryId":id,"cancel":true})).await.unwrap();
        assert!(finish(&hub, &json!({"entryId":id,"value":"test-private-key"})).await.is_err());
        assert!(connectors(&hub.store).unwrap()[0].env.is_empty());
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn failed_verification_does_not_enable_connector_or_resume() {
        let (hub, dir) = fixture();
        let r =
            old_secret_card(&hub, &json!({"connectorId":"fixture","field":"API_KEY","location":"env","reason":"Test"}));
        let id = r["requestId"].as_str().unwrap();
        assert!(finish(&hub, &json!({"entryId":id,"value":"wrong"})).await.is_err());
        assert_eq!(hub.store.entry(id).unwrap().data["connectionRequest"]["status"], "pending");
        assert_eq!(hub.store.bot("bot").unwrap().unwrap().config.connectors.len(), 0);
        assert!(hub.store.entry(&format!("connection-ack-{id}")).is_none());
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}
