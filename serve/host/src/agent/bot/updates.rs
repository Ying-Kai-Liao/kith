//! Agent → client: `session/update`s, permission requests and streamed text mapped onto entries.

use super::box_notice::{self, pick_by_kind};
use super::{Actor, NoticeStyle, Seg, SegKind};
use crate::access::{self, Ask, Request};
use crate::agent::acp::{self, Incoming};
use crate::cards::autoallow;
use crate::chat::names::{self, View};
use crate::chat::tasks::TaskState;
use crate::hub::BotStatus;
use crate::remote::push::{self, AlertKind};
use crate::store::{CardState, EntryKind, NewCard, Opened};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// The tool name the engine puts on a permission request (`_meta.claudeCode.toolName`), when it gave one.
fn engine_tool_name(tool: &Value) -> Option<&str> {
    tool["_meta"]["claudeCode"]["toolName"].as_str().filter(|n| !n.is_empty())
}

/// The asks a box connection may still put on a card: an edit, which stays inside the agent's folders or is the owner's
/// to judge. Every other kind (a command, codex's extra-permissions ask, one this list doesn't know) is an escape.
const BOX_CARD_KINDS: [&str; 1] = ["edit"];

enum Gate {
    /// The ordinary path: a card.
    Card,
    /// Answered allow-once, no card.
    Allow,
    /// Answered reject, no card: a box connection's ask wanted out of the sandbox, or isn't known to stay in it.
    Escape,
}

/// `kind` is the call's kind (the ask's, else the one its tool row has), `server` the MCP server codex-acp named for it,
/// `own` the servers of Kith's that the host itself put on this connection (a same-named one of the agent's was dropped).
fn gate(boxed: bool, params: &Value, kind: Option<&str>, server: Option<&str>, own: &[&str]) -> Gate {
    let mcp = params["_meta"]["is_mcp_tool_approval"].as_bool() == Some(true);
    if mcp && server.is_some_and(|s| own.contains(&s)) {
        return Gate::Allow;
    }
    let raw = &params["toolCall"]["rawInput"];
    let command = kind == Some("execute")
        || params["toolCall"]["name"] == "request_permissions"
        || !raw["additionalPermissions"].is_null();
    let card_kind = kind.is_some_and(|k| BOX_CARD_KINDS.contains(&k));
    if boxed && !mcp && (command || !card_kind) { Gate::Escape } else { Gate::Card }
}

/// What an invited person may pick on a card: allow or reject this once. Everything else the adapter offers changes
/// more than the one call: "don't ask again" writes a rule into the agent's shared folder, and the exit-plan options
/// switch the session to bypass, auto or accept-edits.
fn once_only(options: Vec<Value>) -> Vec<Value> {
    options.into_iter().filter(|o| matches!(o["kind"].as_str(), Some("allow_once" | "reject_once"))).collect()
}

/// The owner's replacement for Claude's own "don't ask again" (its optionId `allow-always`): that one makes Claude
/// Code write an exact-command rule into the agent's shared folder, which never matches again.
const DERIVED_ALWAYS: &str = "kith-derived-always";

/// An owner card's Claude-native always option: a rule-saving `allow_always`, not an exit-plan mode switch.
fn native_always(o: &Value) -> bool {
    o["kind"] == "allow_always" && !o["optionId"].as_str().is_some_and(|id| id.starts_with("exit-plan"))
}

/// Swaps Claude's `allow-always` for ours when the card has something to remember. `derived` None drops the option;
/// a card where Claude offered no `allow_once` (the pick could not be answered) is left as it is.
fn derived_always(options: Vec<Value>, derived: Option<&autoallow::Derived>) -> Vec<Value> {
    if !options.iter().any(native_always) || !options.iter().any(|o| o["kind"] == "allow_once") {
        return options;
    }
    let mut out = Vec::with_capacity(options.len());
    // Claude can offer several native always options (one per settings scope); they all mean the same one rule here.
    let mut placed = false;
    for o in options {
        if !native_always(&o) {
            out.push(o);
        } else if let Some(d) = derived.filter(|_| !std::mem::replace(&mut placed, true)) {
            let rule: String = d.rule.chars().filter(|c| !c.is_control()).take(120).collect();
            out.push(
                json!({"optionId": DERIVED_ALWAYS, "name": format!("Always allow: {rule}"), "kind": "allow_always"}),
            );
        }
    }
    out
}

/// What Claude hears for a pick: our always option is a yes to this one request (Claude writes no rule), the rest go
/// through unchanged.
fn adapter_pick<'a>(offered: &'a Value, chosen: &'a str) -> Option<&'a str> {
    if chosen != DERIVED_ALWAYS {
        return Some(chosen);
    }
    offered.as_array()?.iter().find(|o| o["kind"] == "allow_once")?["optionId"].as_str()
}

impl Actor {
    pub(super) async fn on_incoming(&mut self, inc: Option<Incoming>) {
        match inc {
            None | Some(Incoming::Closed { .. }) => {
                let tail = match inc {
                    Some(Incoming::Closed { stderr_tail }) => stderr_tail,
                    _ => String::new(),
                };
                self.conn = None;
                // Nothing more comes from a process that is gone.
                self.end_off_turn();
                // The in-flight prompt request resolves with an error; finish_turn reports it with this output.
                self.exit_tail = Some(tail);
                // Questions this process still had open can't be answered through it any more: their cards park, and
                // an answer later is recorded (it used to be dropped, leaving the card pending for good).
                self.perms.clear();
                self.parked_prompts.clear();
                crate::cards::bot_exited(&self.hub, &self.cfg.id);
            }
            Some(Incoming::Notification { method, params }) => {
                // Any session's, turn or not: the agent changed an option itself, which is not turn output.
                if method == "session/update" && params["update"]["sessionUpdate"] == "config_option_update" {
                    // Ignored on purpose: nothing here tracks agent-set options any more.
                } else if method == "session/update" && params["sessionId"].as_str() == self.turn_session.as_deref() {
                    if self.turn.is_none() && super::offturn::wakes(self, &params["update"]) {
                        // The agent woke itself (a background task finished): its work goes where the last turn was.
                        if let Err(error) = self.adopt_off_turn().await {
                            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "dropped an update from a woken agent");
                        }
                    }
                    if self.turn.is_some() {
                        if self.off_turn.is_some() {
                            self.off_turn = Some(Instant::now());
                        }
                        self.on_update(&params["update"]);
                    }
                }
            }
            Some(Incoming::Request { id, method, params }) => {
                let Some(conn) = &self.conn else { return };
                let acp = conn.acp.clone();
                // Out of a turn too: a question nobody is waiting on is a card, not an error.
                if method == "session/request_permission" {
                    self.on_permission(id, params).await;
                } else {
                    let _ = acp.respond_error(id, -32601, &format!("{method} is not supported by Kith")).await;
                }
            }
        }
    }

    pub(super) fn on_update(&mut self, u: &Value) {
        let turn = self.turn.unwrap_or(0);
        // A tool call that started or failed may have changed something, as one that completed did: the attempt is not
        // repeated on another account (a call's status says how far it got, and a refusal leaves no call at all).
        if matches!(u["sessionUpdate"].as_str(), Some("tool_call" | "tool_call_update")) {
            self.attempt_effects = true;
        }
        if super::sendrec::is_sign(u) {
            self.rec_sign();
        }
        // Reply cards watch for secrets only when the owner turned them on; the lookup costs a kernel call otherwise.
        if !self.secrets_turn
            && matches!(u["sessionUpdate"].as_str(), Some("tool_call" | "tool_call_update"))
            && !u["rawInput"].is_null()
            && crate::rich_card::jev::enabled(&self.hub.store)
        {
            let name = crate::cards::edge::acp_tool(u, u["title"].as_str().unwrap_or_default());
            self.secrets_turn = matches!(
                crate::cards::resource::classify(name, &u["rawInput"], &crate::cards::resource::roots()),
                crate::cards::resource::Classified::Never
            );
        }
        match u["sessionUpdate"].as_str().unwrap_or_default() {
            "agent_message_chunk" => {
                let t = acp::content_text(&u["content"]);
                self.append(SegKind::Text, &t);
                self.set_activity("Writing a reply…");
            }
            "agent_thought_chunk" => {
                let t = acp::content_text(&u["content"]);
                self.append(SegKind::Thought, &t);
                self.set_activity("Thinking…");
            }
            "tool_call" => {
                self.close_seg();
                let tool_id = u["toolCallId"].as_str().unwrap_or_default().to_owned();
                let mut data = json!({
                    "toolCallId": tool_id,
                    "title": u["title"].as_str().unwrap_or("Tool"),
                    "toolKind": u["kind"].as_str().unwrap_or("other"),
                    "status": u["status"].as_str().unwrap_or("pending"),
                    "output": "",
                    "diffs": [],
                    "locations": u["locations"].clone(),
                });
                merge_tool_content(&mut data, &u["content"]);
                let title = data["title"].as_str().unwrap_or("Tool").to_owned();
                // A call a This session grant let through says so on its row (the owner's own chat only).
                let grant = match (&self.cfg.hq_agent, &self.cfg.person) {
                    (Some(agent), None) => {
                        let conversation =
                            format!("acp:{}:{}", self.lane.chat, self.lane.thread.as_deref().unwrap_or_default());
                        crate::cards::session::tag_tool(&self.hub, agent, &conversation, &u["rawInput"], &mut data)
                    }
                    _ => None,
                };
                if let Some(e) = self.add(EntryKind::Tool, turn, data) {
                    if let Some(g) = grant {
                        crate::cards::session::tagged(&self.hub, &g, &e.id);
                    }
                    self.tools.insert(tool_id.clone(), e.id);
                }
                if let Some(server) = u["rawInput"]["server"].as_str() {
                    self.note_mcp_call(&tool_id, server);
                }
                self.set_activity(super::activity(&title));
            }
            "tool_call_update" => {
                let tool_id = u["toolCallId"].as_str().unwrap_or_default();
                if let Some(server) = u["rawInput"]["server"].as_str() {
                    self.note_mcp_call(tool_id, server);
                }
                let Some(entry_id) = self.tools.get(tool_id).cloned() else { return };
                let Some(mut e) = self.hub.store.entry(&entry_id) else { return };
                for (k, key) in [("title", "title"), ("kind", "toolKind"), ("status", "status")] {
                    if let Some(v) = u[k].as_str() {
                        e.data[key] = v.into();
                    }
                }
                if !u["locations"].is_null() {
                    e.data["locations"] = u["locations"].clone();
                }
                merge_tool_content(&mut e.data, &u["content"]);
                let status = e.data["status"].as_str().unwrap_or_default().to_owned();
                let title = e.data["title"].as_str().unwrap_or_default().to_owned();
                self.hub.set_entry(&entry_id, &e.data);
                if status == "in_progress" {
                    self.set_activity(super::activity(&title));
                }
            }
            "compaction_update" => {
                if let Some(conn) = self.conn.as_mut() {
                    conn.reports_compaction = true;
                }
                // Claude's adapter carries the summary on one of its completed updates.
                if u["status"] == "completed" {
                    self.compacted();
                }
            }
            "usage_update" => {
                let info = &u["_meta"]["_claude/rateLimit"];
                if let Some(rejected) = acp::rejected_limit(info) {
                    // Which turn ended on it is for `failover`; the reset time is what it needs to mark the entry.
                    self.limit_seen = Some(rejected);
                }
                if info.is_object() {
                    crate::usage::ingest_claude_rate_limit(&self.hub, info, self.answering_account());
                }
                if let Some(used) = u["used"].as_u64() {
                    self.track_usage(used, u["size"].as_u64().unwrap_or(0));
                }
            }
            "plan" => {
                let data = json!({"entries": u["entries"].clone(), "author": self.cfg.id});
                match &self.plan_entry {
                    Some(id) => {
                        self.hub.set_entry(id, &data);
                    }
                    None => {
                        if let Some(e) = self.add(EntryKind::Plan, turn, data) {
                            self.plan_entry = Some(e.id);
                        }
                    }
                }
                self.draw_plan_card(&u["entries"], false);
            }
            _ => {}
        }
    }

    /// The turn's Plan card: one notice, posted at the first plan update and rewritten (same entry, new rev) on each
    /// after, so an app shows the latest state and a reconnect gets no duplicates. Channels hear nothing of it: they
    /// carry the agent's replies, so a step change never becomes a message.
    fn draw_plan_card(&mut self, steps: &Value, ended: bool) {
        let Some(plan) = self.plan_entry.clone() else { return };
        let Some(mut data) = crate::rich_card::plan::card(steps, &plan, ended) else { return };
        if let Some(id) = &self.plan_card {
            data["author"] = self.cfg.id.clone().into();
            self.hub.set_entry(id, &data);
        } else {
            let turn = self.turn.unwrap_or(0);
            if let Some(e) = self.add(EntryKind::Notice, turn, data) {
                self.plan_card = Some(e.id);
            }
        }
    }

    /// The turn is over (done, stopped, failed or failing over): the card keeps its last state with nothing spinning.
    pub(super) fn end_plan_card(&mut self) {
        let Some(plan) = self.plan_entry.as_ref().and_then(|id| self.hub.store.entry(id)) else { return };
        if self.plan_card.is_some() {
            self.draw_plan_card(&plan.data["entries"], true);
        }
    }

    /// What an agent's permission ask gets before any card (an owner run; a person's ask always takes the card path):
    /// - In a Codex box (a reader's or step agent's codex, held to its folders with its key files unreadable), a command
    ///   ask is an escape. The profile's mode runs commands that stay inside without asking, so a command that asks
    ///   (codex-acp's `execute` kind, or its "Additional sandbox permissions" ask) wants to leave the sandbox, and a yes
    ///   would run it where it can read the key files. It is answered with the reject option, makes no card, and the chat
    ///   hears what was refused, each different refusal once per turn (`box_notice`). codex-acp's ask doesn't say how far a
    ///   command goes outside, so every command ask on a box connection is refused, and so is any other ask but an edit
    ///   (`BOX_CARD_KINDS`): an ask the box doesn't recognise is refused, not carded. Edits and MCP calls keep their card.
    /// - A tool of Kith's own servers that the host put on this connection, which it already scoped, is allowed once with
    ///   no card, box or not: `kith-files` (the host's, `Launch::with_files_server` replaces any of the agent's by
    ///   that name; a room person's has `send_file` alone) and `kithpermit` only when the lane has the host's (`conn_permit`; `with_permit_entry` drops any
    ///   other by that name). codex-acp marks such an ask `_meta.is_mcp_tool_approval` and the call's `rawInput.server`
    ///   names the server; a granted connector's server is none of these, so it keeps its card.
    fn pre_card(&self, params: &Value) -> Gate {
        if self.cfg.person.is_some() {
            return Gate::Card;
        }
        let tool = &params["toolCall"];
        let id = tool["toolCallId"].as_str().unwrap_or_default();
        let server = tool["rawInput"]["server"].as_str().or_else(|| self.mcp_calls.get(id).map(String::as_str));
        let kind = self.ask_kind(tool);
        let permit = [crate::agent::hq::FILES_SERVER, crate::agent::hq::PERMIT_SERVER];
        let own = if self.conn_permit.is_some() { &permit[..] } else { &permit[..1] };
        gate(self.conn_box, params, kind.as_deref(), server, own)
    }

    /// The kind of the call an ask is about: the ask's own, else the one its tool row has.
    fn ask_kind(&self, tool: &Value) -> Option<String> {
        tool["kind"].as_str().map(str::to_owned).or_else(|| {
            let id = tool["toolCallId"].as_str().unwrap_or_default();
            let entry = self.hub.store.entry(self.tools.get(id)?)?;
            entry.data["toolKind"].as_str().map(str::to_owned)
        })
    }

    /// Tells the chat what a box refused.
    fn say_box_refusal(&mut self, params: &Value) {
        let tool = &params["toolCall"];
        let server = tool["toolCallId"].as_str().and_then(|id| self.mcp_calls.get(id)).map(String::as_str);
        let text = box_notice::notice(params, self.ask_kind(tool).as_deref(), server, self.turn.is_some());
        let latest = if self.turn.is_some() { 0 } else { self.hub.store.max_turn(&self.home.chat) };
        if self.box_noted.first((self.turn, latest), &text) {
            self.notice(&text, NoticeStyle::Info);
        }
    }

    fn note_mcp_call(&mut self, tool_id: &str, server: &str) {
        if self.mcp_calls.len() >= 512 {
            self.mcp_calls.clear();
        }
        self.mcp_calls.insert(tool_id.to_owned(), server.to_owned());
    }

    /// Answers an ask with its first option of `kind` (or cancelled when it offers none), without a card.
    async fn answer_by_kind(&self, rpc_id: Value, params: &Value, kind: &str) {
        let outcome = match pick_by_kind(params, kind) {
            Some(o) => json!({"outcome": {"outcome": "selected", "optionId": o["optionId"]}}),
            None => json!({"outcome": {"outcome": "cancelled"}}),
        };
        if let Some(conn) = &self.conn {
            let _ = conn.acp.respond(rpc_id, outcome).await;
        }
    }

    pub(super) async fn on_permission(&mut self, rpc_id: Value, params: Value) {
        // The engine asking is a sign it has the prompt.
        self.rec_sign();
        match self.pre_card(&params) {
            Gate::Card => {}
            Gate::Allow => return self.answer_by_kind(rpc_id, &params, "allow_once").await,
            Gate::Escape => {
                self.say_box_refusal(&params);
                return self.answer_by_kind(rpc_id, &params, "reject_once").await;
            }
        }
        let mut options = params["options"].as_array().cloned().unwrap_or_default();
        if self.cfg.person.is_some() {
            options = once_only(options);
        }
        let tool = &params["toolCall"];
        let title = tool["title"]
            .as_str()
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                let eid = self.tools.get(tool["toolCallId"].as_str()?)?;
                self.hub.store.entry(eid)?.data["title"].as_str().map(str::to_owned)
            })
            .unwrap_or_else(|| "Use a tool".into());
        // An invitee's run asks its approver (`access::approver`). The card says whose run it is, since the approver
        // sees it outside the invitee's chat.
        let whose = match (self.cfg.person.clone(), self.cfg.hq_agent.clone()) {
            (Some(person), Some(agent)) => Some((person, agent)),
            _ => None,
        };
        let mut in_grants = false;
        let mut answerable_by = None;
        if let Some((person, agent)) = &whose {
            let name = engine_tool_name(tool).unwrap_or_default();
            let kind = tool["kind"].as_str().unwrap_or("other");
            let ask = Request {
                person,
                agent,
                owner_run: false,
                ask: Ask::Tool { in_grants: access::acp_in_grants(person, agent, name, kind, tool) },
            };
            in_grants = ask.in_grants();
            answerable_by = access::approver(&self.hub.store, &ask).await;
        }
        let raw = &tool["rawInput"];
        let tool_name = crate::cards::edge::acp_tool(tool, &title).to_owned();
        // A question the agent asks in a turn a person started is that person's to answer (and the owner may too): only the
        // tool named exactly AskUserQuestion, and only when they hold the agent here. Everything else stays the owner's.
        let mut asked_of = None;
        if engine_tool_name(tool) == Some("AskUserQuestion")
            && let Some((_, agent)) = &whose
            && let Some(author) = self.active_group.as_ref().map(|g| g.author.clone()).filter(|a| a != "owner")
            && self.is_room_actor()
            && crate::chat::room_access::standing(&author, agent, &self.lane.chat)
                .await
                .is_some_and(crate::chat::room_access::Standing::may_run)
        {
            answerable_by = Some(author.clone());
            asked_of = Some(author);
        }
        // A host or a helper the owner is asked about can be kept: "Always for <person>", or the job that holds it.
        let mut kept = None;
        let mut their_copy = None;
        if let (Some((person, agent)), None) = (&whose, &answerable_by)
            && !self.is_room_actor()
        {
            let who = names::name_of(&self.hub.store, person, View::Owner);
            let theirs = crate::cards::person_copy::name(&self.hub.store, person);
            let names = [who.as_str(), theirs.as_str()];
            if let Some((ours, theirs)) =
                crate::cards::edge::for_acp(person, names, agent, &tool_name, raw, &mut options).await
            {
                kept = Some(ours);
                their_copy = Some(theirs);
            }
        }
        // An owner's run: Claude's "don't ask again" becomes a Kith rule, or goes when nothing safe can be derived.
        let mut derived = None;
        if self.cfg.person.is_none()
            && options.iter().any(native_always)
            && let Some(agent) = self.cfg.hq_agent.clone()
        {
            let reason = autoallow::clean_reason(&title);
            let lookup = autoallow::check(&agent, &tool_name, raw, &reason);
            derived = tokio::time::timeout(Duration::from_secs(8), lookup)
                .await
                .ok()
                .flatten()
                .and_then(|c| c.derived)
                .map(|d| (d, reason));
            options = derived_always(options, derived.as_ref().map(|(d, _)| d));
        }
        let mut detail = json!({"output": "", "diffs": []});
        merge_tool_content(&mut detail, &tool["content"]);
        // The tool's own output, with the card's line under it.
        let output = detail["output"].as_str().unwrap_or_default().to_owned();
        let with = |line: &str| match (output.is_empty(), line.is_empty()) {
            (_, true) => output.clone(),
            (true, false) => line.to_owned(),
            (false, false) => format!("{output}\n\n{line}"),
        };
        if let Some((text, _)) = &kept {
            detail["output"] = with(text).into();
        }
        let command = raw["command"].as_str().map(str::to_owned).or_else(|| {
            raw["command"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "))
        });
        let data = json!({
            "title": title,
            "toolKind": tool["kind"].as_str().unwrap_or("other"),
            "command": command,
            "detail": detail["output"],
            "diffs": detail["diffs"],
            "cwd": self.cfg.cwd,
            "options": options.iter().map(|o| json!({"optionId": o["optionId"], "name": o["name"], "kind": o["kind"]})).collect::<Vec<_>>(),
            "status": "pending",
            "selected": Value::Null,
        });
        let mut data = data;
        // The engine's own tool name: an app tells an agent's question (`AskUserQuestion`) from an ordinary approval by it.
        if let Some(name) = engine_tool_name(tool) {
            data["toolName"] = name.into();
        }
        if let Some((_, edge)) = kept {
            data["edge"] = edge;
        }
        if let Some((d, reason)) = derived {
            data["derived"] = json!({"rule": d.rule, "ruleKind": d.kind, "reason": reason});
        }
        // Who the run waits for when it isn't the asker: the owner, or a bot's owner person.
        let mut waiting_for = None;
        if let Some((person, agent)) = &whose {
            let name = names::name_of(&self.hub.store, person, View::Owner);
            data["cwd"] = Value::Null;
            data["approver"] = if answerable_by.is_some() { "member" } else { "owner" }.into();
            data["person"] = person.as_str().into();
            data["personName"] = name.into();
            data["agent"] = agent.as_str().into();
            // What the person is shown in their own chat (`cards::person_copy`); no person is shown a room's card.
            if !self.is_room_actor() {
                let mut said = json!({"personName": crate::cards::person_copy::name(&self.hub.store, person)});
                if let Some((line, theirs)) = &their_copy {
                    said["detail"] = with(line).into();
                    said["options"] = theirs
                        .iter()
                        .map(|o| json!({"optionId": o["optionId"], "name": o["name"], "kind": o["kind"]}))
                        .collect();
                }
                data[crate::cards::person_copy::FIELD] = said;
            }
            waiting_for = match &answerable_by {
                Some(p) if p == person => None,
                // Told to the asker, another person.
                Some(p) => Some(names::name_of(&self.hub.store, p, View::Room)),
                None => Some(crate::api::roles::owner_name(agent).await.unwrap_or_else(|| "the owner".into())),
            };
        }
        // A room's pointer says who the card waits on, and the one it waits on gets what it asks.
        if self.is_room_actor() {
            data["waitingOn"] = asked_of.clone().unwrap_or_else(|| "owner".to_owned()).into();
            match (&asked_of, &waiting_for) {
                (None, Some(owner)) => data["ownerName"] = owner.clone().into(),
                (Some(_), _) => data["input"] = raw.clone(),
                _ => {}
            }
        }
        let in_turn = self.turn.is_some();
        let turn = self.turn.unwrap_or_else(|| self.hub.store.max_turn(&self.lane.chat));
        // The same question again joins the card that is open for it (A6), and a yes already given for it is used.
        let Some((resource, shown)) = Self::card_resource(tool, &title) else {
            // A secret or a login (A5): no card, the agent is told no.
            self.secrets_turn = true;
            let no = params["options"].as_array().and_then(|all| all.iter().find(|o| o["kind"] == "reject_once"));
            let outcome = match no {
                Some(o) => json!({"outcome": {"outcome": "selected", "optionId": o["optionId"]}}),
                None => json!({"outcome": {"outcome": "cancelled"}}),
            };
            if let Some(conn) = &self.conn {
                let _ = conn.acp.respond(rpc_id, outcome).await;
            }
            return;
        };
        let now = crate::store::now_ms();
        let card = NewCard {
            session: format!("acp:{}:{}", self.lane.chat, self.lane.thread.as_deref().unwrap_or_default()),
            source: "acp",
            bot_id: Some(self.cfg.id.clone()),
            run_id: None,
            person: whose.as_ref().map(|w| w.0.clone()).unwrap_or_default(),
            agent: whose
                .as_ref()
                .map(|w| w.1.to_string())
                .or_else(|| self.cfg.hq_agent.as_ref().map(ToString::to_string))
                .unwrap_or_default(),
            answerable_by: answerable_by.clone(),
            in_grants,
            tool: tool_name,
            input: raw.to_string(),
            resource,
            shown,
            deadline: now.saturating_add(crate::cards::settings(&self.hub.store).expiry_ms),
            reply_to: None,
            asked_by: None,
        };
        // `card_open` would close a past-deadline card of this ask by itself, leaving its request unanswered.
        crate::cards::expire(&self.hub, now);
        let opened = self.hub.store.card_open(&card, now);
        if let Ok(Opened::Granted(_)) = &opened
            && let Some(o) = params["options"].as_array().and_then(|all| all.iter().find(|o| o["kind"] == "allow_once"))
        {
            if let Some(conn) = &self.conn {
                let _ = conn
                    .acp
                    .respond(rpc_id, json!({"outcome": {"outcome": "selected", "optionId": o["optionId"]}}))
                    .await;
            }
            return;
        }
        if let Ok(Opened::Joined(c)) = &opened
            && let Some(entry_id) = c.entry_id.clone()
            && let Some(mut e) = self.hub.store.entry(&entry_id)
        {
            e.data["status"] = "pending".into();
            e.data["parked"] = false.into();
            self.hub.set_entry(&entry_id, &e.data);
            let _ = self.hub.store.card_live(&c.id, None, None);
            self.perms.entry(entry_id).or_default().push(rpc_id);
            return;
        }
        self.close_seg();
        let card_entry = if self.is_room_actor() {
            self.add_room_card(data.clone())
        } else {
            self.add(EntryKind::Permission, turn, data.clone())
        };
        if let Some(e) = card_entry {
            if let Ok(Opened::New(c) | Opened::Joined(c)) = &opened {
                let _ = self.hub.store.card_live(&c.id, Some(&e.id), None);
            }
            if self.is_room_actor() {
                self.add_room_pointer(&e);
            }
            // The owner may be a while: the slot goes back to the gate so other people's turns aren't stuck behind it.
            if waiting_for.is_some() && in_turn {
                self.parked_prompts.insert(e.id.clone(), self.hub.gate.park(&self.rt));
            }
            self.perms.entry(e.id).or_default().push(rpc_id);
            if in_turn {
                self.hub.set_task_status(&self.lane, TaskState::NeedsYou);
            }
        }
        if in_turn {
            self.hub.set_runtime(&self.rt, |r| {
                r.status = BotStatus::NeedsInput;
                r.activity = match &waiting_for {
                    Some(owner) => format!("Waiting for {owner}"),
                    None => format!("Needs approval: {title}"),
                };
            });
        }
        // Tapping it opens where the card is: the group, for a room turn.
        let mut target =
            self.hub.store.bot(&self.lane.chat).ok().flatten().map_or_else(|| self.cfg.clone(), |r| r.config);
        let mut heading = format!("{} needs you", self.cfg.name);
        if waiting_for.is_some() {
            // The asker waits; the approver's devices are the ones to tell.
            target.person.clone_from(&answerable_by);
            // A person who is asked about another's run is told the name that other has for everyone.
            let asker = match (&answerable_by, &whose) {
                (Some(_), Some((person, _))) => crate::cards::person_copy::name(&self.hub.store, person),
                _ => data["personName"].as_str().unwrap_or_default().to_owned(),
            };
            heading = format!("{asker} needs your OK");
        }
        push::notify(&self.hub, &target, Some(&self.cfg.id), &heading, &title, AlertKind::NeedsInput);
    }

    /// The resource key and the text of what a bot's question is about: the real path for a file, else a digest of
    /// its input. A secret or a login is not carded; the agent is told no (A5).
    fn card_resource(tool: &Value, title: &str) -> Option<(String, String)> {
        let name = crate::cards::edge::acp_tool(tool, title);
        let raw = &tool["rawInput"];
        match crate::cards::resource::classify(name, raw, &crate::cards::resource::roots()) {
            crate::cards::resource::Classified::Card { key, shown } => Some((key, shown)),
            crate::cards::resource::Classified::Never => None,
            crate::cards::resource::Classified::Malformed(_) => {
                Some((crate::cards::resource::input_key(name, raw), title.to_owned()))
            }
        }
    }

    pub(super) async fn answer_permission(&mut self, entry_id: &str, option_id: Option<String>) {
        // In an invited person's chat only an option the card offered counts (see `once_only`): nothing a client
        // makes up can switch the session's mode or write a rule that outlives the run.
        if let (Some(_), Some(o)) = (&self.cfg.person, &option_id)
            && !self.hub.store.entry(entry_id).is_some_and(|e| crate::api::roles::offered(&e.data, o))
        {
            tracing::warn!(bot = %self.cfg.id, option = %o, "refused an answer the card didn't offer");
            return;
        }
        let Some(rpc_ids) = self.perms.remove(entry_id) else {
            // Nothing here to answer (the process is gone): a yes spent for it goes back to the card.
            crate::cards::undelivered(&self.hub.store, entry_id);
            return;
        };
        // A prompt that waited for the owner gave its slot up; an answer takes it back before the agent goes on.
        if let Some(parked) = self.parked_prompts.remove(entry_id)
            && option_id.is_some()
        {
            parked.resume().await;
        }
        // The host's own "always" and job options reach the agent as its allow_once (cards/edge.rs).
        let offered = self.hub.store.entry(entry_id).map(|e| e.data["options"].clone()).unwrap_or_default();
        let pick = |o| crate::cards::edge::adapter_option(&offered, o).and_then(|o| adapter_pick(&offered, o));
        let outcome = match option_id.as_deref().and_then(pick) {
            Some(o) => json!({"outcome": {"outcome": "selected", "optionId": o}}),
            None => json!({"outcome": {"outcome": "cancelled"}}),
        };
        let allowed =
            self.hub.store.entry(entry_id).is_some_and(|e| crate::cards::allows(&e.data, option_id.as_deref()));
        if let Some(conn) = &self.conn {
            // A yes is one use (A4): the first request that asked hears it, a repeat that joined is told no.
            let no = self.hub.store.entry(entry_id).and_then(|e| {
                e.data["options"].as_array()?.iter().find(|o| o["kind"] == "reject_once").map(|o| o["optionId"].clone())
            });
            for (i, rpc_id) in rpc_ids.into_iter().enumerate() {
                let outcome = match (allowed && i > 0, &no) {
                    (true, Some(no)) => json!({"outcome": {"outcome": "selected", "optionId": no}}),
                    (true, None) => json!({"outcome": {"outcome": "cancelled"}}),
                    _ => outcome.clone(),
                };
                let _ = conn.acp.respond(rpc_id, outcome).await;
            }
            // The yes was heard by the agent: the once grant stays spent (C3), or the question is closed for good.
            crate::cards::delivered(&self.hub.store, entry_id, allowed);
            if option_id.as_deref() == Some(DERIVED_ALWAYS) {
                self.remember_derived(entry_id);
            }
        } else {
            crate::cards::undelivered(&self.hub.store, entry_id);
        }
        // An expired card says so still: the no its agent heard was nobody's answer.
        if let Some(mut e) = self.hub.store.entry(entry_id)
            && e.data["status"] != "expired"
        {
            e.data["status"] = if option_id.is_some() { "answered" } else { "cancelled" }.into();
            e.data["selected"] = option_id.into();
            self.hub.set_entry(entry_id, &e.data);
        }
        if self.perms.is_empty() && self.turn.is_some() {
            self.hub.set_task_status(&self.lane, TaskState::Working);
            self.hub.set_runtime(&self.rt, |r| {
                r.status = BotStatus::Working;
                r.activity = "Continuing…".into();
            });
        }
    }

    /// The card of a request this actor waits on ran out unanswered: silence is no (A1), and the agent hears it so its
    /// turn goes on. With no request here (the turn is over, the card parked, another actor's) there is nothing to do,
    /// nor with a yes on its way: the sweep also returns an approved card past its deadline. The card row says so
    /// first: `answer` records it there before it writes the entry.
    pub(super) async fn expire_permission(&mut self, entry_id: &str) {
        let unanswered = self
            .hub
            .store
            .card_by_entry(entry_id)
            .is_some_and(|c| c.state == CardState::Expired && c.answered_at.is_none());
        let Some(entry) = self.hub.store.entry(entry_id) else { return };
        if !unanswered || entry.data["status"] == "answered" || !self.perms.contains_key(entry_id) {
            return;
        }
        let no = entry.data["options"]
            .as_array()
            .and_then(|all| all.iter().find(|o| o["kind"] == "reject_once"))
            .and_then(|o| o["optionId"].as_str())
            .map(str::to_owned);
        // The slot comes back first, also when there is no "no" to pick and the request is cancelled.
        if let Some(parked) = self.parked_prompts.remove(entry_id) {
            parked.resume().await;
        }
        self.notice(
            "Nobody answered this request in time, so it was turned down. Ask again if you still need it.",
            NoticeStyle::Info,
        );
        self.answer_permission(entry_id, no).await;
    }

    /// "Always allow: <rule>" on an owner's card: saves the rule derived when the card opened, the way an auto-mode
    /// card's always does, off the answer path. A card answers once, so a double tap saves once.
    fn remember_derived(&self, entry_id: &str) {
        let Some(card) = self.hub.store.card_by_entry(entry_id) else { return };
        let Some(kept) = self.hub.store.entry(entry_id).map(|e| e.data["derived"].clone()).filter(Value::is_object)
        else {
            return;
        };
        let hub = self.hub.clone();
        tokio::spawn(async move {
            match autoallow::save(&card, &kept).await {
                Ok(rule) => autoallow::remembered(&hub, &card, &rule, kept["ruleKind"].as_str().unwrap_or("rule")),
                Err(why) => tracing::warn!(card = card.id, why, "couldn't remember an acp card's always"),
            }
        });
    }

    // MARK: streaming text segments

    pub(super) fn append(&mut self, kind: SegKind, text: &str) {
        if text.is_empty() {
            return;
        }
        let same = matches!(&self.seg, Seg::Open { kind: k, .. } if *k == kind);
        if !same {
            self.close_seg();
            let (k, data) = match kind {
                SegKind::Text => (EntryKind::Agent, json!({"text": text, "final": false})),
                SegKind::Thought => (EntryKind::Thought, json!({"text": text})),
            };
            if let Some(e) = self.add(k, self.turn.unwrap_or(0), data) {
                if kind == SegKind::Text {
                    self.last_agent = Some(e.id.clone());
                    self.last_text = Some(e.id.clone());
                }
                self.seg =
                    Seg::Open { kind, entry_id: e.id, buf: text.to_owned(), flushed: Instant::now(), dirty: false };
            }
            return;
        }
        if let Seg::Open { buf, dirty, .. } = &mut self.seg {
            buf.push_str(text);
            *dirty = true;
        }
    }

    /// Persists streamed text at most every 300 ms (or immediately with `force`).
    pub(super) fn flush(&mut self, force: bool) {
        let serving = self.serving.clone();
        if let Seg::Open { kind, entry_id, buf, flushed, dirty } = &mut self.seg
            && *dirty
            && (force || flushed.elapsed() >= Duration::from_millis(300))
        {
            let data = match kind {
                SegKind::Text => {
                    json!({"text": buf, "final": false, "author": self.cfg.id, "answeredBy": serving})
                }
                SegKind::Thought => json!({"text": buf, "author": self.cfg.id}),
            };
            self.hub.set_entry(entry_id, &data);
            *flushed = Instant::now();
            *dirty = false;
        }
    }

    pub(super) fn close_seg(&mut self) {
        self.flush(true);
        self.seg = Seg::None;
    }
}

/// Folds ACP tool-call `content` into `{output, diffs}` on an entry's data.
pub fn merge_tool_content(data: &mut Value, content: &Value) {
    let Some(items) = content.as_array() else { return };
    let mut out = String::new();
    let mut diffs = vec![];
    for item in items {
        match item["type"].as_str() {
            Some("diff") => {
                let path = item["path"].as_str().unwrap_or_default();
                let old = item["oldText"].as_str().unwrap_or_default();
                let new = item["newText"].as_str().unwrap_or_default();
                diffs.push(diff_summary(path, old, new));
            }
            Some("terminal") => {}
            _ => {
                let t = acp::content_text(item);
                if !t.is_empty() {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(&t);
                }
            }
        }
    }
    if !out.is_empty() {
        data["output"] = acp::truncate(&out, 6000).into();
    }
    if !diffs.is_empty() {
        data["diffs"] = diffs.into();
    }
}

/// Changed-region summary: trims the common prefix/suffix and reports the middle.
pub fn diff_summary(path: &str, old: &str, new: &str) -> Value {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..].iter().rev().zip(b[prefix..].iter().rev()).take_while(|(x, y)| x == y).count();
    let removed = &a[prefix..a.len() - suffix];
    let added = &b[prefix..b.len() - suffix];
    let mut unified = String::new();
    for (sign, lines) in [('-', removed), ('+', added)] {
        for l in lines {
            unified.push(sign);
            unified.push_str(l);
            unified.push('\n');
        }
    }
    json!({
        "path": path,
        "added": added.len(),
        "removed": removed.len(),
        "isNew": old.is_empty(),
        "startLine": prefix + 1,
        "patch": acp::truncate(&unified, 6000),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(call: Value, mcp: bool) -> Value {
        let mut ask = json!({"_meta": {"is_mcp_tool_approval": mcp}, "options": []});
        ask["toolCall"] = call;
        ask
    }

    const OWN: [&str; 2] = ["kith-files", "kithpermit"];

    #[test]
    fn a_box_connections_command_ask_is_an_escape_and_makes_no_card() {
        let run = ask(json!({"toolCallId": "c", "kind": "execute", "rawInput": {"command": "cat key"}}), false);
        assert!(matches!(gate(true, &run, Some("execute"), None, &OWN), Gate::Escape));
        // A started command's ask repeats no kind: the tool row's is used.
        let bare = ask(json!({"toolCallId": "c", "rawInput": {"command": "ls"}}), false);
        assert!(matches!(gate(true, &bare, Some("execute"), None, &OWN), Gate::Escape));
        // codex's extra-permissions ask.
        let extra = ask(json!({"toolCallId": "c", "name": "request_permissions", "kind": "other"}), false);
        assert!(matches!(gate(true, &extra, Some("other"), None, &OWN), Gate::Escape));
        // An edit keeps its card.
        let edit = ask(json!({"toolCallId": "c", "kind": "edit"}), false);
        assert!(matches!(gate(true, &edit, Some("edit"), None, &OWN), Gate::Card));
        // Any other ask is refused, not carded: one the box doesn't recognise (or whose kind it can't tell) may run outside.
        for kind in [Some("other"), Some("fetch"), Some("delete"), Some("move"), Some("think"), None] {
            let call = ask(json!({"toolCallId": "c", "kind": kind}), false);
            assert!(matches!(gate(true, &call, kind, None, &OWN), Gate::Escape), "{kind:?}");
            assert!(matches!(gate(false, &call, kind, None, &OWN), Gate::Card), "outside a box: {kind:?}");
        }
    }

    #[test]
    fn a_non_box_codex_connections_command_ask_keeps_its_card() {
        let run = ask(json!({"toolCallId": "c", "kind": "execute"}), false);
        assert!(matches!(gate(false, &run, Some("execute"), None, &OWN), Gate::Card));
    }

    #[test]
    fn kiths_own_servers_are_allowed_without_a_card_box_or_not() {
        let call = ask(json!({"toolCallId": "c"}), true);
        for boxed in [true, false] {
            for server in ["kithpermit", "kith-files"] {
                assert!(matches!(gate(boxed, &call, Some("other"), Some(server), &OWN), Gate::Allow), "{server}");
            }
        }
        // Not marked as an MCP approval: a server name alone is not enough.
        let plain = ask(json!({"toolCallId": "c"}), false);
        assert!(matches!(gate(false, &plain, Some("other"), Some("kithpermit"), &OWN), Gate::Card));
        // A lane the host gave no `kithpermit`: a server by that name is the agent's own (its config.toml), so it keeps
        // its card.
        for boxed in [true, false] {
            assert!(matches!(gate(boxed, &call, Some("other"), Some("kithpermit"), &OWN[..1]), Gate::Card));
        }
    }

    #[test]
    fn a_granted_connectors_call_still_makes_a_card() {
        let call = ask(json!({"toolCallId": "c"}), true);
        for boxed in [true, false] {
            assert!(matches!(gate(boxed, &call, Some("other"), Some("github"), &OWN), Gate::Card));
            assert!(matches!(gate(boxed, &call, None, None, &OWN), Gate::Card));
        }
    }

    #[test]
    fn the_engines_tool_name_is_kept_only_when_it_is_there() {
        let ask = json!({"_meta": {"claudeCode": {"toolName": "AskUserQuestion"}}});
        assert_eq!(engine_tool_name(&ask), Some("AskUserQuestion"));
        assert_eq!(engine_tool_name(&json!({"title": "Run ls"})), None);
        assert_eq!(engine_tool_name(&json!({"_meta": {"claudeCode": {"toolName": ""}}})), None);
    }

    #[test]
    fn an_invitee_card_keeps_only_the_once_choices() {
        // What the Claude adapter offers on an exit-plan card and on an ordinary tool card.
        let offered = vec![
            json!({"optionId": "exit-plan-bypass", "name": "Yes, and bypass permissions", "kind": "allow_always"}),
            json!({"optionId": "exit-plan-auto", "name": "Yes, and use auto mode", "kind": "allow_always"}),
            json!({"optionId": "exit-plan-accept-edits", "name": "Yes, auto-accept edits", "kind": "allow_always"}),
            json!({"optionId": "exit-plan-default", "name": "Yes, manually approve edits", "kind": "allow_once"}),
            json!({"optionId": "allow-always", "name": "Yes, and don't ask again", "kind": "allow_always"}),
            json!({"optionId": "reject", "name": "No", "kind": "reject_once"}),
            json!({"optionId": "reject-always", "name": "Never", "kind": "reject_always"}),
        ];
        let kept: Vec<String> = once_only(offered).iter().map(|o| o["optionId"].as_str().unwrap().to_owned()).collect();
        assert_eq!(kept, ["exit-plan-default", "reject"]);
        let card = json!({"options": [{"optionId": "reject"}]});
        assert!(crate::api::roles::offered(&card, "reject") && !crate::api::roles::offered(&card, "exit-plan-bypass"));
    }

    /// A room person's actor has a person (`room-<id>`), so its cards go through the same filter: Allow once and Deny, and
    /// a forged always answer is not one the card offered. Kept as its own test so that dropping the generic filter shows.
    #[test]
    fn a_room_persons_card_offers_only_once_choices_and_a_forged_always_is_refused() {
        let kept = once_only(claude_options());
        assert_eq!(ids(&kept), ["allow", "reject"]);
        let card = json!({"options": kept});
        for forged in ["allow-always", DERIVED_ALWAYS, "reject-always"] {
            assert!(!crate::api::roles::offered(&card, forged), "{forged}");
        }
        assert!(crate::api::roles::offered(&card, "allow") && crate::api::roles::offered(&card, "reject"));
    }

    fn claude_options() -> Vec<Value> {
        vec![
            json!({"optionId": "allow", "name": "Yes", "kind": "allow_once"}),
            json!({"optionId": "allow-always", "name": "Yes, and don't ask again", "kind": "allow_always"}),
            json!({"optionId": "reject", "name": "No", "kind": "reject_once"}),
            json!({"optionId": "reject-always", "name": "Never", "kind": "reject_always"}),
        ]
    }

    fn ids(options: &[Value]) -> Vec<&str> {
        options.iter().map(|o| o["optionId"].as_str().unwrap()).collect()
    }

    #[test]
    fn an_owner_card_offers_the_derived_rule_in_place_of_claudes_always() {
        let d = autoallow::Derived { kind: "rule".into(), rule: "Bash(grep:*)".into() };
        let out = derived_always(claude_options(), Some(&d));
        assert_eq!(ids(&out), ["allow", DERIVED_ALWAYS, "reject", "reject-always"]);
        assert_eq!(out[1]["name"], "Always allow: Bash(grep:*)");
        assert_eq!(out[1]["kind"], "allow_always");
    }

    #[test]
    fn two_native_always_options_become_one_derived_option() {
        let d = autoallow::Derived { kind: "rule".into(), rule: "Bash(grep:*)".into() };
        let mut options = claude_options();
        options
            .insert(2, json!({"optionId": "allow-always-project", "name": "Always (project)", "kind": "allow_always"}));
        let out = derived_always(options, Some(&d));
        assert_eq!(ids(&out), ["allow", DERIVED_ALWAYS, "reject", "reject-always"]);
    }

    #[test]
    fn nothing_derived_means_no_always_option() {
        assert_eq!(ids(&derived_always(claude_options(), None)), ["allow", "reject", "reject-always"]);
    }

    #[test]
    fn picking_it_answers_claude_with_the_allow_once_option() {
        let d = autoallow::Derived { kind: "rule".into(), rule: "r".into() };
        let offered = Value::Array(derived_always(claude_options(), Some(&d)));
        assert_eq!(adapter_pick(&offered, DERIVED_ALWAYS), Some("allow"));
        assert_eq!(adapter_pick(&offered, "reject"), Some("reject"));
        // No allow_once offered: nothing to answer with.
        assert_eq!(adapter_pick(&json!([{"optionId": "x", "kind": "reject_once"}]), DERIVED_ALWAYS), None);
    }

    #[test]
    fn exit_plan_cards_and_cards_without_allow_once_are_left_alone() {
        let d = autoallow::Derived { kind: "rule".into(), rule: "r".into() };
        let plan = vec![
            json!({"optionId": "exit-plan-bypass", "name": "b", "kind": "allow_always"}),
            json!({"optionId": "exit-plan-default", "name": "d", "kind": "allow_once"}),
            json!({"optionId": "reject", "name": "No", "kind": "reject_once"}),
        ];
        assert_eq!(derived_always(plan.clone(), Some(&d)), plan);
        let no_once = vec![claude_options().remove(1), claude_options().remove(2)];
        assert_eq!(derived_always(no_once.clone(), Some(&d)), no_once);
    }

    #[test]
    fn an_invitee_card_never_sees_the_derived_option() {
        let d = autoallow::Derived { kind: "rule".into(), rule: "r".into() };
        // The invitee path filters first; what is left has no allow_always for the rewrite to touch.
        let out = derived_always(once_only(claude_options()), Some(&d));
        assert_eq!(ids(&out), ["allow", "reject"]);
    }

    #[test]
    fn diff_counts_changed_middle() {
        let d = diff_summary("f", "a\nb\nc\n", "a\nB\nB2\nc\n");
        assert_eq!(d["added"], 2);
        assert_eq!(d["removed"], 1);
        assert_eq!(d["startLine"], 2);
        assert_eq!(d["patch"], "-b\n+B\n+B2\n");
    }

    #[test]
    fn tool_content_merges_text_and_diffs() {
        let mut data = json!({"output": "", "diffs": []});
        merge_tool_content(
            &mut data,
            &json!([
                {"type": "content", "content": {"type": "text", "text": "ok"}},
                {"type": "diff", "path": "/a.rs", "oldText": "", "newText": "x\n"}
            ]),
        );
        assert_eq!(data["output"], "ok");
        assert_eq!(data["diffs"][0]["isNew"], true);
    }
}
