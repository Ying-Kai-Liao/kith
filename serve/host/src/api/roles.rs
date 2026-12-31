//! What an invited person (a device with a `person_id`) may do: deny by default. A method must be on
//! [`MEMBER_METHODS`] and, when it names a chat, the chat must be theirs and its agent still granted to them.
//! Everything an allowed method returns is shaped here too, so no handler has to know who is asking.
//! The owner's devices and Local never come through here (see `dispatch`).

use super::authority::Authority;
use super::devices::NotAllowed;
use crate::hub::Hub;
use crate::remote::account;
use crate::store::Store;
use anyhow::Result;
use serde_json::{Value, json};
use std::sync::Arc;

/// The whole of what an invited person can call, from the host RPC contract (serve/contract/host/contract.json, each
/// method with its reason). A new method is refused for them until the contract lists it for `member`;
/// `every_router_method_is_denied_to_members_unless_listed` walks the router to keep it that way.
///
/// `myAccounts`, `myAccountConnect`, `myAccountUse` and `myAccountDisconnect` break I1 on purpose (docs/plans/guest-own-
/// connectors.md section 7, P2): a guest signs in their own account and says which shared agent uses it. Each takes no
/// person or profile (the caller is always the person), and the core re-checks the share, the owner's switch and whose the
/// profile is in the write itself (`people.ownAccount*`, `api/my_accounts.rs`).
pub use kith_wire::rpc::MEMBER_METHODS;

/// The whole of what a bot guest can call (docs/kith-bot-guests.md 5.7), deny by default like [`MEMBER_METHODS`], and
/// what one that has not been allowed in yet may call: from the host RPC contract, as `bot` and `botPending`, each
/// method with its reason. `every_router_method_is_denied_to_bots_unless_listed` walks the router to keep it that way.
/// Not there, on purpose: `respondPermission` (a bot never answers the prompts of its own run: they go to its owner and
/// the Mac owner), `startChat`, `send`, `thread`, `history` (too wide for a client that can't be upgraded in lockstep;
/// `botAsk` and `botThread` are the narrow contract), files, projects, and everything the owner or a member has.
pub use kith_wire::rpc::{BOT_METHODS, BOT_PENDING_METHODS};

pub fn bot_may(method: &str) -> bool {
    BOT_METHODS.contains(&method)
}

/// All an unproven device of an invited person may call: showing the invite token (see `people::prove_invite`). From
/// the contract, as `unproven`.
pub use kith_wire::rpc::UNPROVEN_METHODS;

pub fn member_may(method: &str) -> bool {
    MEMBER_METHODS.contains(&method)
}

fn denied(why: &str) -> anyhow::Error {
    NotAllowed(why.to_owned()).into()
}

/// The chat or agent a call names, for the audit log.
pub fn target_of(b: &Value) -> Option<String> {
    ["botId", "entryId", "agent", "inviteId", "conversation"]
        .iter()
        .find_map(|k| b[*k].as_str().filter(|s| !s.is_empty()).map(str::to_owned))
}

/// Whether `person` may use `agent` right now, asked of kith-auth (the truth) on every call so that taking an agent
/// away cuts access at the next request. Fails closed.
pub async fn may_use(person: &str, agent: &str) -> bool {
    resolve(person, agent).await.is_some_and(|v| v["allowed"].as_bool() == Some(true))
}

/// [`may_use`], but `None` when kith-auth could not be asked (or named the owner): a caller that would drop work on a
/// no (a card's owed resume) tries again instead of dropping it on a hiccup.
pub async fn may_use_checked(person: &str, agent: &str) -> Option<bool> {
    resolve(person, agent).await.map(|v| v["allowed"].as_bool() == Some(true))
}

/// What kith-auth says `person` gets of `agent` (see `kith-auth resolve`); None when it can't be asked or the person
/// is the owner, who never comes through here.
pub(crate) async fn resolve(person: &str, agent: &str) -> Option<Value> {
    // `KITH_CORE_AUTHORITY=1` (M2-16): the core's `people.may` is the truth, asked within a bound; None when it can't be
    // asked in time, which every caller reads as "no" (or "try again" for `may_use_checked`). The owner is None too.
    if super::authority::guard_on_core() {
        use super::authority::Resolved;
        // The whole bundle, as kith-auth prints it on the file: a guest's launch reads `access` from it (`consumeAccess`).
        match super::authority::core_resolved(person, agent).await {
            Resolved::Bundle(v) if v["owner"].as_bool() != Some(true) => return Some(v),
            Resolved::Bundle(_) | Resolved::Unknown => return None,
            // The core refused the marked read: authority is back on auth.json (a rollback the host's cache has not
            // seen yet), so kith-auth answers below, from the file.
            Resolved::NotSwitched => {}
        }
    }
    let bin = account::bin().await?;
    let out = crate::channels::hq::output(&bin, &["resolve", agent, "--person", person]).await?;
    serde_json::from_slice::<Value>(&out.stdout).ok().filter(|v| v["owner"].as_bool() != Some(true))
}

/// The agents `person` holds, for the apps' "New chat": every agent set up on this computer that kith-auth lets them
/// use, with the role they have in it (`member` only for the member preset, else `guest`). Never one they don't hold.
pub async fn granted_agents(hub: &Hub, person: &str) -> Vec<Value> {
    let mut seen = std::collections::BTreeMap::new();
    for row in hub.store.bots().unwrap_or_default() {
        let live = row.is_hq_live();
        let c = row.config;
        if let (true, None, Some(agent)) = (live, &c.person, c.hq_agent) {
            seen.entry(agent).or_insert(c.name);
        }
    }
    let mut out = Vec::new();
    for (agent, name) in seen {
        let Some(v) = resolve(person, &agent).await.filter(|v| v["allowed"].as_bool() == Some(true)) else {
            continue;
        };
        let role = if v["preset"].as_str() == Some("member") { "member" } else { "guest" };
        out.push(json!({"agent": agent, "name": name, "role": role}));
    }
    out
}

/// The owner's name in kith-auth, for "Waiting for <owner>"; None when it has none (or can't be asked).
pub async fn owner_name(agent: &str) -> Option<String> {
    let bin = account::bin().await?;
    // A switched host has no auth.json to ask (kith-auth exits 3 on the tombstone): the owner's row in the core has the name.
    if super::authority::switched() {
        let rows = super::authority::run_auth(&bin, &["people", "--json"]).await.ok()?;
        let people: Vec<Value> = serde_json::from_str(&rows).ok()?;
        let owner = people.iter().find(|p| p["owner"] == true)?;
        return owner["name"].as_str().filter(|n| !n.is_empty()).map(str::to_owned);
    }
    // No person: kith-auth answers for the owner.
    let out = crate::channels::hq::output(&bin, &["resolve", agent]).await?;
    let v: Value = serde_json::from_slice(&out.stdout).ok()?;
    v["name"].as_str().filter(|n| !n.is_empty()).map(str::to_owned)
}

/// Whether an entry's `data` is a key or account card (cards/secret.rs): it names an agent, a service and an account,
/// and is the owner's alone. No other principal is told it exists.
pub fn secret_card(data: &Value) -> bool {
    matches!(data["card"].as_str(), Some("key" | "account"))
}

/// Whether the permission card `data` offered `option` to its chat.
pub fn offered(data: &Value, option: &str) -> bool {
    data["options"].as_array().is_some_and(|all| all.iter().any(|o| o["optionId"].as_str() == Some(option)))
}

/// Whether a tool runs code (or something the host can't see into): its card goes to the owner whoever asked. A
/// member's own run executes as the owner's macOS user, so they can't approve their own shell (F11). Shell tools of any
/// harness (ACP kind `execute`) and every `mcp__*` tool count; `BashOutput` and `KillShell` only act on a shell that is
/// already running, so a member may answer those.
pub fn runs_code(tool: &str, kind: &str) -> bool {
    if matches!(tool, "BashOutput" | "KillShell") {
        return false;
    }
    // No tool name (an ACP request without claudeCode's toolName: its title is display text and may be an MCP tool's
    // label): only a kind that clearly runs no code is the member's; an unknown kind goes to the owner too.
    if tool.is_empty() {
        return !matches!(kind, "read" | "edit" | "search" | "fetch" | "think");
    }
    kind == "execute" || tool == "Bash" || tool.starts_with("mcp__")
}

/// Whether every file a file tool names lies inside `roots` (real paths, links followed, `..` applied). A path that can't be
/// resolved, or a relative one, is outside, and so is a file tool that names none (Grep with no path searches the working
/// directory, which may be anywhere). A tool that isn't a file tool names no files and is inside.
pub fn within(roots: &[std::path::PathBuf], tool: &str, input: &Value) -> bool {
    let named = crate::cards::resource::named_paths(tool, input);
    if named.is_empty() {
        return !crate::cards::resource::is_file_tool(tool);
    }
    named.into_iter().all(|raw| inside(roots, raw))
}

/// `within` for an app chat's (ACP) tool call. One with no tool name that reads, edits or searches is judged by the files
/// its `locations` name, and with none it is outside.
pub fn acp_within(roots: &[std::path::PathBuf], name: &str, kind: &str, call: &Value) -> bool {
    if !name.is_empty() || !matches!(kind, "read" | "edit" | "search") {
        return within(roots, name, &call["rawInput"]);
    }
    let paths: Vec<&str> =
        call["locations"].as_array().into_iter().flatten().filter_map(|l| l["path"].as_str()).collect();
    !paths.is_empty() && paths.into_iter().all(|raw| inside(roots, raw))
}

fn inside(roots: &[std::path::PathBuf], raw: &str) -> bool {
    crate::cards::resource::resolve(raw).is_some_and(|real| roots.iter().any(|root| real.starts_with(root)))
}

/// What a run for someone but the owner holds grants to, as real paths: its person's memory and files folders for
/// `agent` and the agent's shared memory (F11 step 2a: the kernel's sandbox profile lets Bash and the file tools write in
/// the same folders). A file card for anything else is the owner's to answer, a member's own run included.
pub fn grant_roots(person: &str, agent: &str) -> Vec<std::path::PathBuf> {
    let home = crate::kernel::home_dir(&dirs::home_dir().unwrap_or_default());
    let agents = crate::kernel::var("AGENTS").map_or_else(|| home.join("agents"), std::path::PathBuf::from);
    let base = agents.join(agent);
    [base.join("memory/people").join(person), base.join("files/people").join(person), base.join("memory/shared")]
        .iter()
        .filter_map(|p| crate::cards::resource::resolve(&p.to_string_lossy()))
        .collect()
}

/// What `readFile` says for a message the caller may not know of.
pub const NOT_YOUR_CHAT: &str = "That chat isn't yours.";

/// The person's chat `bot`, when it is theirs and its agent is still granted to them.
pub async fn own_bot(hub: &Hub, person: &str, bot: &str) -> Result<()> {
    let row = hub
        .store
        .bot(bot)?
        .filter(|r| !r.deleted && r.config.person.as_deref() == Some(person))
        .ok_or_else(|| denied("That chat isn't yours."))?;
    let agent = row.config.hq_agent.as_deref().ok_or_else(|| denied("That chat isn't yours."))?;
    if !may_use(person, agent).await {
        return Err(denied("You no longer have access to that agent."));
    }
    Ok(())
}

/// The agent of `chat` when it is the chat of a bot guest that `person` owns.
fn owned_bot_chat_agent(hub: &Hub, person: &str, chat: &str) -> Option<String> {
    let row = hub.store.bot(chat).ok().flatten().filter(|r| !r.deleted)?;
    let bot = hub.store.bot_guest_of_person(row.config.person.as_deref()?)?;
    (bot.owner_person.as_deref() == Some(person)).then_some(())?;
    row.config.hq_agent.map(String::from)
}

/// The group room a member call names, for the methods a person may use in one (`history`, `thread`, `send`, `upload`,
/// `readUpload` and `catchUp`, their own `stop`, `unsend` and `markRead`, each scoped to what is theirs by `chat/room_post.rs`;
/// and `react` and `readFile` through their entry). Not `newSession`: it resets the room for everyone, so it is the owner's alone there. `None`
/// for every other call and every other chat. A file a person sends or opens in a room goes by the room rules too
/// (`chat/room_post.rs`), never `own_bot`'s.
pub fn room_named(hub: &Hub, method: &str, b: &Value) -> Option<String> {
    let id = match method {
        "history" | "thread" | "send" | "upload" | "readUpload" | "catchUp" | "stop" | "unsend" | "markRead" => {
            b["botId"].as_str()?.to_owned()
        }
        "react" | "readFile" => hub.store.entry(b["entryId"].as_str()?)?.bot_id,
        _ => return None,
    };
    crate::chat::room_post::is_room(&hub.store, &id).then_some(id)
}

/// Checks a call from `person` before it runs. May tighten the body (`b`).
pub async fn guard(hub: &Arc<Hub>, person: &str, proven: bool, method: &str, b: &Value) -> Result<()> {
    if !proven {
        return if UNPROVEN_METHODS.contains(&method) {
            Ok(())
        } else {
            Err(denied("This device hasn't shown its invite yet."))
        };
    }
    // A proven device shows its kept invite again on every connection; it is told it has, in the words the apps wait for.
    if method == "proveInvite" {
        return Err(denied("This device has already shown its invite."));
    }
    if !member_may(method) {
        return Err(denied("This isn't available to guests and members on this computer."));
    }
    // `from` is the owner's: a person's send, in a room or not, never carries it.
    if method == "send" && !b["from"].is_null() {
        return Err(denied("Only the owner can send from a room."));
    }
    if method == "newSession" && crate::chat::room_post::is_room(&hub.store, b["botId"].as_str().unwrap_or_default()) {
        return Err(denied("Only the owner can start a new session in a room."));
    }
    // Ahead of the room rules: a key or account card is the owner's wherever it is.
    if method == "readFile" {
        let id = b["entryId"].as_str().unwrap_or_default();
        if hub.store.entry(id).is_some_and(|e| secret_card(&e.data))
            || hub.store.card_by_entry(id).is_some_and(|c| c.tool == crate::cards::secret::TOOL)
        {
            return Err(denied(NOT_YOUR_CHAT));
        }
    }
    // A call on a group room is the room's rules, never `own_bot`'s (a room has no person): an open stay and every agent
    // of the room granted now. The handlers check again at the moment they read or write (chat/room_post.rs).
    if let Some(room) = room_named(hub, method, b) {
        return if crate::chat::room_people::room_member_may(&hub.store, person, &room).await {
            Ok(())
        } else {
            // A file is refused in the words of a message that isn't there.
            Err(denied(if method == "readFile" { NOT_YOUR_CHAT } else { "You aren't in that room." }))
        };
    }
    match method {
        // Checked by their own handlers, or about no chat at all.
        "hello"
        | "projects"
        | "linkCode"
        | "scheduleMessages"
        | "startChat"
        | "registerDevice"
        | "unregisterDevice"
        | "callAccept"
        | "callDecline"
        | "callGreet"
        | "createBotInvite"
        | "revokeBotInvite"
        | "revokeBot"
        | "myBots"
        | "setBotLimits"
        | "resolveCitation"
        | "myRooms"
        | "roomPhoto"
        | "leaveRoom"
        | "addRoomAgent"
        | "removeRoomAgent"
        | "proposeRoomInvite"
        | "memberFeed"
        | "agentCard"
        | "myUsage"
        | "memberWork"
        | "myAccounts"
        | "myAccountConnect"
        | "myAccountUse"
        | "myAccountDisconnect" => {}
        // A card or message names its chat only through the entry.
        "respondPermission" | "react" | "editHandoff" | "keepConversation" => {
            let id = b["entryId"].as_str().unwrap_or_default();
            let entry = hub.store.entry(id).ok_or_else(|| denied("That chat isn't yours."))?;
            // A key or account card is the owner's whatever else is true of it (it is never in a member's chat).
            if secret_card(&entry.data)
                || hub.store.card_by_entry(id).is_some_and(|c| c.tool == crate::cards::secret::TOOL)
            {
                return Err(denied(crate::cards::NOT_YOURS));
            }
            // Who answers is stored on the card when it opens (`access::approver`, the one rule for every producer);
            // kith-auth is asked again now, so a revoke applies (A7). What the card names isn't judged again.
            if method == "respondPermission" {
                let card = hub.store.card_by_entry(id).filter(|_| entry.kind == "permission");
                return match card {
                    Some(card) if crate::access::may_answer_in_room(hub, person, &card).await => Ok(()),
                    _ => Err(denied(crate::cards::NOT_YOURS)),
                };
            }
            own_bot(hub, person, &entry.bot_id).await?;
        }
        // A sent file: judged by its message's chat alone (a `botId` in the body says nothing). A message that does not
        // exist, one of another chat and a secret card answer in the same words, so none of them shows it is there.
        "readFile" => {
            let id = b["entryId"].as_str().unwrap_or_default();
            let entry = hub.store.entry(id).ok_or_else(|| denied(NOT_YOUR_CHAT))?;
            own_bot(hub, person, &entry.bot_id).await?;
            // Only what a finished reply lists. A page post's own page and picture are not listed there: they stay the
            // owner's (api/files.rs).
            let listed = entry.data["files"].as_array().into_iter().flatten().any(|f| f["id"] == b["fileId"]);
            if !(listed && entry.kind == crate::store::EntryKind::Agent.as_str() && entry.data["final"] == true) {
                return Err(denied("That file wasn't sent in this message."));
            }
        }
        // Reading the chat of a bot guest they own (docs/kith-bot-guests.md 6.1); every other method, writes included,
        // falls to `own_bot`, which refuses a chat that is not the person's own.
        "history" | "thread" | "kithInfo" | "threadProjects"
            if owned_bot_chat_agent(hub, person, b["botId"].as_str().unwrap_or_default()).is_some() => {}
        _ => own_bot(hub, person, b["botId"].as_str().unwrap_or_default()).await?,
    }
    if method == "setThreadProjects" {
        let shared = crate::agent::project_access::allowed(&hub.store, person).await;
        let ids = b["projects"].as_array().into_iter().flatten().filter_map(Value::as_str);
        if ids.into_iter().any(|id| !shared.iter().any(|s| s == id)) {
            return Err(denied("That project isn't shared with you."));
        }
    }
    if method == "send" {
        // A folder on this Mac is the owner's to pick; a project must be one shared with them.
        let text = |k: &str| b[k].as_str().map(str::trim).filter(|s| !s.is_empty());
        if text("folder").is_some() || b["clear"] == true {
            return Err(denied("Folders on this computer can't be picked from this account."));
        }
        if let Some(project) = text("project")
            && !crate::agent::project_access::allowed(&hub.store, person).await.iter().any(|x| x == project)
        {
            return Err(denied("That project isn't shared with you."));
        }
    }
    Ok(())
}

/// The `projects` answer cut to `allowed`, the projects the person may work in now (their shares and their groups'): an
/// id and a name each; the folders behind a project are this computer's.
pub fn shape_projects(mut v: Value, allowed: &[String]) -> Value {
    if let Some(list) = v["projects"].as_array_mut() {
        list.retain(|p| p["id"].as_str().is_some_and(|id| allowed.iter().any(|s| s == id)));
        for p in list.iter_mut() {
            *p = json!({"id": p["id"], "name": p["id"]});
        }
    }
    // The error text can name this computer's folders.
    if let Some(o) = v.as_object_mut() {
        o.remove("error");
    }
    v
}

/// What an allowed method returns to `person`.
pub fn shape(hub: &Hub, person: &str, method: &str, mut v: Value) -> Value {
    match method {
        "hello" => {
            // Names and keys the apps need to talk to this computer; none of its paths, addresses or screens.
            // `cloud` is only the public relay base URL, not an address of this Mac, and it is the one route a
            // guest's phone has to this computer: an app that reads a hello without it forgets the relay it joined by.
            let keep = [
                "hostId",
                "computerId",
                "signKey",
                "boxKey",
                "cloud",
                "name",
                "version",
                "protocol",
                "minProtocol",
                "os",
                "rev",
                "store",
            ];
            if let Some(o) = v.as_object_mut() {
                o.retain(|k, _| keep.contains(&k.as_str()));
                // The error text can name this computer's folders.
                if let Some(store) = o.get_mut("store").and_then(Value::as_object_mut) {
                    store.remove("error");
                }
            }
        }
        // The person's own shares only: the call that answers it ([`shape_projects`]) knows their groups' too.
        "projects" => {
            let shared = hub.store.person(person).map(|p| p.projects).unwrap_or_default();
            v = shape_projects(v, &shared);
        }
        // Where a chat works on this computer is not theirs to see.
        "history" | "thread" | "resolveCitation" => {
            if let Some(o) = v.as_object_mut() {
                o.remove("folder");
            }
            // `get_mut`: indexing would add `entries: null` to a `not_shared` answer.
            if let Some(list) = v.get_mut("entries").and_then(Value::as_array_mut) {
                list.retain(|e| !secret_card(&e["data"]));
                for e in list {
                    hide_foreign_summary(&hub.store, person, e);
                    mark_can_answer(&hub.store, Some(person), e);
                }
            }
        }
        "kithInfo" => {
            let info = if v["info"].is_object() {
                let pick = ["name", "description", "avatar"].map(|k| (k, v["info"][k].clone()));
                Value::Object(pick.into_iter().filter(|(_, x)| !x.is_null()).map(|(k, x)| (k.to_owned(), x)).collect())
            } else {
                Value::Null
            };
            v = json!({"info": info, "fetchedAt": v["fetchedAt"]});
        }
        // Their own outside bots, as they are told of them.
        "myBots" => {
            for bot in v.get_mut("bots").and_then(Value::as_array_mut).into_iter().flatten() {
                bot_owner_for_person(&hub.store, bot);
            }
        }
        "setBotLimits" => {
            if let Some(bot) = v.get_mut("bot") {
                bot_owner_for_person(&hub.store, bot);
            }
        }
        _ => {}
    }
    // One entry answered (`react`, `editHandoff`, a send) names people as one of the history does. Only that: its shape
    // is the method's own.
    if let Some(e) = v.get_mut("entry").filter(|e| e.is_object()) {
        person_words(&hub.store, person, e);
        mark_can_answer(&hub.store, Some(person), e);
    }
    v
}

/// The `ownerPerson` and `ownerName` of an outside bot for someone who is not the computer's owner: the person's key
/// and the name they have for everyone. Never dropped: an app reads a missing `ownerPerson` as "your bot".
fn bot_owner_for_person(store: &Store, bot: &mut Value) {
    if let Some(owner) = bot["ownerPerson"].as_str().map(str::to_owned) {
        bot["ownerName"] = crate::cards::person_copy::name(store, &owner).into();
        bot["ownerPerson"] = store.person_key(&[owner]).into();
    }
}

/// Whether the thread summary of `audience` may be seen by `person` (None: the owner, who sees all). Group rooms and
/// terminal threads are the owner's until members of a room can be resolved.
pub fn may_see_summary(person: Option<&str>, audience: &str) -> bool {
    person.is_none_or(|p| audience == "shared" || audience.strip_prefix("person:") == Some(p))
}

/// The entry `e` (as JSON) as `viewer`, not the owner, is told of people: a card's words for its person, a bot's owner
/// and a schedule's person by key (`cards::person_copy`).
fn person_words(store: &Store, viewer: &str, e: &mut Value) {
    if e["kind"] == "permission"
        && let Some(id) = e["id"].as_str().map(str::to_owned)
        && e["data"].is_object()
    {
        crate::cards::person_copy::shown(store, &id, viewer, &mut e["data"]);
    }
    // A room's lines are already a person's copy (`room_post::shown_entry`), keys and all.
    let room = e["botId"].as_str().is_some_and(|chat| crate::chat::room_post::is_room(store, chat));
    if !room && e["data"].is_object() {
        crate::cards::person_copy::bot_lines(store, &mut e["data"]);
        crate::cards::person_copy::schedule_card(store, &mut e["data"]);
    }
}

/// Drops the thread summary from the row of entry `e` (an entry as JSON) unless `person` may see it; the audience
/// itself is never sent to an invited person. It names people as they read them too ([`person_words`]).
pub(super) fn hide_foreign_summary(store: &Store, person: &str, e: &mut Value) {
    person_words(store, person, e);
    // Who prompted an entry is the owner's to see (`prompter`): every entry an invitee is shown comes through here.
    crate::prompter::strip(e);
    // Work items are the owner's: which one an entry belongs to is not shown to an invitee.
    if let Some(o) = e.as_object_mut() {
        o.remove("topicId");
    }
    // `get_mut`: indexing would give an entry with no thread a `"thread": null` of its own, which the live event of a
    // join or leave line does not carry.
    let Some(thread) = e.get_mut("data").and_then(|d| d.get_mut("thread")).and_then(Value::as_object_mut) else {
        return;
    };
    let audience = thread.remove("summaryAudience");
    if !audience.as_ref().and_then(Value::as_str).is_some_and(|a| may_see_summary(Some(person), a)) {
        thread.remove("summary");
    }
}

/// Whose chat a bot is: `Some(None)` is the owner's, `None` an unknown bot.
#[allow(clippy::option_option, reason = "an unknown bot and the owner's chat are different answers")]
fn bot_person(store: &Store, id: &str) -> Option<Option<String>> {
    store.bot(id).ok().flatten().map(|r| r.config.person)
}

/// One live or catch-up event, for the owner (`who` None) or for `person`: the owner never sees an invitee's chats,
/// an invitee sees only their own, and no invitee sees usage, screens or the cloud. A permission card says whether
/// they may answer it (`canAnswer`).
/// The streams build their [`super::authority::Selected`] once instead (events.rs); this one is for a single call.
#[cfg(test)]
pub fn event_for(store: &Store, who: Option<&str>, v: Value) -> Option<Value> {
    let ids: Vec<String> = who.map(str::to_owned).into_iter().collect();
    super::authority::Selected::from_env().event(store, who, &ids, v)
}

/// [`event_for`] with the answer to "is this person granted this agent" given (`authority::Authority`): the host's
/// people mirror, or the core's.
#[cfg(test)]
pub fn event_for_with(access: &dyn Authority, store: &Store, who: Option<&str>, v: Value) -> Option<Value> {
    let ids: Vec<String> = who.map(str::to_owned).into_iter().collect();
    event_for_held(access, store, who, &ids, v)
}

/// [`event_for_with`] for a person known under `ids` (every id the core lists for them, read once when the stream
/// began): a room's events find their stay under whichever of these it is.
pub fn event_for_held(
    access: &dyn Authority,
    store: &Store,
    who: Option<&str>,
    ids: &[String],
    v: Value,
) -> Option<Value> {
    let mut v = route(access, store, who, ids, v)?;
    if v["type"] == "entry" {
        mark_can_answer(store, who, &mut v["entry"]);
    }
    Some(v)
}

/// The card behind the permission entry `e` (an entry as JSON).
fn card_of(store: &Store, e: &Value) -> Option<crate::store::Card> {
    (e["kind"] == "permission").then(|| store.card_by_entry(e["id"].as_str()?)).flatten()
}

/// Sets `canAnswer` on the permission entry `e` for `who` (None: the owner, who answers every one), from who the card
/// names (`access::can_answer`): the apps show its buttons only when it is true. A card with no row (a limit card) is
/// the owner's. Who could answer it before is the owner's to see only.
pub fn mark_can_answer(store: &Store, who: Option<&str>, e: &mut Value) {
    if e["kind"] != "permission" || !e["data"].is_object() {
        return;
    }
    let can = who.is_none() || card_of(store, e).is_some_and(|c| crate::access::can_answer(who, &c));
    e["data"]["canAnswer"] = can.into();
    if who.is_some()
        && let Some(data) = e["data"].as_object_mut()
    {
        data.remove("formerApprovers");
        // The detail and the command name the owner's paths ("read /Users/kai/Music"); a person who can't answer sees
        // the title and the waiting line. Applied on the way out, so entries stored before this are covered too.
        if !can {
            for key in ["detail", "command", "diffs"] {
                data.remove(key);
            }
        }
    }
}

/// Whether `me` could answer the permission entry `e` before its approver changed (`cards::approver_changed`).
fn was_approver(e: &Value, me: &str) -> bool {
    e["kind"] == "permission" && e["data"]["formerApprovers"].as_array().is_some_and(|l| l.iter().any(|p| p == me))
}

/// Whether the permission entry `e` names `me` to answer it, now or before its approver changed: the one rule behind the
/// events a card sends its named person and the "Your turn" asks of `memberFeed` (`api/member_reads.rs`).
pub(super) fn names_to_answer(store: &Store, me: &str, e: &Value) -> bool {
    was_approver(e, me) || card_of(store, e).is_some_and(|c| c.answerable_by.as_deref() == Some(me))
}

/// The group room an event is about, when it is one's.
fn room_of_event(store: &Store, kind: &str, v: &Value) -> Option<String> {
    let id = match kind {
        "entry" => v["entry"]["botId"].as_str().or_else(|| v["entry"]["bot_id"].as_str()),
        "bot" => v["bot"]["id"].as_str(),
        "conversation" => v["chat"].as_str(),
        "call" => v["call"]["botId"].as_str(),
        _ => None,
    }?;
    crate::chat::room_post::is_room(store, id).then(|| id.to_owned())
}

/// What `me` is told of an event of the room: only the messages they are shown now (`room_post::shown_entry`). The
/// room's row, its conversation and its calls are the owner's: the person lists their rooms with `myRooms`.
fn room_visible(
    access: &dyn Authority,
    store: &Store,
    (me, ids): (&str, &[String]),
    room: &str,
    kind: &str,
    v: &Value,
) -> Option<Value> {
    if kind != "entry" {
        return None;
    }
    let seat = crate::chat::room_post::seat_now(access, store, me, ids, room)?;
    let entry = crate::chat::room_post::shown_entry(store, me, seat, &v["entry"])?;
    Some(json!({"type": "entry", "rev": v["rev"], "entry": entry}))
}

fn route(access: &dyn Authority, store: &Store, who: Option<&str>, ids: &[String], mut v: Value) -> Option<Value> {
    let kind = v["type"].as_str().unwrap_or_default().to_owned();
    // A key or account card goes to the owner's devices and nobody else's.
    if who.is_some() && kind == "entry" && secret_card(&v["entry"]["data"]) {
        return None;
    }
    // The owner's copy names each person as they are now.
    if who.is_none() && kind == "entry" {
        crate::chat::names::for_owner(store, &mut v["entry"]["data"]);
    }
    // A group room is shown by the room rules alone (chat/room_post.rs), before any rule about the card of a person's
    // own chat: the owner sees everything, a person only the messages from their stay on while they may be there.
    if let Some(room) = room_of_event(store, &kind, &v) {
        return match who {
            None => {
                if kind == "entry" {
                    crate::chat::room_post::mark_hidden_event(store, &room, &mut v["entry"]);
                }
                Some(v)
            }
            Some(me) => room_visible(access, store, (me, ids), &room, &kind, &v),
        };
    }
    // A card reaches the person it names to answer it, wherever it was raised, and still reaches one it named before
    // (who then can't answer it, so it leaves their Needs-you list).
    if let Some(me) = who
        && kind == "entry"
        && names_to_answer(store, me, &v["entry"])
    {
        let mut v = shape_bot(store, v);
        hide_foreign_summary(store, me, &mut v["entry"]);
        return Some(v);
    }
    let bot = match kind.as_str() {
        // A bot guest changed state: the owner of the computer and the bot's own owner hear of it.
        "botUpdated" => {
            return match who {
                None => Some(v),
                Some(me) => (v["bot"]["ownerPerson"].as_str() == Some(me)).then(|| {
                    bot_owner_for_person(store, &mut v["bot"]);
                    v
                }),
            };
        }
        "bot" => v["bot"]["id"].as_str().map(str::to_owned),
        "entry" => v["entry"]["botId"].as_str().or_else(|| v["entry"]["bot_id"].as_str()).map(str::to_owned),
        // With `persons` (their agents changed, `people::resync_persons`): for those people alone, and the ids are
        // never sent. Without, a plain "read again" for anyone.
        "resync" => {
            let Some(persons) = v.as_object_mut().and_then(|o| o.remove("persons")) else {
                return Some(v);
            };
            let me = who?;
            let named =
                persons.as_array()?.iter().filter_map(Value::as_str).any(|p| p == me || ids.iter().any(|i| i == p));
            return named.then_some(v);
        }
        // A room turn waiting on an outside bot is for that bot alone.
        "turn" => return None,
        // Where a room's conversation stands: seen by whoever sees that room's entries, and never by a bot.
        "conversation" => v["chat"].as_str().map(str::to_owned),
        // A call goes to whoever the chat belongs to, never to the owner for an invitee's chat.
        "call" => v["call"]["botId"].as_str().map(str::to_owned),
        _ => return who.is_none().then_some(v),
    };
    let owner = bot.as_deref().and_then(|b| bot_person(store, b));
    match (who, owner) {
        // The owner answers the permission prompts of an invitee's runs (a guest's always, a member's when they like);
        // nothing else of the chat reaches them.
        // A bot guest's conversation is the owner's to see whole (6.2); only an invitee's chat is held back.
        (None, Some(Some(p))) => (store.bot_guest_of_person(&p).is_some()
            || (kind == "entry" && v["entry"]["kind"] == "permission"))
            .then_some(v),
        (None, _) => Some(v),
        (Some(me), Some(Some(p))) if p == me => {
            let agent = store.bot(bot.as_deref()?).ok().flatten()?.config.hq_agent;
            if !agent.is_some_and(|a| access.granted(me, &a)) {
                return None;
            }
            let mut v = shape_bot(store, v);
            if kind == "entry" {
                hide_foreign_summary(store, me, &mut v["entry"]);
            }
            Some(v)
        }
        // The chat of a bot guest of theirs, read-only for them; its prompts they answer when they are a member of the
        // agent (checked in `guard`). Nothing of other people's bots.
        (Some(me), Some(Some(p))) => {
            let guest = store.bot_guest_of_person(&p)?;
            (guest.owner_person.as_deref() == Some(me)).then_some(())?;
            let mut v = shape_bot(store, v);
            if kind == "entry" {
                hide_foreign_summary(store, me, &mut v["entry"]);
            }
            Some(v)
        }
        (Some(_), _) => None,
    }
}

/// One live or catch-up event for the bot guest `bot_id`: the entries of its own conversations and of the rooms it is a
/// member of right now, shaped to what a bot may know (see [`bot_entry`]), and the turns a room waits on it for.
/// Nothing else reaches it, not even other bots' status. Membership and the bot's state are judged on every event, so
/// taking it out of a room, `botLeave` or a revoke stops them at once.
pub fn event_for_bot(store: &Store, bot_id: &str, v: Value) -> Option<Value> {
    match v["type"].as_str()? {
        // One that names people is about their agents, never a bot's (`route`).
        "resync" => v.get("persons").is_none().then_some(v),
        "turn" => {
            let room = v["room"].as_str()?;
            (v["botId"] == bot_id && crate::chat::group::is_room_member(store, room, bot_id)).then_some(v)
        }
        // A room secret handed to this bot (cards/room_secret.rs): its recipient alone, while a member, and only for a
        // row that is still its own to fetch. Names and times; never a value. Everyone else's event of this type is
        // dropped here, and a person's is dropped by `route` (the owner alone hears it).
        "roomSecret" => {
            let (room, id) = (v["room"].as_str()?, v["id"].as_str()?);
            let row = store.room_secret(id)?;
            let mine = v["to"] == bot_id
                && row.recipient_kind == "bot"
                && row.recipient == bot_id
                && row.room == room
                && row.state == "pending"
                && row.expires_at > crate::store::now_ms()
                && row.notice_seq.is_some_and(|n| n > store.room_bot_floor(room, bot_id));
            (mine && crate::chat::group::is_room_member(store, room, bot_id)).then(|| {
                json!({"type": "roomSecret", "room": room, "id": id, "from": v["from"], "label": v["label"], "expiresAt": v["expiresAt"]})
            })
        }
        "entry" => {
            let e = &v["entry"];
            let chat = e["botId"].as_str()?;
            let own = e["threadId"]
                .as_str()
                .and_then(|root| store.bot_conversation_of_thread(chat, root))
                .filter(|c| c.bot_id == bot_id);
            let Some(conv) = own else { return room_event(store, bot_id, &v) };
            let bot = store.bot_guest(bot_id).filter(|b| b.state == crate::store::BotState::Active)?;
            let shaped = bot_entry(e, &conv.conversation_id, &bot_waits_on(store, &bot))?;
            Some(json!({"type": "entry", "rev": v["rev"], "conversation": conv.conversation_id, "entry": shaped}))
        }
        _ => None,
    }
}

/// An entry of a room `bot_id` is a member of, as that bot sees it: with the room, the lane's newest conversation and
/// its epoch (what a post names), and who spoke. None when it is no member (any more).
fn room_event(store: &Store, bot_id: &str, v: &Value) -> Option<Value> {
    let e = &v["entry"];
    let chat = e["botId"].as_str()?;
    if !crate::chat::group::is_room_member(store, chat, bot_id) {
        return None;
    }
    let bot = store.bot_guest(bot_id)?;
    let shaped = room_entry(store, bot_id, e, &bot_waits_on(store, &bot))?;
    Some(json!({
        "type": "entry", "rev": v["rev"], "conversation": shaped["conversation"], "room": chat, "entry": shaped,
    }))
}

/// [`bot_entry`] for a line of a room: it also says which room, the epoch of the lane's newest conversation and who
/// spoke. The caller has checked the bot belongs to the room. Nothing inserted at or before the bot's join point is
/// shown, whatever has been done to it since ("from now on").
pub fn room_entry(store: &Store, bot_id: &str, e: &Value, waits_on: &str) -> Option<Value> {
    let chat = e["botId"].as_str()?;
    if e["seq"].as_i64()? <= store.room_bot_floor(chat, bot_id) {
        return None;
    }
    let lane = crate::store::Lane { chat: chat.to_owned(), thread: e["threadId"].as_str().map(str::to_owned) };
    let conv = store.newest_conversation(&lane);
    let mut shaped = bot_entry(e, conv.as_ref().map_or("", |c| c.id.as_str()), waits_on)?;
    shaped["room"] = chat.into();
    // An outside bot is another in the room: a person's line carries the name the room has for them.
    if let Some(person) = e["data"]["sender"]["person"].as_str()
        && shaped["sender"].is_object()
    {
        let stored = e["data"]["sender"]["name"].as_str().unwrap_or_default();
        let stored = crate::chat::names::Stored::on(&e["data"], stored);
        shaped["sender"]["name"] =
            crate::chat::names::shown_name(store, &[person.to_owned()], stored, crate::chat::names::View::Room).into();
    }
    if let Some(c) = &conv {
        shaped["epoch"] = c.epoch.into();
    }
    if let Some(author) = e["data"]["author"].as_str().filter(|_| e["kind"] == "agent") {
        let name = store.bot(author).ok().flatten().map(|r| r.config.name);
        shaped["author"] = name.unwrap_or_else(|| author.to_owned()).into();
    }
    Some(shaped)
}

/// Who a bot's turn waits on when it asks for a tool: its owner (the owner of the computer for their own bots).
fn bot_waits_on(store: &Store, bot: &crate::store::BotGuest) -> String {
    let owner = bot.owner_person.as_deref().filter(|p| store.person(p).is_some());
    owner.map_or_else(|| "the owner".to_owned(), |p| crate::cards::person_copy::name(store, p))
}

/// A transcript entry as a bot guest sees it (docs/kith-bot-guests.md 5.8): the user's and the agent's words, an error
/// notice, and a bare "waiting" for a permission card (never its tool or arguments). Thoughts, tool calls, plans,
/// attachments and every other notice are dropped. `e` is an [`crate::store::Entry`] as JSON.
pub fn bot_entry(e: &Value, conversation: &str, waits_on: &str) -> Option<Value> {
    use kith_wire::rpc::BotEntryKind as Kind;
    let data = &e["data"];
    if secret_card(data) {
        return None;
    }
    let text = |k: &str| data[k].as_str().unwrap_or_default().to_owned();
    let mut out = json!({
        "id": e["id"], "seq": e["rev"], "turn": e["turn"], "at": e["createdAt"], "conversation": conversation,
    });
    match e["kind"].as_str()? {
        "user" => {
            out["kind"] = Kind::User.as_str().into();
            out["text"] = text("text").into();
            if data["sender"].is_object() {
                let s = &data["sender"];
                out["sender"] = json!({"botId": s["botId"], "name": s["name"], "speaker": s["speaker"]});
            }
        }
        "agent" => {
            out["kind"] = Kind::Agent.as_str().into();
            out["text"] = text("text").into();
            out["final"] = (data["final"] == true).into();
        }
        "notice" if data["style"] == "error" => {
            out["kind"] = Kind::Notice.as_str().into();
            out["text"] = text("text").into();
            // The client ends the turn on a notice marked as an error.
            out["error"] = true.into();
        }
        "permission" if data["status"] == "pending" => {
            out["kind"] = Kind::Waiting.as_str().into();
            out["text"] = format!("Waiting for {waits_on} to approve a step").into();
        }
        _ => return None,
    }
    Some(out)
}

/// A bot as an invitee sees it: the agent's folder on this computer is not theirs to see, and whose chat it is (and
/// whose outside bot) is told by the person's key and account name, never an id or the owner's name for them.
pub fn shape_bot(store: &Store, mut v: Value) -> Value {
    if let Some(b) = v["bot"].as_object_mut() {
        b.remove("cwd");
        b.remove("command");
        b.remove("folder");
        if let Some(person) = b.get("person").and_then(Value::as_str).map(str::to_owned) {
            b.insert("person".into(), store.person_key(&[person]).into());
        }
        if let Some(guest) = b.get_mut("botGuest") {
            bot_owner_for_person(store, guest);
        }
    }
    v
}

/// The first event of a stream, trimmed for an invitee.
pub fn hello_for(v: &Value) -> Value {
    json!({"type": "hello", "hostId": v["hostId"], "computerId": v["computerId"], "rev": v["rev"]})
}
