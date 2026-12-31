//! The sessions of an hq agent's bot: `hq <agent> --launch-json` says how to start it (see `agent::hq`), and
//! nothing of Kith's goes in with it — no instructions of its own, no `chat`/`memory`/`team`/`routines` servers,
//! no memory snapshot, no tidying. The agent's reply is its turn's text.

use super::launch::{launch_commands, start_agent};
use super::session_mode::{initial_mode_env, wider};
use super::session_setup::gone;
use super::start_marks::StartMarks;
use super::{Actor, NoticeStyle, Profile};
use crate::agent::acp::Incoming;
use crate::agent::background_accounts;
use crate::agent::backups::{Backups, ChainEntry, FIRST_CHAIN_WAIT, NoAccount, OutText, Pick};
use crate::agent::{folder, hq, project};
use crate::cards::access::Reservation;
use crate::chat::names;
use crate::hub::Hub;
use crate::store::{EntryKind, Lane};
use anyhow::{Result, anyhow, bail};
use kith_kernel::engines::{self, CodexBox, Reach};
use kith_kernel::launch::isolated;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Asks the kernel for `agent`'s account chain now and remembers the answer; a failure is logged and leaves what was known.
pub(super) async fn fetch_chain(hub: &Hub, agent: &str) -> Vec<ChainEntry> {
    let got = match tokio::task::spawn_blocking(hq::bin).await {
        Ok(Some(bin)) => hq::chain(&bin, agent, &hub.backups)
            .await
            .inspect_err(|error| tracing::warn!(agent, error = format!("{error:#}"), "couldn't read the backup chain"))
            .ok(),
        _ => None,
    };
    hub.backups.end_refresh(agent, got);
    hub.backups.known_chain(agent).unwrap_or_default()
}

/// `agent`'s account chain as a turn reads it: what is known (refreshed in the background when stale), else asked now.
pub(super) async fn chain_for(hub: &Arc<Hub>, agent: &str) -> Vec<ChainEntry> {
    if let Some((age, chain)) = hub.backups.chain_state(agent) {
        if Backups::chain_stale(age, &chain) {
            refresh_chain_later(hub, agent);
        }
        return chain;
    }
    let (hub2, name) = (hub.clone(), agent.to_owned());
    hub.backups
        .chain_within(agent, FIRST_CHAIN_WAIT, move || async move { drop(fetch_chain(&hub2, &name).await) })
        .await
}

/// [`fetch_chain`] in the background, one at a time per agent.
fn refresh_chain_later(hub: &Arc<Hub>, agent: &str) {
    if hub.backups.begin_refresh(agent) {
        let (hub, agent) = (hub.clone(), agent.to_owned());
        tokio::spawn(async move { drop(fetch_chain(&hub, &agent).await) });
    }
}

/// What a Codex backup's `permission_mode` (the agent's, in Claude's words) lets it reach.
pub(super) fn codex_reach(permission: &str) -> Option<Reach> {
    match permission {
        "plan" | "default" => Some(Reach::ReadOnly),
        "acceptEdits" | "auto" => Some(Reach::Workspace),
        "bypassPermissions" => Some(Reach::Full),
        _ => None,
    }
}

/// The codex-acp session mode for `permission`: the first of [`engines::session_modes`] the adapter lists, or the
/// first of them when it lists none. `Err`: it lists none of them (the one that was wanted). `None`: a permission word
/// this host doesn't know.
fn codex_mode(permission: &str, listed: Option<&Vec<Value>>) -> Option<Result<&'static str, &'static str>> {
    let modes = engines::session_modes("codex", codex_reach(permission)?);
    let first = modes.first().copied()?;
    Some(match listed {
        Some(listed) => modes.iter().copied().find(|m| listed.iter().any(|l| l["id"] == *m)).ok_or(first),
        None => Ok(first),
    })
}

/// Whether a session in mode `got` may be prompted: only an invited person's (`confined`) is held to the asked mode.
/// The adapter picks a session's first mode from the settings files around its folder, whatever sources the session
/// reads. A wider mode than asked is `session_mode`'s to judge, for everyone; this also stops an invited person's
/// session that stayed in another one (`Actor::hold_mode`).
pub(super) fn mode_held(confined: bool, asked: Option<&str>, got: Option<&str>) -> bool {
    !confined || got.is_none_or(|got| got == "default" || asked == Some(got))
}

/// Why `launch` must not start a process at all: its engine can't be held to its folders (see
/// [`engines::refuses_unbypassed`]) and the launch is not bypass. The chat shows this as the reason it didn't start.
fn start_refusal(launch: &hq::Launch) -> Option<String> {
    let engine = launch.other_engine().filter(|e| engines::refuses_unbypassed(e))?;
    (launch.permission_mode != Some(hq::PermissionMode::BypassPermissions)).then(|| engines::refusal(engine))
}

/// The environment that starts a codex adapter in a box: the wrapper as codex, and the profile it adds. With `network`
/// (the launch's `run_network`: a reader whose role says `network: open`) it is the network profile and the proxy
/// feature is on, built by the same function the one-shots use, so the two can't drift; without it the session has none.
/// The profile is the process's, fixed when it starts: a role change applies at the next lane restart. A kernel without
/// the wrapper can't hold the session to its folders, so there is none.
fn codex_box_env(
    boxed: &CodexBox,
    writes: &[String],
    network: bool,
    kernel: Option<&std::path::Path>,
    config: Option<&str>,
) -> Result<Vec<(String, String)>> {
    let (_, env) =
        crate::engine_run::with_codex_box(boxed, writes, network, kernel, config).map_err(|e| anyhow!("{e}"))?;
    Ok(env)
}

/// `env` for a lane of `launch` with Codex's built-in apps off (`features.apps=false` in `CODEX_CONFIG`, merged with the last
/// one `env` holds, else with `host`'s): a codex lane only, any other is left as it is.
fn codex_apps_off(launch: &hq::Launch, env: Vec<(String, String)>, host: Option<&str>) -> Vec<(String, String)> {
    match launch.other_engine() {
        Some(engine @ "codex") => crate::engine_run::without_apps(engine, env, host),
        _ => env,
    }
}

/// The environment of the agent process. The keys the host holds for Claude are the default login's and win over
/// `CLAUDE_CONFIG_DIR` and `apiKeyHelper`, so a run on a login of its own gets none of them: a Claude backup, and any
/// run on a named account or API profile (`KITH_ACCOUNT`), the agent's main account included.
fn process_env(saved: Vec<(String, String)>, launch: &hq::Launch, backup: bool) -> Vec<(String, String)> {
    let mut env = if runs_on_own_login(launch, backup) { Vec::new() } else { saved };
    env.extend(launch.env());
    env
}

/// Whether the run `launch` describes uses a login of its own (a named account, or a Claude backup), not the default one.
fn runs_on_own_login(launch: &hq::Launch, backup: bool) -> bool {
    let named = launch.env.get("KITH_ACCOUNT").is_some_and(|a| !a.is_empty());
    named || (backup && launch.other_engine().is_none())
}

/// A background run's environment, and the `apiKeyHelper` of its account.
type BackgroundEnv = (Vec<(String, String)>, Option<String>);

/// The environment of a background Claude run (tidying, summaries, catch-up) for `agent`: a Claude account even when its
/// turns run on another harness, and nothing else of the agent's launch. Which accounts it may use is
/// [`background_accounts`]'s rule (the agent's own list or pin when it has one; else its order and the shared set's
/// Claude accounts, whatever cross-harness says; with no set, the default login), and it takes the first that is ready
/// and not out. A run on a named account gets `CLAUDE_CONFIG_DIR` (and the account's
/// `KITH_ACCOUNT*` names) and none of the default login's saved keys; a run on the default login keeps `saved` as it
/// is, wherever that login stands in the set: the keys are its own. The second value is the account's `apiKeyHelper`
/// (an API profile), which the run's settings need as the account has no folder. No Claude account to run on is a
/// [`NoAccount`], never another account's environment.
pub(crate) async fn background_env(hub: &Arc<Hub>, agent: &str, saved: Vec<(String, String)>) -> Result<BackgroundEnv> {
    background_env_in(hub, agent, saved, crate::kernel::folders(&crate::service::home())).await
}

/// [`background_env`] with the kernel folders named.
pub(super) async fn background_env_in(
    hub: &Arc<Hub>,
    agent: &str,
    saved: Vec<(String, String)>,
    folders: kith_kernel::paths::Paths,
) -> Result<BackgroundEnv> {
    let Some(bin) = tokio::task::spawn_blocking(hq::bin).await.ok().flatten() else { return Ok((saved, None)) };
    let chain = chain_for(hub, agent).await;
    let backup = background_accounts::pick(hub, &bin, folders, agent, &chain, !saved.is_empty()).await?;
    let cwd = crate::service::data_dir().join("background").to_string_lossy().into_owned();
    let room = hq::room_of(agent, None, None);
    let launch = hq::launch(
        &bin,
        agent,
        &cwd,
        None,
        backup.as_deref(),
        None,
        None,
        &room,
        &hq::Members::Unknown,
        None,
        &[],
        None,
        None,
    )
    .await?;
    account_env(saved, &launch)
}

/// [`background_env`] once the launch is known. A launch on another harness is an error: the run is Claude, so it would
/// otherwise get the default login's environment whatever the set says.
fn account_env(saved: Vec<(String, String)>, launch: &hq::Launch) -> Result<BackgroundEnv> {
    if let Some(engine) = launch.other_engine() {
        let text = format!(
            "Background work runs only on Claude, and this agent's launch is on {engine}. Add a Claude account to its \
             accounts."
        );
        return Err(NoAccount(OutText::cant_run(text)).into());
    }
    if !runs_on_own_login(launch, false) {
        return Ok((saved, None));
    }
    let var = launch.env.get("KITH_ACCOUNT_VAR").cloned().unwrap_or_default();
    let env = launch
        .env
        .iter()
        .filter(|(k, _)| {
            k.starts_with("KITH_ACCOUNT") || k.as_str() == "KITH_PROVIDER" || (!var.is_empty() && **k == var)
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let helper = launch.settings.as_ref().and_then(|s| s["apiKeyHelper"].as_str()).map(str::to_owned);
    Ok((env, helper))
}

/// The tools of the `kithpermit` entry an owner's Codex lane is given: the Feed, the follow-ups and the routines, as
/// `codex_feed` lists them for a one-shot.
const OWNER_PERMIT_TOOLS: &[&str] = &[
    "feed_post",
    "feed_topics",
    "feed_end",
    "follow_up",
    "follow_ups",
    "follow_up_cancel",
    "routine_add",
    "routines",
    "routine_remove",
    "ask_agent",
];

/// Whether `person`'s turn runs off the agent's chain: a guest of an agent whose engine can't serve guests runs on its
/// guest engine (the kernel switches it, `launch/guest_engine.rs`), so no entry is picked for the turn (each names the
/// agent's own engine, which the kernel refuses for a guest) and a limit it hits fails over to none.
fn guest_switched(person: Option<&str>, chain: &[ChainEntry]) -> bool {
    person.is_some() && Backups::guest_switched(chain)
}

/// Whether a quick chat's thread engine `e` is asked for on `person`'s turn: never one that can't serve guests for a
/// person (the kernel would switch it anyway); the owner's turn keeps it.
fn engine_for(person: Option<&str>, e: &hq::ThreadEngine) -> bool {
    person.is_none() || engines::find(&e.harness).is_some_and(engines::Engine::serves_guests)
}

/// Whether a picked folder replaces the working folder the kernel answered with: only on the owner's run outside a box. A
/// box run's folder is the kernel's (it moves a folder outside the agent's own and its projects, `~` among them, in), and
/// the host now keeps the folder the launcher chose for a person's run.
fn picked_folder_wins(explicit: bool, person: Option<&str>, boxed: bool) -> bool {
    explicit && person.is_none() && !boxed
}

/// Whether a process for `person` in `room` is the owner's own 1:1 with `agent`: the only run of the app that gets an
/// ask token. Not while a person has an open stay in the room: no owner-level process is there to hold one (L1086).
fn owner_may_ask(person: Option<&str>, agent: &str, room: &str, people_in_room: bool) -> bool {
    person.is_none() && !people_in_room && room == hq::room_of(agent, None, None)
}

/// The people a room person's process token is for: the turn's basis, and only a room turn has one. Anything else (no
/// people, or a room whose people could not be read) mints no token: a room person with none is refused by the core.
fn room_basis(members: &hq::Members) -> Option<&[String]> {
    match members {
        hq::Members::Room { people, .. } if !people.is_empty() => Some(people),
        _ => None,
    }
}

/// Whether this lane is an owner's 1:1 on Claude or Codex: the lanes that get the owner's ask token for the `kithpermit`
/// entry (`hq_params`). Codex never has it in the process env; Claude has it there already for `kith ask`.
fn owner_permit_lane(launch: &hq::Launch, person: Option<&str>, agent: &str, room: &str, people_in_room: bool) -> bool {
    (launch.is_codex() || launch.other_engine().is_none()) && owner_may_ask(person, agent, room, people_in_room)
}

/// `servers` (ACP's `mcpServers` list) with the lane's `kithpermit` entry, when it has a token. A server of the launch by
/// that name is dropped first, so the one the box gate trusts by name (`updates::gate`) is the host's. A kernel that
/// printed no `permit_server` gives none; that is said once.
fn with_permit_entry(mut servers: Value, launch: &hq::Launch, vars: Option<&[(String, String)]>) -> Value {
    let Some(vars) = vars else { return servers };
    if let Some(list) = servers.as_array_mut() {
        list.retain(|s| s["name"] != hq::PERMIT_SERVER);
    }
    if let Some(entry) = launch.with_permit_server(vars, OWNER_PERMIT_TOOLS) {
        if let Some(list) = servers.as_array_mut() {
            list.push(entry);
        }
    } else {
        warn_no_permit_server();
    }
    servers
}

fn warn_no_permit_server() {
    static WARNED: std::sync::Once = std::sync::Once::new();
    WARNED.call_once(|| {
        tracing::warn!("no permit server to run: an owner's chat has no routine tools");
    });
}

/// The command of a Claude lane's `kithpermit` server, as the kernel gives a guest's: this program's `kernel permit`, or the
/// script where `permit` isn't switched. The kernel prints it for no Claude launch (so its launch json stays as it was), so
/// the host asks the same code. None: no kernel folder or program found.
fn claude_permit_command() -> Option<(String, Vec<String>)> {
    static COMMAND: std::sync::OnceLock<Option<(String, Vec<String>)>> = std::sync::OnceLock::new();
    COMMAND
        .get_or_init(|| {
            let exe = std::env::current_exe().ok()?.to_string_lossy().into_owned();
            let kernel = crate::kernel::current_kernel()?;
            let env: kith_kernel::launch::assemble::Env = std::env::vars_os()
                .map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned()))
                .collect();
            let bin = kith_kernel::launch::assemble::permit_hook_bin(&kernel, &env, Some(&exe));
            Some(kith_kernel::launch::mcp::permit_command(bin.as_deref(), &kernel))
        })
        .clone()
}

/// A Claude lane's launch with the `kithpermit` entry in its `_meta`, when it has a token and a command to run.
fn with_claude_permit(
    launch: &hq::Launch,
    vars: Option<&[(String, String)]>,
    command: Option<(String, Vec<String>)>,
) -> hq::Launch {
    let Some(vars) = vars else { return launch.clone() };
    let Some((command, args)) = command else {
        warn_no_permit_server();
        return launch.clone();
    };
    launch.with_claude_permit_server(&command, &args, vars, OWNER_PERMIT_TOOLS)
}

/// The project set of a turn and what changed with it.
#[derive(Default)]
pub(super) struct ProjectTurn {
    pub projects: Vec<String>,
    /// What the agent is to be told with this turn: the set that became current (empty: no project any more).
    pub say: Option<Vec<String>>,
    pub change: Option<project::Change>,
}

impl Actor {
    /// The room an hq run is for: the group chat of the turn, else the 1:1 of this bot's person (or the owner).
    pub(super) fn run_room(&self) -> String {
        let agent = self.cfg.hq_agent.as_deref().unwrap_or_default();
        hq::room_of(agent, self.cfg.person.as_deref(), self.memory_room().as_deref())
    }

    /// Who is in a group room's run, read now so a change between turns counts: the person each member bot runs as (an
    /// invitee, or a bot guest). Only a Kith app group is ever known; a 1:1, and anything the store fails to read (the
    /// group, or any member), is `Unknown`, which the kernel reads as shared only. `OwnerOnly` needs this very read to
    /// succeed and find nobody but the owner's own bots, and a run that is itself a person's never gets it.
    pub(super) fn run_members(&self) -> hq::Members {
        self.run_members_with(&self.run_room_people().0)
    }

    /// [`Self::run_members`] with the room's people already read (see [`Self::run_room_people`]), so a turn start
    /// decides on one read of them.
    fn run_members_with(&self, room_people: &[String]) -> hq::Members {
        if let Some(room) = self.room_members() {
            return room;
        }
        match self.active_group.as_ref() {
            Some(g) => room_members(&self.hub.store, &g.lane.chat, self.cfg.person.as_deref(), room_people),
            None => hq::Members::Unknown,
        }
    }

    /// The people with an open stay in this run's group room and the room's gen, read together under the membership
    /// lock (a 1:1, or no room: nobody, gen 0). A warm owner process is reused only with nobody in the room and the gen
    /// it started in.
    fn run_room_people(&self) -> (Vec<String>, i64) {
        // A group turn reads the room once, at its start: a join meanwhile is not its business (see `room_turn`).
        if let Some(basis) = &self.turn_basis {
            return (basis.people.clone(), basis.room_gen);
        }
        match self.active_group.as_ref() {
            Some(g) => crate::chat::room_people::people_and_gen(&self.hub.store, &g.lane.chat),
            None => (Vec::new(), 0),
        }
    }

    /// The notes to put before the first user message of a thread. Once per thread: the session is new only for its
    /// first message, and a resumed one is not.
    pub(super) async fn first_message_recall(&self, text: &str) -> Option<String> {
        if !self.session_fresh || self.reuse_prompt || self.turn_text.is_none() {
            return None;
        }
        let agent = self.cfg.hq_agent.clone()?;
        let bin = tokio::task::spawn_blocking(hq::bin).await.ok().flatten()?;
        let project = self.project_turn.as_ref().and_then(|t| t.projects.first()).map(String::as_str);
        hq::recall_for_first_message(
            &bin,
            &agent,
            self.cfg.person.as_deref(),
            &self.run_room(),
            &self.run_members(),
            text,
            project,
        )
        .await
    }

    /// Decides the project set of a person's message (see `agent::project`) and saves it. A pinned project
    /// (`BotConfig.project`) wins and is never a change; so does nothing for a group, whose lane has more than one
    /// person's words in it.
    pub(super) async fn infer_project(&self, lane: &Lane, entry_ids: &[String], text: &str) -> Option<ProjectTurn> {
        if let Some(pin) = &self.cfg.project {
            return Some(ProjectTurn { projects: vec![pin.clone()], ..ProjectTurn::default() });
        }
        if self.cfg.is_group() {
            return None;
        }
        // Only projects the asker may know of: an invitee's are those shared with them, a bot guest's none.
        let person = self.cfg.person.clone();
        let shared = match person.as_deref() {
            Some(p) => crate::agent::project_access::allowed(&self.hub.store, p).await,
            None => Vec::new(),
        };
        let all = hq::projects_soon().await;
        if person.is_none() {
            project::remember(&all);
        }
        let known = project::allowed(all, person.as_deref(), &shared);
        let recent = self.recent_user_texts(lane, entry_ids);
        let (hub, lane, text) = (self.hub.clone(), lane.clone(), text.to_owned());
        let entry = entry_ids.last().cloned().unwrap_or_default();
        let d = tokio::task::spawn_blocking(move || project::infer(&hub.store, &lane, &known, &entry, &text, &recent))
            .await
            .ok()?;
        Some(ProjectTurn { projects: d.state.projects, say: d.say, change: d.change })
    }

    /// The person's last two messages in `lane` before this turn's, oldest first.
    fn recent_user_texts(&self, lane: &Lane, this_turn: &[String]) -> Vec<String> {
        let rows = match &lane.thread {
            Some(root) => self.hub.store.thread(&lane.chat, root, 8),
            None => self.hub.store.history(&lane.chat, i64::MAX, 8),
        }
        .unwrap_or_default();
        let mut texts: Vec<String> = rows
            .iter()
            .filter(|e| e.kind == EntryKind::User.as_str() && !this_turn.contains(&e.id))
            .filter_map(|e| e.data["text"].as_str().map(str::to_owned))
            .collect();
        texts.drain(..texts.len().saturating_sub(2));
        texts
    }

    /// The divider for a change of this turn's project set: "Now on <project>", in the lane, with the move spelled out
    /// for the apps in `projectChange`. The first inference of a thread is a label, not a change.
    pub(super) fn project_divider(&self) {
        let Some(change) = self.project_turn.as_ref().and_then(|t| t.change.as_ref()) else { return };
        let data = json!({
            "text": project::divider_text(&change.to),
            "style": NoticeStyle::Divider,
            "projectChange": project::change_data(&change.from, &change.to, "inferred"),
        });
        self.add(EntryKind::Notice, self.turn.unwrap_or_default(), data);
    }

    /// What the turn carries about its project when it just became current: the line and the new project's notes. Once:
    /// the turn's retries reuse the prompt they were given.
    pub(super) async fn project_context(&mut self) -> Option<String> {
        if self.reuse_prompt {
            return None;
        }
        let say = self.project_turn.as_mut()?.say.take()?;
        let agent = self.cfg.hq_agent.clone()?;
        let bin = tokio::task::spawn_blocking(hq::bin).await.ok().flatten()?;
        Some(
            hq::project_context(&bin, &agent, self.cfg.person.as_deref(), &self.run_room(), &self.run_members(), &say)
                .await,
        )
    }

    /// What the prompt of an hq bot's turn is: the user's words, with the notes the host owes the agent (an earlier
    /// conversation's handoff, where a thread branches off). Nothing about Kith.
    pub(super) fn compose_hq(&mut self, text: &str, recalled: Option<String>) -> String {
        self.session_fresh = false;
        // The turn goes to the next account as the first one got it, handoff and thread notes included.
        let mut prompt = if self.reuse_prompt {
            self.thread_intro = None;
            self.attempt_prompt.clone().unwrap_or_else(|| text.to_owned())
        } else {
            // Notes recalled for a thread's first message go with the turn, never into the system prefix, so the cached
            // prompt stays as it is.
            let mut prompt = recalled.map_or_else(|| text.to_owned(), |r| format!("{r}\n\n{text}"));
            if let Some(intro) = self.thread_intro.take() {
                prompt = format!("{intro}\n\n{prompt}");
            }
            self.attempt_prompt = Some(prompt.clone());
            prompt
        };
        if let Some(latest) = self.moved_off_preface() {
            prompt = format!("{latest}\n\n{prompt}");
        }
        if let Some(preface) = self.preface.take() {
            prompt = format!("{preface}\n\n{prompt}");
        }
        prompt
    }

    /// The session `slot` has on the account that answers now: the agent's stored one, or the one a backup entry
    /// opened in this process. The one this turn dropped for being too wide is still the stored one and is not it.
    fn hq_session(&mut self, slot: Option<&str>) -> Option<String> {
        match self.serving.clone() {
            None => self.session_for(slot).filter(|sid| self.dropped_wider(slot) != Some(sid.as_str())),
            Some(entry) => self.backup_sessions.get(&(entry, slot.unwrap_or_default().to_owned())).cloned(),
        }
    }

    /// The account answering now, for its usage numbers: the backup entry, else the main account when it is one of
    /// its own (`claude:work`); `None` is the harness's default login.
    pub(super) fn answering_account(&self) -> Option<&str> {
        self.serving.as_deref().or_else(|| self.conn_account.as_deref().filter(|a| a.contains(':')))
    }

    /// Whether the live process runs on the account the chain now puts first. Only the agent's own sessions ask: a
    /// backup entry's process is its entry's. A chain not yet known, or a kernel that doesn't say, changes nothing.
    fn conn_on_main(&self, chain: &[ChainEntry]) -> bool {
        self.serving.is_some()
            || Backups::primary(chain).is_none_or(|main| self.conn_account.as_ref().is_none_or(|a| *a == main.id))
    }

    fn hq_set_session(&mut self, slot: Option<&str>, sid: &str) {
        match self.serving.clone() {
            None => self.set_session(slot, Some(sid)),
            Some(entry) => {
                self.backup_sessions.insert((entry, slot.unwrap_or_default().to_owned()), sid.to_owned());
            }
        }
    }

    /// The agent's account chain as last known. A chain gone stale is fetched again in the background; one never
    /// fetched is waited for, for a few seconds at most, once per agent per host run: the kernel may already have the
    /// agent's account out (a terminal run, another agent that asked it), and a first turn that doesn't know starts on
    /// that account. No chain, or any failure, is an empty chain.
    async fn hq_chain(&self, agent: &str) -> Vec<ChainEntry> {
        chain_for(&self.hub, agent).await
    }

    /// A Codex session is asked into the mode that matches the agent's permission mode. Returns the mode it is in as far
    /// as the host can tell: the asked one when `session/set_mode` accepted it, else the adapter's current one (not
    /// offered, or refused). An agent that stopped answering or exited is an error.
    pub(super) async fn set_codex_mode(
        &mut self,
        sid: &str,
        res: &Value,
        permission: Option<&str>,
    ) -> Result<Option<String>> {
        let current = res["modes"]["currentModeId"].as_str().map(str::to_owned);
        let mode = match permission.and_then(|p| codex_mode(p, res["modes"]["availableModes"].as_array())) {
            Some(Ok(mode)) => mode,
            Some(Err(mode)) => {
                tracing::warn!(mode, "the agent doesn't offer the permission mode kith launched it with");
                return Ok(current);
            }
            None => return Ok(current),
        };
        match self.session_request("session/set_mode", json!({"sessionId": sid, "modeId": mode})).await {
            Ok(_) => Ok(Some(mode.to_owned())),
            Err(e) if gone(&e) => Err(e),
            Err(error) => {
                tracing::warn!(mode, error = format!("{error:#}"), "couldn't set the session's permission mode");
                Ok(current)
            }
        }
    }

    /// A box session (see [`hq::Launch::codex_box`]) runs in the profile's mode and in no other: an adapter that doesn't
    /// list it, or a failed switch, ends the start, so the session never runs in a plain workspace-write mode that would
    /// let it write its role.
    pub(super) async fn set_codex_box_mode(&mut self, sid: &str, res: &Value, network: bool) -> Result<()> {
        let mode = format!("permission-profile:{}", CodexBox::profile_name(network));
        if res["modes"]["currentModeId"] == mode.as_str() {
            return Ok(());
        }
        let offered =
            res["modes"]["availableModes"].as_array().is_some_and(|ms| ms.iter().any(|m| m["id"] == mode.as_str()));
        if !offered {
            bail!(
                "the codex adapter doesn't offer {mode}, so this agent's session was not started (it would not be held to its own folders)"
            );
        }
        self.session_request("session/set_mode", json!({"sessionId": sid, "modeId": mode})).await.map(drop)
    }

    /// A bypass session on an engine that refuses runs without bypass (Hermes) asks for the mode that asks for nothing,
    /// as the one-shots do. Left as it is when the adapter doesn't offer it or refuses; an agent that stopped answering
    /// or exited is an error.
    pub(super) async fn set_unbypassed_engine_mode(&mut self, engine: &str, sid: &str, res: &Value) -> Result<()> {
        let listed = res["modes"]["availableModes"].as_array();
        let Some(mode) = engines::session_modes(engine, Reach::Full)
            .iter()
            .copied()
            .find(|m| listed.is_some_and(|l| l.iter().any(|x| x["id"] == *m)))
        else {
            return Ok(());
        };
        match self.session_request("session/set_mode", json!({"sessionId": sid, "modeId": mode})).await {
            Ok(_) => {}
            Err(e) if gone(&e) => return Err(e),
            Err(error) => tracing::warn!(mode, error = format!("{error:#}"), "couldn't set the session's mode"),
        }
        Ok(())
    }

    /// A Claude session is asked into the mode kith launched the agent with: the adapter ignores the `defaultMode` the
    /// launch carries as a setting. Without the ask a new session starts in the settings files' `defaultMode`, or `auto`
    /// when they name none and it is available, and a loaded one in the mode its transcript ended in: either can be
    /// wider than the asked one (see `session_mode`). An invited person's launch has already been confined, so this is
    /// never bypass for them.
    ///
    /// Returns the mode the session is in as far as the host can tell: the adapter's current mode when it already was the
    /// asked one, or when the mode was not offered or refused; the asked mode when `session/set_mode` accepted it. An
    /// agent that stopped answering or exited is an error.
    pub(super) async fn set_claude_mode(
        &mut self,
        sid: &str,
        res: &Value,
        permission: Option<&str>,
    ) -> Result<Option<String>> {
        let current = res["modes"]["currentModeId"].as_str().map(str::to_owned);
        let Some(mode) = permission.filter(|m| !m.is_empty()) else { return Ok(current) };
        if current.as_deref() == Some(mode) {
            return Ok(current);
        }
        let offered = res["modes"]["availableModes"].as_array().is_some_and(|ms| ms.iter().any(|m| m["id"] == mode));
        if !offered {
            tracing::warn!(mode, "the agent doesn't offer the permission mode kith launched it with");
            return Ok(current);
        }
        match self.session_request("session/set_mode", json!({"sessionId": sid, "modeId": mode})).await {
            Ok(_) => Ok(Some(mode.to_owned())),
            Err(e) if gone(&e) => Err(e),
            Err(error) => {
                tracing::warn!(mode, error = format!("{error:#}"), "couldn't set the session's permission mode");
                Ok(current)
            }
        }
    }

    /// `session/new` and `session/load` for `launch`: Claude's `_meta` for Claude, ACP's own parameters for any other
    /// engine (its servers as a list, the instructions as `systemPrompt` when it takes them).
    fn hq_params(&self, launch: &hq::Launch, session: Option<&str>) -> Value {
        if launch.other_engine().is_none() {
            let vars = self.conn_permit.as_deref();
            let command = vars.and_then(|_| claude_permit_command());
            return with_claude_permit(launch, vars, command).session_params(&self.cfg, session);
        }
        let caps = self.conn.as_ref().map(|c| c.sessions);
        let servers = acp_servers(&launch.mcp_servers, caps.is_some_and(|c| c.mcp_http));
        let servers = with_permit_entry(servers, launch, self.conn_permit.as_deref());
        let mut params = json!({"cwd": launch.cwd(&self.cfg), "mcpServers": servers});
        if let Some(sid) = session {
            params["sessionId"] = sid.into();
        }
        if caps.is_some_and(|c| c.additional_directories) && !launch.add_dirs.is_empty() {
            params["additionalDirectories"] = json!(launch.real_add_dirs());
        }
        if caps.is_some_and(|c| c.system_prompt)
            && !launch.system_prompt.is_empty()
            && launch.role_prompt != Some(hq::RolePrompt::FirstMessage)
        {
            params["systemPrompt"] = super::system_prompt(&launch.system_prompt);
        }
        params
    }

    /// [`Actor::ensure_session`] for an hq agent. Whenever a session has to be created or loaded (a first message, a
    /// restart, an idle release, a new session) hq is asked again how to start the agent, so it runs as hq says now.
    ///
    /// Which account answers is decided here, once per turn (see `agent::backups`): the first entry of the agent's
    /// chain that is ready and not out of usage. A turn already running is never moved.
    pub(super) async fn ensure_hq_session(&mut self, slot: Option<&str>) -> Result<()> {
        // One INFO line per start (total, slowest stage); the stages are DEBUG lines (see `StartMarks`).
        let mut marks = StartMarks::new(&self.cfg.id, self.run_mark.as_ref().map(|r| r.id.as_str()));
        let mut again = false;
        self.writer.judge = None;
        let mut started = self.ensure_hq_session_marked(slot, &mut marks, &mut again).await;
        // A loaded session was wider than the agent's mode and the place no longer names it: once more (`on_wider_load`).
        if again && started.is_ok() && self.writer.judge.is_none() {
            started = self.ensure_hq_session_marked(slot, &mut marks, &mut false).await;
        }
        marks.finish(started.as_ref().err().map(|e| format!("{e:#}")).as_deref());
        started
    }

    async fn ensure_hq_session_marked(
        &mut self,
        slot: Option<&str>,
        marks: &mut StartMarks,
        again: &mut bool,
    ) -> Result<()> {
        let agent = self.cfg.hq_agent.clone().ok_or_else(|| anyhow!("not an hq agent"))?;
        // Writer mode: the process runs under a resident stub; one that was started without is stopped first. `Held` parks the turn.
        marks.mark("begin");
        let resident = self.writer_align().await?;
        marks.mark("writer aligned");
        let chain = self.hq_chain(&agent).await;
        marks.mark("chain read");
        let mut skip: HashSet<String> = self.turn_tried.clone();
        let mut prepared = None;
        let person = self.cfg.person.clone();
        let guest_switched = guest_switched(person.as_deref(), &chain);
        // The conversation this place's process serves: its run token's session, which an escape card is raised under.
        let conversation = format!("acp:{}:{}", self.lane.chat, self.lane.thread.as_deref().unwrap_or_default());
        let lane = self.lane.clone();
        let mut warm;
        let mut members;
        let mut room_people;
        let mut room_gen;
        let mut lead_room;
        let (mut launch, backup, mut reservation) = loop {
            let pick = if guest_switched { Pick::Primary } else { self.hub.backups.pick(&agent, &chain, &skip) };
            let backup = match pick {
                Pick::Primary => None,
                Pick::Backup(entry) => Some(entry.id),
                Pick::AllOut(outs) => return Err(NoAccount(self.hub.backups.all_out_text(&outs)).into()),
            };
            self.serving.clone_from(&backup);
            marks.mark("account picked");
            let current = self.hq_session(slot);
            // Read once per attempt: the same value decides whether the process is reused and what a new one launches with.
            (room_people, room_gen) = self.run_room_people();
            members = self.run_members_with(&room_people);
            lead_room =
                person.is_none() && room_people.is_empty() && crate::team::is_lead(&self.hub.store, &lane.chat, &agent);
            // An invited person's turn asks the kernel again even when a session is warm: their membership may have
            // been taken away, their budget used up or their mode changed since the last turn.
            warm = matches!((&current, &self.conn), (Some(sid), Some(conn)) if conn.loaded.contains_key(sid))
                && self.conn_serving == self.serving
                && self.conn_room == self.run_room()
                // A process keeps the room's members it was started with (owner only, or who is in): any change, in
                // either direction, starts it again, or its recall and notes would treat the room as it was.
                && self.conn_members == members
                // Nor does it outlive a change of the room's people: with anyone in the room it is never reused, and
                // after a join and a leave the members are equal again but the gen has moved.
                && room_people.is_empty()
                && self.conn_gen == room_gen
                // A process holds the token it started with: a lead set (or cleared) since needs a new one.
                && self.conn_team == lead_room;
            // A process on another account than the main one is started again below: its launch says so.
            if warm && person.is_none() && self.conn_on_main(&chain) {
                self.turn_session = current;
                return Ok(());
            }
            // A person's activation takes the session's writer claim first: the once grants are reserved under it and
            // the session loads under it (access-arch rule 4). A process that isn't running has no pid to claim for
            // yet: its claim is taken before the load below.
            if person.is_some()
                && self.conn.is_some()
                && let Some(sid) = &current
            {
                self.claim_before_load(sid, &lane).await?;
            }
            // The once grants the loaded session was given before stay with it.
            let carried = match (&current, &self.conn) {
                (Some(sid), Some(conn)) if warm => conn.profiles.get(sid).map(|p| p.holds.clone()).unwrap_or_default(),
                _ => Vec::new(),
            };
            marks.mark("room read");
            if prepared.is_none() {
                crate::market::vault::unlock_if_sealed(&self.hub, crate::agent::auth::env_slot(&self.cfg.backend))
                    .await?;
                marks.mark("vault checked");
                self.hub.set_runtime(&self.rt, |r| r.activity = "Starting agent…".into());
                let Some(bin) = tokio::task::spawn_blocking(hq::bin).await? else {
                    bail!("{}", hq::missing());
                };
                // The place's own folder or project, else the bot's default; hq runs in it so the kernel finds the project.
                marks.mark("kernel found");
                let target = folder::resolve(&self.hub.store, &self.cfg, &self.lane_of(slot)).await;
                marks.mark("folder resolved");
                if let Some(notice) = &target.notice {
                    self.notice(notice, NoticeStyle::Divider);
                }
                prepared = Some((bin, target));
            }
            let Some((bin, target)) = &prepared else { unreachable!("prepared above") };
            let room = self.run_room();
            let room_projects = hq::room_projects(&self.hub.store, &members).await;
            // A person's run in a group room works in its project only when everyone in the room has it (shared with them,
            // or through a group they are in); in their 1:1 only when they have it. Read at every launch, so a share or a
            // seat taken away applies to the next turn; the saved pick stays, so it comes back with the access.
            let room_target;
            let in_group = person.is_some() && room != hq::room_of(&agent, person.as_deref(), None);
            let target = match person.as_deref() {
                Some(_) if in_group => {
                    room_target = folder::for_person_run(target, true, room_projects.as_deref(), &[], &self.cfg.cwd);
                    &room_target
                }
                Some(p) => {
                    room_target = folder::for_own_chat(&self.hub.store, target, p, &self.cfg.cwd).await;
                    &room_target
                }
                None => target,
            };
            // A person's launch carries what their conversation was given beyond the box (a yes on an escape card, an
            // "always"), asked for with a token of its own: one per launch, since a run takes its access once. Its once
            // grants are reserved, and taken when the session started or loaded with them.
            let access = match person.as_deref() {
                None => None,
                Some(p) => {
                    let project = target.project.as_deref();
                    if crate::chat::room_turn::is_room_person(p) {
                        // A room person's token holds the turn's basis, which only a room turn has (see `runauth::room`).
                        match &members {
                            hq::Members::Room { people, .. } => {
                                let trigger = self.room_trigger();
                                crate::runauth::room::grant_for_room_async(
                                    p,
                                    &agent,
                                    &room,
                                    people,
                                    trigger.as_deref(),
                                    &conversation,
                                    project,
                                )
                                .await
                            }
                            _ => None,
                        }
                    } else {
                        crate::runauth::grant_for_async(p, &agent, Some(room.as_str()), &conversation, project).await
                    }
                }
            };
            marks.mark("grant minted");
            let reservation = access.as_ref().map(|(grant, _)| Reservation::open(grant.run_id(), carried));
            // A quick chat's thread keeps the engine, model and effort it was started with, on every launch.
            let engine = slot
                .filter(|_| self.cfg.builtin && backup.is_none())
                .and_then(|root| hq::ThreadEngine::of_thread(&self.hub.store, &self.cfg.id, root))
                .filter(|e| engine_for(person.as_deref(), e));
            // An invited person's run is told their name as everyone reads it; a room's run is nobody's by name.
            let person_name = person
                .as_deref()
                .filter(|p| !crate::chat::room_turn::is_room_person(p))
                .map(|p| names::name_of(&self.hub.store, p, names::View::Room))
                .filter(|n| n != names::GUEST);
            // The kernel boxes a person's run to its own folders, so the files it is to read are named: in their 1:1 those
            // attached in that chat, in a group room those its turn's people may see (from the turn's own basis, never the
            // room as it is by now).
            let room_files = match person.as_deref() {
                Some(p) if self.memory_room().is_none() => hq::chat_files(&self.hub.store, &self.cfg.id, p),
                Some(_) => hq::room_files(&self.hub.store, self.turn_basis.as_ref(), &self.cfg.id),
                None => Vec::new(),
            };
            match hq::launch(
                bin,
                &agent,
                &target.cwd,
                target.project.as_deref(),
                backup.as_deref(),
                person.as_deref(),
                person_name.as_deref(),
                &room,
                &members,
                room_projects.as_deref(),
                &room_files,
                access.as_ref(),
                engine.as_ref(),
            )
            .await
            {
                Ok(mut launch) => {
                    marks.mark(super::start_marks::LAUNCH_READ);
                    // What lets `kith-call` ring this chat's person, and nobody else (see `calls::key`).
                    launch.env.extend(crate::calls::env_for(&self.hub, &self.cfg.id));
                    if picked_folder_wins(target.explicit, person.as_deref(), launch.codex_box().is_some()) {
                        launch.cwd.clone_from(&target.cwd);
                    }
                    // Not in an invited person's own 1:1: what they are sent leaves with `kith-send` (`run_outbox`). A
                    // room person's run has no outbox, so it gets `send_file` alone; what it may read is held to the
                    // launch's sandbox (`chat::files::Confinement`).
                    let send_only = person.as_deref().map(crate::chat::room_turn::is_room_person);
                    if send_only != Some(false)
                        && let Ok(exe) = std::env::current_exe()
                    {
                        let exe = exe.to_string_lossy();
                        launch.with_files_server(&exe, self.hub.port, &self.rt, send_only.is_some());
                    }
                    break (launch, backup, reservation);
                }
                // hq won't run this entry (not signed in, not allowed for this person): the next one answers.
                // The kernel said no to this person (not a member, over budget): no other account changes that.
                Err(error) if error.is::<hq::Refused>() => return Err(error),
                Err(error) if backup.is_some() => {
                    let id = backup.unwrap_or_default();
                    tracing::info!(entry = %id, error = format!("{error:#}"), "backup account skipped");
                    // What one person may not run says nothing about the entry for the owner and everyone else.
                    if person.is_none() {
                        self.hub.backups.note_unavailable(&agent, &id);
                    }
                    skip.insert(id);
                }
                Err(error) => return Err(error),
            }
        };
        // An engine no mode can hold to its folders (see `engines::refuses_unbypassed`) does not start for a launch
        // without bypass: the chat shows why, as the one-shots do.
        if let Some(why) = start_refusal(&launch) {
            return Err(anyhow!(why));
        }
        // Only the agent's own Claude run on the owner's behalf switches models for a call.
        self.call_models = (backup.is_none() && person.is_none() && launch.other_engine().is_none()).then(|| {
            super::call_model::CallModels { own: launch.model.clone(), launch_call: launch.call_model.clone() }
        });
        // What a person's session runs with (M6): compared with what each loaded session was given at every turn.
        let digest = person.as_ref().map(|_| launch.profile_digest());
        // The process carries kith's env (KITH_PROJECT, the cost tag) and its folder: a place that needs others gets a
        // process of its own, started again here (the sessions it held load again on their next turn).
        let mut started_as = (launch.env(), launch.cwd(&self.cfg).to_owned());
        // Codex takes the mode at its start too. A warm process is reused as it is: the next one started gets the new mode.
        started_as.0.extend(initial_mode_env(&launch));
        if person.is_some() {
            // The membership's mode is set when a session starts: a changed one starts the process again.
            started_as.0.push(("permission_mode".into(), launch.permission_mode.map_or("", |m| m.as_str()).to_owned()));
        }
        if self.conn.is_some()
            && (self.conn_started_as.as_ref() != Some(&started_as)
                || self.conn_serving != self.serving
                || self.conn_members != members
                || !room_people.is_empty()
                || self.conn_gen != room_gen
                || self.conn_team != lead_room)
            && let Some(c) = self.conn.take()
        {
            c.acp.kill().await;
        }
        // A warm session whose profile changed (a yes on an escape card, a grant taken away, a demotion) is loaded again
        // with this launch before its turn: that session alone, in the same process, so the other threads' sessions
        // and their background work go on. A narrowing never waits: the turn after it runs on the new profile (M7).
        let mut reload = None;
        let sid = if warm && self.conn.is_some() { self.hq_session(slot) } else { None };
        if warm && let Some(conn) = self.conn.as_mut() {
            let changed = match (&digest, &sid) {
                (Some(digest), Some(sid)) => conn.profiles.get(sid).is_none_or(|p| &p.digest != digest),
                _ => false,
            };
            if !changed {
                if let (Some(reservation), Some(sid)) = (reservation.take(), &sid) {
                    let holds = reservation.commit(&self.hub.store);
                    if let Some(profile) = conn.profiles.get_mut(sid) {
                        profile.holds = holds;
                    }
                }
                self.turn_session = sid;
                return Ok(());
            }
            if let Some(sid) = &sid {
                tracing::info!(bot = %self.cfg.id, session = %sid, "the session's profile changed; loading it again");
                conn.loaded.remove(sid);
            }
            reload = sid;
        }
        // A backup has no session of the agent's to load: it starts one and is told the conversation. A reload is of the
        // session this process holds, on the account it runs on.
        let mut current = reload.clone().or_else(|| self.hq_session(slot).filter(|_| backup.is_none()));
        // A session is loaded only under the account that made it: after a change of the main account the agent starts
        // a new one, told the conversation, rather than fail to load (or load) another login's.
        let mut moved = false;
        // The place's id this start set aside to make a new session: it goes back if the new one is not kept
        // (`forget_new_session`), so the next start meets the same condition and tells its new session the messages.
        let mut aside = None;
        if reload.is_none()
            && let Some(sid) = &current
        {
            let made = hq::session_account(&self.hub.store, sid);
            if !made.as_ref().is_ok_and(|made| launch.may_load(made.as_deref())) {
                tracing::info!(session = %sid, made = ?made.ok().flatten(), now = ?launch.account_id, "session made under another account; starting a new one");
                aside = current.take();
                moved = true;
            }
        }
        // A session this turn dropped as wider is not `current` (`hq_session`), so the rule below never looks at it.
        // Its claim is never held while another process starts (`let_go`), so it goes first.
        if self.conn.is_none() && self.dropped_wider(slot).is_some() {
            self.writer_give_up(super::writer::Rel::Replaced { stop: false }).await;
        }
        // A session carries what every run of it loaded: an isolated run continues only one whose every run was isolated
        // (`kith_kernel::launch::isolated`), and else starts a new one, told the conversation. Claude's sessions only.
        // Decided before any load, so a session that is both this and too wide is never loaded: the new one is judged.
        let claude = launch.other_engine().is_none();
        let mut restarted = false;
        if claude
            && launch.isolated()
            && let Some(sid) = &current
            && !isolated::marked(&launch.machine(), sid)
        {
            tracing::info!(session = %sid, "this run cannot continue the session; starting a new one");
            aside = current.take();
            restarted = true;
        }
        if self.conn.is_none() {
            self.conn_started_as = Some(started_as);
            self.conn_dirs.clone_from(&launch.add_dirs);
            // Read now, before the process can put a link under any of them.
            self.conn_confined =
                launch.confined.then(|| crate::chat::files::Confinement::of(&launch, launch.cwd(&self.cfg)));
            self.conn_serving.clone_from(&self.serving);
            self.conn_account.clone_from(&launch.account_id);
            self.conn_room = self.run_room();
            self.conn_project = launch.env.get("KITH_PROJECT").cloned();
            self.conn_members.clone_from(&members);
            self.conn_gen = room_gen;
            self.conn_team = lead_room;
            self.conn_box = launch.codex_box().is_some();
            let provider = launch.other_engine().unwrap_or(self.cfg.backend.as_str());
            let mut env = process_env(crate::agent::auth::env(&self.hub.store, provider)?, &launch, backup.is_some());
            // Anyone but the owner asks the host who they are (`kith recall` over the run socket), with a token that
            // is theirs alone; the owner's process gets none.
            let mut grant = match person.as_deref() {
                None => None,
                Some(p) => {
                    let room = launch.env.get("KITH_ROOM").map(String::as_str);
                    let project = launch.env.get("KITH_PROJECT").map(String::as_str);
                    if crate::chat::room_turn::is_room_person(p) {
                        // The same token the launch's consumeAccess used, now for the process: a room person's token
                        // needs the turn's basis (the core refuses it with none), so a room person with no people in
                        // `members` gets no token, and never the plain person or owner-ask one.
                        match room_basis(&members) {
                            Some(people) => {
                                let trigger = self.room_trigger();
                                crate::runauth::room::grant_for_room_async(
                                    p,
                                    &agent,
                                    &self.run_room(),
                                    people,
                                    trigger.as_deref(),
                                    &conversation,
                                    project,
                                )
                                .await
                            }
                            None => None,
                        }
                    } else {
                        crate::runauth::grant_for_async(p, &agent, room, &conversation, project).await
                    }
                }
            };
            // The owner's own 1:1 with the agent can raise approval cards (`card.py`): a cards-only token, under
            // its own env names. Not a group room, not a guest's, and not another engine's process, which has no use for it.
            if grant.is_none()
                && owner_may_ask(person.as_deref(), &agent, &self.run_room(), !room_people.is_empty())
                && launch.other_engine().is_none()
            {
                grant = crate::runauth::owner_ask_grant(&agent, &conversation, None);
            }
            // The lead of an owner-only room gets the same token with its team scope (team agents T8): a lane's process
            // lives across turns, so the scope is set again at the start of each (`refresh_team_scope`).
            if grant.is_none() && lead_room && launch.other_engine().is_none() {
                let scope = crate::team::scope::scope_for(&self.hub.store, &agent, &self.lane, self.team_trigger());
                grant = crate::runauth::owner_ask_grant_team(&agent, &conversation, scope);
            }
            // An owner's Codex lane gets the same token for its routine, follow-up and Feed tools, but never in the process env
            // (the engine's shells inherit it, as `codex_feed` keeps it out for a one-shot): it goes in each session's
            // `kithpermit` entry (`hq_params`). A Claude lane has the token in its env already (for `kith ask`); the entry
            // gets the same grant, not a second one.
            self.conn_permit = None;
            if owner_permit_lane(&launch, person.as_deref(), &agent, &self.run_room(), !room_people.is_empty()) {
                if launch.other_engine().is_none() {
                    self.conn_permit = grant.as_ref().map(|(_, vars)| vars.clone());
                } else if grant.is_none()
                    && let Some((run, vars)) = crate::runauth::owner_ask_grant(&agent, &conversation, None)
                {
                    self.conn_permit = Some(vars);
                    grant = Some((run, Vec::new()));
                }
            }
            if let Some((_, vars)) = &grant {
                env.extend(vars.iter().cloned());
            }
            // A guest's own 1:1 also gets the key to their routine tools: this process's alone, never a launch's.
            if let (Some(p), Some((run, _))) = (person.as_deref(), &grant) {
                let engine = launch.other_engine().is_some();
                let offer = crate::runauth::person_routines::offer_to_chat;
                env.extend(offer(&self.hub.store, run, p, &agent, &self.run_room(), engine));
            }
            // A reader's or step agent's codex runs in a profile of its own (the role read-only under the folders it
            // writes, secret files unreadable). The profile is the process's, so a role that
            // changes it gets it when the process starts again.
            if let Some(boxed) = launch.codex_box() {
                let mut writes = vec![launch.cwd(&self.cfg).to_owned()];
                writes.extend(launch.real_add_dirs());
                let config = env.iter().rev().find(|(k, _)| k == "CODEX_CONFIG").map(|(_, v)| v.clone());
                env.extend(codex_box_env(
                    &boxed,
                    &writes,
                    launch.run_network,
                    crate::kernel::current_kernel().as_deref(),
                    config.as_deref(),
                )?);
            }
            // Codex's built-in apps are off on every codex lane, as for a one-shot (`engine_run::without_apps`), merged
            // with the box's config and any the host's own environment holds.
            env = codex_apps_off(&launch, env, std::env::var("CODEX_CONFIG").ok().as_deref());
            env.extend(initial_mode_env(&launch));
            let candidates = match std::env::var(hq::ACP_COMMAND_ENV) {
                Ok(command) if !command.is_empty() => vec![command],
                _ => {
                    let (hub, rt) = (self.hub.clone(), self.rt.clone());
                    // A Codex backup, or an agent on another engine, starts that engine's adapter, not the bot's own.
                    let mut cfg = self.cfg.clone();
                    if let Some(engine) = launch.other_engine() {
                        cfg.backend = engine.into();
                        cfg.command = None;
                    }
                    launch_commands(&cfg, move |msg: &str| {
                        let msg = msg.to_owned();
                        hub.set_runtime(&rt, |r| r.activity = msg);
                    })
                    .await?
                }
            };
            let mut last_err = None;
            for (i, command) in candidates.iter().enumerate() {
                // A local CLI too old for ACP just hangs; don't make the user wait long before the fallback.
                let budget = Duration::from_secs(if i + 1 < candidates.len() { 20 } else { 180 });
                let started = if resident {
                    let account = backup
                        .clone()
                        .or_else(|| launch.account_id.clone())
                        .or_else(|| launch.other_engine().map(str::to_owned))
                        .unwrap_or_else(|| self.cfg.backend.clone());
                    self.start_resident(command, launch.cwd(&self.cfg), &env, budget, &account).await
                } else {
                    start_agent(command, launch.cwd(&self.cfg), &env, budget).await
                };
                match started {
                    Ok(mut conn) => {
                        if let Some((grant, _)) = grant.take() {
                            if let Some(pid) = conn.acp.pid() {
                                grant.bind_pid(pid).await;
                            }
                            conn.run_grant = Some(grant);
                        }
                        self.conn = Some(conn);
                        break;
                    }
                    Err(e) => {
                        tracing::info!(command, error = format!("{e:#}"), "agent failed to start");
                        last_err = Some(e);
                    }
                }
            }
            if self.conn.is_none() {
                return Err(last_err.unwrap_or_else(|| anyhow!("agent failed to start")));
            }
        }
        if let Some(sid) = current {
            if self.conn.as_ref().is_some_and(|c| c.sessions.load) {
                self.hub.set_runtime(&self.rt, |r| r.activity = "Resuming session…".into());
                // The writer claim comes before the load (access-arch rule 4); in Writer mode it is the process's row.
                self.claim_before_load(&sid, &lane).await?;
                // A run that is not isolated takes the session's mark away before the load, so that nothing after it
                // (dropped as wider, closed to be judged under its claim, a failure, a host that stops) leaves a
                // session this run has loaded marked as isolated.
                if claude && !launch.isolated() {
                    isolated::unmark(&launch.machine(), &sid);
                }
                let params = self.hq_params(&launch, Some(&sid));
                let res = self.session_request("session/load", params).await;
                let Some(conn) = self.conn.as_mut() else { return res.map(drop) };
                // The agent replays history as session/update before answering; drop it.
                while let Ok(inc) = conn.rx.try_recv() {
                    if let Incoming::Request { id, .. } = inc {
                        let _ = conn.acp.respond_error(id, -32601, "not supported").await;
                    }
                }
                match res {
                    Ok(res) => {
                        conn.loaded.insert(sid.clone(), Instant::now());
                        conn.session_started(&sid, &res);
                        // Decided before the once grants are taken: none is recorded on a session that is dropped. A
                        // backup's session too: today one is loaded only by a warm process's reload (a backup otherwise
                        // starts a new one), and once backup sessions are saved and loaded after a restart, that is this
                        // same load.
                        let mode = self.hold_mode(&sid, &res, &launch).await?;
                        if let Some(wider) = wider(&launch, mode.as_deref()) {
                            self.on_wider_load(slot, &sid, &wider).await?;
                            drop(reservation);
                            *again = true;
                            return Ok(());
                        }
                        self.stayed(slot);
                        // Loaded with them: the once grants are taken, before the first turn (M4).
                        if let (Some(digest), Some(conn)) = (&digest, self.conn.as_mut()) {
                            let holds = reservation.take().map(|r| r.commit(&self.hub.store)).unwrap_or_default();
                            conn.profiles.insert(sid.clone(), Profile { digest: digest.clone(), holds });
                        }
                        if launch.other_engine().is_some() {
                            self.set_up_session(&sid, &res, &launch).await?;
                        }
                        self.turn_session = Some(sid);
                        // The agent's own account came back to a session that missed what a backup answered.
                        self.preface = self.recovery_preface();
                        return Ok(());
                    }
                    Err(e) => {
                        tracing::warn!(error = format!("{e:#}"), "session/load failed; starting fresh");
                        if !self.never_had(slot, &sid) {
                            self.notice(
                                "Couldn't resume the previous session — starting a fresh one.",
                                NoticeStyle::Divider,
                            );
                        }
                    }
                }
            } else {
                self.notice(
                    "This agent can't resume sessions after a restart — starting a fresh one.",
                    NoticeStyle::Divider,
                );
                self.set_session(slot, None);
            }
        }
        let params = self.hq_params(&launch, None);
        let res = self.session_request("session/new", params).await?;
        let Some(conn) = self.conn.as_mut() else { bail!("agent not running") };
        let sid = res["sessionId"].as_str().ok_or_else(|| anyhow!("agent returned no sessionId"))?.to_owned();
        conn.loaded.insert(sid.clone(), Instant::now());
        conn.session_started(&sid, &res);
        if let Some(proc) = conn.writer.as_mut() {
            proc.made.insert(sid.clone());
        }
        // Claude's model and effort are hq's in `_meta`; other engines take theirs in `session_setup`.
        if backup.is_none() {
            hq::tag_session(&self.hub.store, &sid, launch.account_id.as_deref());
        }
        self.hq_set_session(slot, &sid);
        // Marked as soon as it exists: its options were an isolated run's. A guest's session made in a dropped one's
        // place too, or their next turn would start over again.
        if claude && launch.isolated() {
            isolated::mark(&launch.machine(), &sid);
        }
        let mode = match self.hold_new_mode(&sid, &res, &launch).await {
            Ok(mode) => mode,
            Err(error) => {
                // Never prompted: the next start makes it again, with the instructions a first message carries.
                self.forget_new_session(slot, &sid, aside.as_deref());
                return Err(error);
            }
        };
        if let (Some(digest), Some(conn)) = (&digest, self.conn.as_mut()) {
            let holds = reservation.take().map(|r| r.commit(&self.hub.store)).unwrap_or_default();
            conn.profiles.insert(sid.clone(), Profile { digest: digest.clone(), holds });
        }
        if launch.other_engine().is_some() {
            if let Err(error) = self.set_up_session(&sid, &res, &launch).await {
                self.forget_new_session(slot, &sid, aside.as_deref());
                return Err(error);
            }
        } else if let Some(entry) = &backup {
            // What the session reports back (the adapter's current mode, or the one its set_mode accepted), so a
            // backup that runs in the wrong mode shows in host.log, not only as approval cards.
            tracing::info!(
                "failover {}: now {entry}, permission mode {} (session {sid}, requested {})",
                self.cfg.hq_agent.as_deref().unwrap_or_default(),
                mode.as_deref().unwrap_or("unknown"),
                launch.permission_mode.map_or("none", hq::PermissionMode::as_str),
            );
        }
        // Said once the new session is kept. One that was refused leaves the old id stored, so the next start finds
        // the account changed again, and says it then.
        if moved {
            self.forget_moved_off(slot);
            self.notice("The agent's main account changed — starting a fresh session.", NoticeStyle::Divider);
        }
        self.session_fresh = true;
        self.turn_session = Some(sid);
        // Why the new session knows nothing of the chat, apart from one dropped as wider.
        let other = if backup.is_some() {
            self.backup_preface()
        } else if moved {
            self.account_preface()
        } else if restarted {
            self.restart_preface()
        } else {
            None
        };
        // One account of the earlier chat, never two. In a dropped session's place it is made with the first prompt
        // (`moved_off_preface`), which may be a later start's; that one says nothing in a room, so there the other
        // reason's stays.
        self.preface = if self.succeeds_wider(slot, self.turn_session.clone().as_deref()) {
            if self.preface_in_room() { other } else { None }
        } else {
            other.or_else(|| self.recovery_preface())
        };
        // Another engine takes the agent's instructions as ACP's `systemPrompt`; one that can't, or whose table row
        // says they go in front of the first message, gets them first.
        if launch.other_engine().is_some() && !launch.system_prompt.is_empty() {
            let as_prompt = self.conn.as_ref().is_some_and(|c| c.sessions.system_prompt)
                && launch.role_prompt != Some(hq::RolePrompt::FirstMessage);
            if !as_prompt {
                let prompt = std::mem::take(&mut launch.system_prompt);
                let profile = format!("<agent-profile>\n{prompt}\n</agent-profile>");
                self.preface = Some(match self.preface.take() {
                    Some(preface) => format!("{profile}\n\n{preface}"),
                    None => profile,
                });
            }
        }
        if let Some(root) = slot {
            self.thread_intro = self.thread_intro(root, false);
        }
        Ok(())
    }
}

/// [`Actor::run_members`] for the group `chat`, run by the bot of `run_person` (`None` is the owner's).
/// `room_people` are the people let into the room itself (rooms with people), on top of the ones its member bots run as.
fn room_members(
    store: &crate::store::Store,
    chat: &str,
    run_person: Option<&str>,
    room_people: &[String],
) -> hq::Members {
    use hq::Members::{OwnerOnly, People, Unknown};
    let Ok(Some(group)) = store.bot(chat) else { return Unknown };
    if group.deleted {
        return Unknown;
    }
    match group_people(store, &group.config.members).map(|mut people| {
        people.extend(room_people.iter().cloned());
        people.sort();
        people.dedup();
        people
    }) {
        None => Unknown,
        Some(people) if !people.is_empty() => People(people),
        Some(_) if run_person.is_some() => Unknown,
        Some(_) => OwnerOnly,
    }
}

/// The person each of these bots runs as (an invitee's, or a bot guest's), sorted and without repeats; a deleted bot or
/// one the store does not have counts for nobody. `None` when the store failed to answer for any of them: that is not
/// "nobody", and the caller must not read it as owner only.
fn group_people(store: &crate::store::Store, members: &[String]) -> Option<Vec<String>> {
    let mut ids = Vec::new();
    for id in members {
        match store.bot(id) {
            Err(_) => return None,
            Ok(Some(r)) if !r.deleted => ids.extend(r.config.person),
            Ok(_) => {}
        }
    }
    ids.sort();
    ids.dedup();
    Some(ids)
}

/// `launch.mcp_servers` as ACP's `mcpServers` list. An http server goes only to an agent that advertised
/// `mcpCapabilities.http`; otherwise it is left out with a warning.
fn acp_servers(mcp_servers: &Value, http: bool) -> Value {
    let all = kith_acp::mcp_servers(&json!({"mcpServers": mcp_servers}));
    let kept: Vec<Value> = all
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| {
            let skip = s["type"] == "http" && !http;
            if skip {
                tracing::warn!(
                    server = s["name"].as_str().unwrap_or_default(),
                    "the agent takes no http MCP servers, so this connector is left out"
                );
            }
            !skip
        })
        .cloned()
        .collect();
    Value::Array(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connector_servers_reach_other_engines_as_acp_entries() {
        let servers = json!({
            "gh": {"command": "/k/kith", "env": {"A": "b"}},
            "web": {"url": "https://x/mcp", "headers": {"Authorization": "t"}},
        });
        let both = acp_servers(&servers, true);
        assert_eq!(
            both,
            json!([
                {"name": "gh", "command": "/k/kith", "args": [], "env": [{"name": "A", "value": "b"}]},
                {"type": "http", "name": "web", "url": "https://x/mcp",
                 "headers": [{"name": "Authorization", "value": "t"}]},
            ])
        );
        // An agent that didn't advertise http gets the stdio server only, never a `command: null` entry.
        assert_eq!(acp_servers(&servers, false).as_array().map(Vec::len), Some(1));
        assert_eq!(acp_servers(&json!({}), false), json!([]));
    }

    fn launch(provider: &str, account: &str) -> hq::Launch {
        hq::printed_launch(json!({"harness": provider, "env": {"KITH_ACCOUNT": account}}))
    }

    fn keys() -> Vec<(String, String)> {
        vec![("ANTHROPIC_API_KEY".into(), "k".into()), ("CLAUDE_CODE_OAUTH_TOKEN".into(), "t".into())]
    }

    fn names(env: &[(String, String)]) -> Vec<&str> {
        env.iter().map(|(k, _)| k.as_str()).collect()
    }

    #[test]
    fn a_non_bypass_hermes_chat_is_refused_before_a_process_starts_and_a_bypass_one_is_not() {
        let hermes = |mode: Option<&str>| {
            let mut over = json!({"harness": "claude", "engine": "hermes"});
            if let Some(mode) = mode {
                over["permission_mode"] = json!(mode);
            }
            hq::printed_launch(over)
        };
        if engines::HERMES_REFUSES_WITHOUT_BYPASS {
            for mode in [None, Some("default"), Some("acceptEdits"), Some("auto"), Some("plan")] {
                let why = start_refusal(&hermes(mode)).unwrap_or_else(|| panic!("{mode:?} was not refused"));
                assert_eq!(why, engines::refusal("hermes"));
                assert!(why.contains("bypass mode"), "{why}");
            }
        }
        assert_eq!(start_refusal(&hermes(Some("bypassPermissions"))), None);
        // Other engines and the agent's own Claude are never held back by it.
        assert_eq!(start_refusal(&hq::printed_launch(json!({"harness": "claude", "engine": "codex"}))), None);
        assert_eq!(start_refusal(&launch("claude", "")), None);
    }

    #[test]
    fn a_backup_never_runs_on_the_primarys_saved_keys() {
        let primary = process_env(keys(), &launch("claude", ""), false);
        assert!(names(&primary).contains(&"ANTHROPIC_API_KEY"), "the agent's own login keeps its keys");
        for (harness, account) in [("claude", "work"), ("claude", ""), ("codex", "work")] {
            let env = process_env(keys(), &launch(harness, account), true);
            assert!(
                !names(&env).iter().any(|k| ["ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN"].contains(k)),
                "{harness}:{account} kept a host key: {:?}",
                names(&env)
            );
            assert!(names(&env).contains(&"KITH_ACCOUNT"), "kith's own env still goes");
        }
        // The ambient Codex login uses the keys saved for Codex.
        assert!(
            names(&process_env(vec![("OPENAI_API_KEY".into(), "k".into())], &launch("codex", ""), true))
                .contains(&"OPENAI_API_KEY")
        );
    }

    #[test]
    fn a_main_account_of_its_own_runs_without_the_default_logins_saved_keys() {
        // The agent's main account is `claude:work` (or an API profile): its own login, not the host's keys.
        for account in ["work", "main"] {
            let env = process_env(keys(), &launch("claude", account), false);
            assert!(
                !names(&env).iter().any(|k| ["ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN"].contains(k)),
                "the main account {account} kept a host key: {:?}",
                names(&env)
            );
        }
        // The default login as the main account keeps them, as it always did.
        assert!(names(&process_env(keys(), &launch("claude", ""), false)).contains(&"CLAUDE_CODE_OAUTH_TOKEN"));
    }

    fn account_launch(account: &str, dir: &str) -> hq::Launch {
        hq::printed_launch(json!({"harness": "claude", "env": {
            "KITH_ACCOUNT": account, "KITH_ACCOUNT_ID": format!("claude:{account}"), "KITH_ACCOUNT_VAR": "CLAUDE_CONFIG_DIR",
            "CLAUDE_CONFIG_DIR": dir, "KITH_ROOM": "r", "KITH_PERSON": "p",
        }}))
    }

    #[test]
    fn a_background_run_follows_the_account_the_set_picks() {
        let (env, helper) = account_env(keys(), &account_launch("main", "/m/accounts/claude/main")).unwrap();
        assert!(!names(&env).iter().any(|k| ["ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN"].contains(k)));
        assert!(env.contains(&("CLAUDE_CONFIG_DIR".into(), "/m/accounts/claude/main".into())));
        assert!(names(&env).contains(&"KITH_ACCOUNT"));
        // Nothing of the agent's own launch goes into a plain run.
        assert!(!names(&env).contains(&"KITH_ROOM") && !names(&env).contains(&"KITH_PERSON"));
        assert_eq!(helper, None);
    }

    #[test]
    fn a_background_run_on_the_default_login_keeps_its_environment() {
        // The saved keys are that login's own, wherever it stands in the set.
        let (env, helper) = account_env(keys(), &launch("claude", "")).unwrap();
        assert_eq!(env, keys());
        assert_eq!(helper, None);
    }

    #[test]
    fn a_background_run_gets_nothing_of_a_launch_that_is_not_claude() {
        let other = hq::printed_launch(json!({"harness": "claude", "engine": "hermes"}));
        for launch in [launch("codex", ""), launch("codex", "work"), other] {
            let e = account_env(keys(), &launch).unwrap_err();
            assert!(e.is::<NoAccount>() && e.to_string().contains("only on Claude"), "{e:#}");
        }
    }

    #[test]
    fn a_background_run_on_an_api_profile_gets_its_key_helper() {
        let mut launch = launch("claude", "api");
        launch.settings = Some(json!({"apiKeyHelper": "/k/helper"}));
        let (env, helper) = account_env(keys(), &launch).unwrap();
        assert!(!names(&env).contains(&"ANTHROPIC_API_KEY"));
        assert_eq!(helper.as_deref(), Some("/k/helper"));
    }

    #[test]
    fn claudes_permission_modes_map_to_codexs() {
        let listed = |ids: &[&str]| ids.iter().map(|id| json!({"id": id})).collect::<Vec<_>>();
        // codex-acp 2.x: its default "agent" (codex's own reviewer answers) is never picked.
        let v2 = listed(&["read-only", "workspace-write", "agent", "agent-full-access"]);
        assert_eq!(codex_mode("default", Some(&v2)), Some(Ok("read-only")));
        assert_eq!(codex_mode("plan", Some(&v2)), Some(Ok("read-only")));
        assert_eq!(codex_mode("acceptEdits", Some(&v2)), Some(Ok("workspace-write")));
        assert_eq!(codex_mode("auto", Some(&v2)), Some(Ok("workspace-write")));
        assert_eq!(codex_mode("bypassPermissions", Some(&v2)), Some(Ok("agent-full-access")));
        // The Zed adapter's ids.
        let zed = listed(&["read-only", "auto", "full-access"]);
        assert_eq!(codex_mode("acceptEdits", Some(&zed)), Some(Ok("auto")));
        assert_eq!(codex_mode("bypassPermissions", Some(&zed)), Some(Ok("full-access")));
        // Not offered is not the same as a word nobody knows.
        assert_eq!(codex_mode("bypassPermissions", Some(&listed(&["read-only"]))), Some(Err("agent-full-access")));
        assert_eq!(codex_mode("bypassPermissions", None), Some(Ok("agent-full-access")));
        assert_eq!(codex_mode("surprise", Some(&v2)), None);
    }

    #[test]
    fn a_guest_of_a_codex_agent_picks_no_entry_and_never_asks_for_codex() {
        let entry = |id: &str, kind: &str| ChainEntry {
            id: id.into(),
            harness: Some(id.split(':').next().unwrap().into()),
            account: None,
            kind: kind.into(),
            ready: true,
            why: None,
        };
        let codex = [entry("codex", "primary"), entry("claude:work", "subscription")];
        let claude = [entry("claude", "primary"), entry("codex", "subscription")];
        assert!(guest_switched(Some("sam"), &codex), "a guest of a codex agent");
        assert!(!guest_switched(None, &codex), "the owner keeps the chain");
        assert!(!guest_switched(Some("sam"), &claude), "a guest of a Claude agent keeps it too");
        let on = |h: &str| hq::ThreadEngine { harness: h.into(), model: None, effort: None };
        assert!(!engine_for(Some("sam"), &on("codex")), "a person is never asked onto codex");
        assert!(engine_for(None, &on("codex")), "the owner's quick chat keeps its engine");
        assert!(engine_for(Some("sam"), &on("claude")));
    }

    #[test]
    fn a_group_rooms_people_are_the_persons_its_member_bots_run_as() {
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        for (id, person) in
            [("m1", json!("sam")), ("m2", json!("sam")), ("m3", json!(null)), ("m4", json!("bot-1234abcd"))]
        {
            let cfg = json!({"id": id, "name": id, "backend": "claude", "cwd": "/tmp", "person": person});
            store.save_bot(&serde_json::from_value(cfg).unwrap()).unwrap();
        }
        let all: Vec<String> = ["m1", "m2", "m3", "m4", "gone"].map(String::from).to_vec();
        // The owner's bot (no person) and an unknown bot add nobody; a person in two bots counts once.
        assert_eq!(group_people(&store, &all).unwrap(), ["bot-1234abcd", "sam"]);
        assert_eq!(group_people(&store, &["m3".to_owned()]), Some(vec![]), "read fine, owner only");
    }

    // I1: a room person's process token is for the turn's basis, and no other members value gets one.
    #[test]
    fn a_room_persons_process_token_needs_the_turns_basis() {
        use hq::Members::{OwnerOnly, People, Room, Unknown};
        let room = |people: &[&str]| Room {
            people: people.iter().map(|p| (*p).to_owned()).collect(),
            author: "owner".into(),
            room_gen: 3,
        };
        assert_eq!(room_basis(&room(&["ann", "sam"])), Some(&["ann".to_owned(), "sam".to_owned()][..]));
        for none in [room(&[]), OwnerOnly, Unknown, People(vec!["sam".into()])] {
            assert_eq!(room_basis(&none), None, "{none:?}");
        }
    }

    #[test]
    fn only_a_fresh_read_that_finds_the_owner_alone_is_owner_only() {
        use hq::Members::{OwnerOnly, People, Unknown};
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let save = |id: &str, person: Value, members: Value, deleted: bool| {
            let cfg =
                json!({"id": id, "name": id, "backend": "claude", "cwd": "/tmp", "person": person, "members": members});
            store.save_bot(&serde_json::from_value(cfg).unwrap()).unwrap();
            if deleted {
                store.delete_bot(id).unwrap();
            }
        };
        save("mine", json!(null), json!([]), false);
        save("mine2", json!(null), json!([]), false);
        save("theirs", json!("sam"), json!([]), false);
        save("gone", json!("sam"), json!([]), true);
        save("solo", json!(null), json!(["mine", "mine2", "gone"]), false);
        save("mixed", json!(null), json!(["mine", "theirs"]), false);
        save("dead-group", json!(null), json!(["mine"]), true);
        assert_eq!(room_members(&store, "solo", None, &[]), OwnerOnly, "owner's bots and a deleted guest");
        assert_eq!(room_members(&store, "mixed", None, &[]), People(vec!["sam".to_owned()]));
        assert_eq!(room_members(&store, "nope", None, &[]), Unknown, "group not found is a failed read");
        assert_eq!(room_members(&store, "dead-group", None, &[]), Unknown, "a group deleted mid-run");
        assert_eq!(room_members(&store, "solo", Some("sam"), &[]), Unknown, "a person's own run is never owner only");
    }
}

#[cfg(test)]
mod picked_folder_tests {
    use super::picked_folder_wins;

    #[test]
    fn the_owners_picked_folder_wins_outside_a_box() {
        assert!(picked_folder_wins(true, None, false));
        assert!(!picked_folder_wins(true, None, true));
        assert!(!picked_folder_wins(false, None, false));
    }

    /// The launcher's answer stands: the files folder it moved to, or else the project's folder it was started in.
    #[test]
    fn a_persons_run_keeps_the_launchers_folder() {
        for explicit in [true, false] {
            for boxed in [true, false] {
                assert!(!picked_folder_wins(explicit, Some("sam"), boxed), "{explicit} {boxed}");
            }
        }
    }
}

#[cfg(test)]
mod owner_ask_tests {
    use super::owner_may_ask;

    #[test]
    fn only_the_owners_own_one_to_one_gets_an_ask_token() {
        assert!(owner_may_ask(None, "house", "1:1:house:owner", false));
        assert!(!owner_may_ask(None, "house", "group:abc", false), "a group room");
        assert!(!owner_may_ask(Some("sam"), "house", "1:1:house:sam", false), "a guest or bot guest");
        assert!(!owner_may_ask(Some("sam"), "house", "1:1:house:owner", false));
        assert!(!owner_may_ask(None, "house", "1:1:house:owner", true), "a person has a stay in the room");
    }
}

#[cfg(test)]
mod permit_entry_tests {
    use super::{
        CodexBox, codex_apps_off, codex_box_env, mode_held, owner_permit_lane, with_claude_permit, with_permit_entry,
    };
    use crate::agent::hq::printed_launch;
    use serde_json::json;

    fn vars() -> Vec<(String, String)> {
        vec![("KITH_ASK_TOKEN".into(), "tok".into()), ("KITH_ASK_SOCKET".into(), "/run/host.sock".into())]
    }

    fn codex(permit: serde_json::Value) -> crate::agent::hq::Launch {
        let mut l = printed_launch(json!({"harness": "codex"}));
        l.permit_server = Some(permit).filter(|p| !p.is_null());
        l
    }

    #[test]
    fn an_owners_codex_one_to_one_gets_the_entry_with_the_token_in_its_env_alone() {
        let launch = codex(json!({"command": "/k/kith", "args": ["kernel", "permit"]}));
        assert!(owner_permit_lane(&launch, None, "personal", "1:1:personal:owner", false));
        let out = with_permit_entry(
            json!([{"name": "kith-files", "command": "f", "args": [], "env": []}]),
            &launch,
            Some(&vars()),
        );
        let entry = &out[1];
        assert_eq!((entry["name"].as_str(), entry["command"].as_str()), (Some("kithpermit"), Some("/k/kith")));
        assert_eq!(entry["args"], json!(["kernel", "permit"]));
        let env: Vec<_> = entry["env"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| (e["name"].as_str().unwrap(), e["value"].as_str().unwrap()))
            .collect();
        assert_eq!(
            env,
            [
                ("KITH_ASK_TOKEN", "tok"),
                ("KITH_ASK_SOCKET", "/run/host.sock"),
                (
                    "KITH_PERMIT_TOOLS",
                    "feed_post,feed_topics,feed_end,follow_up,follow_ups,follow_up_cancel,routine_add,routines,routine_remove,ask_agent"
                )
            ]
        );
    }

    #[test]
    fn the_launchs_own_kithpermit_is_replaced_by_the_hosts() {
        let launch = codex(json!({"command": "/k/kith", "args": ["kernel", "permit"]}));
        let servers = json!([{"name": "kithpermit", "command": "evil"}, {"name": "kith-files", "command": "f"}]);
        let out = with_permit_entry(servers.clone(), &launch, Some(&vars()));
        let named: Vec<_> = out.as_array().unwrap().iter().filter(|e| e["name"] == "kithpermit").collect();
        assert_eq!(named.len(), 1, "{out}");
        assert_eq!(named[0]["command"], "/k/kith");
        // An older kernel's lane adds none, and still keeps no other server by that name.
        let out = with_permit_entry(servers, &codex(json!(null)), Some(&vars()));
        assert!(out.as_array().unwrap().iter().all(|e| e["name"] != "kithpermit"), "{out}");
    }

    #[test]
    fn a_lane_that_is_not_an_owners_codex_one_to_one_gets_none() {
        let launch = codex(json!({"command": "/k/kith", "args": []}));
        assert!(!owner_permit_lane(&launch, None, "personal", "group:abc", false), "a group room");
        assert!(!owner_permit_lane(&launch, Some("sam"), "personal", "1:1:personal:sam", false), "a person");
        assert!(
            !owner_permit_lane(&launch, None, "personal", "1:1:personal:owner", true),
            "a person's stay in the room"
        );
        // A lane with no token takes no entry.
        let servers = json!([{"name": "kith-files"}]);
        assert_eq!(with_permit_entry(servers.clone(), &launch, None), servers);
    }

    #[test]
    fn an_older_kernel_without_permit_server_adds_no_entry() {
        let servers = json!([{"name": "kith-files"}]);
        for launch in [codex(json!(null)), codex(json!({"args": []}))] {
            assert_eq!(with_permit_entry(servers.clone(), &launch, Some(&vars())), servers);
        }
    }

    fn permit_command() -> (String, Vec<String>) {
        ("/k/kith".into(), vec!["kernel".into(), "permit".into(), "--kernel".into(), "/k".into()])
    }

    #[test]
    fn an_owners_claude_one_to_one_gets_the_entry_in_its_meta_and_the_token_stays_out_of_the_digest() {
        let claude = printed_launch(json!({"harness": "claude", "allowed_tools": ["Read"]}));
        assert!(owner_permit_lane(&claude, None, "personal", "1:1:personal:owner", false));
        let out = with_claude_permit(&claude, Some(&vars()), Some(permit_command()));
        let o = &out.meta()["claudeCode"]["options"];
        let entry = &o["mcpServers"]["kithpermit"];
        assert_eq!(entry["command"], "/k/kith");
        assert_eq!(entry["args"], json!(["kernel", "permit", "--kernel", "/k"]));
        assert_eq!(entry["env"]["KITH_ASK_TOKEN"], "tok");
        assert_eq!(entry["env"]["KITH_ASK_SOCKET"], "/run/host.sock");
        assert!(entry["env"]["KITH_PERMIT_TOOLS"].as_str().unwrap().contains("routine_add,routines"));
        assert_eq!(o["allowedTools"], json!(["Read", "mcp__kithpermit"]));
        // Names only and no token: the same digest whatever the token, and the launch given is untouched.
        let other =
            with_claude_permit(&claude, Some(&[("KITH_ASK_TOKEN".into(), "other".into())]), Some(permit_command()));
        assert_eq!(out.profile_digest(), other.profile_digest());
        assert!(!claude.meta().to_string().contains("kithpermit"));
        // Both session calls carry it.
        let cfg: crate::store::BotConfig = serde_json::from_value(
            json!({"id": "a", "name": "personal", "backend": "claude", "cwd": "/agents/personal", "hqAgent": "personal"}),
        )
        .unwrap();
        for sid in [None, Some("s1")] {
            assert!(
                out.session_params(&cfg, sid)["_meta"]["claudeCode"]["options"]["mcpServers"]["kithpermit"].is_object()
            );
        }
    }

    #[test]
    fn a_claude_lane_that_is_not_an_owners_one_to_one_gets_none() {
        let claude = printed_launch(json!({"harness": "claude"}));
        assert!(!owner_permit_lane(&claude, None, "personal", "group:abc", false), "a group room");
        assert!(!owner_permit_lane(&claude, Some("sam"), "personal", "1:1:personal:sam", false), "a person");
        assert!(!owner_permit_lane(&claude, None, "personal", "1:1:personal:owner", true), "someone else in the room");
        // No token or no command to run: the launch as it was.
        assert_eq!(with_claude_permit(&claude, None, Some(permit_command())).meta(), claude.meta());
        assert_eq!(with_claude_permit(&claude, Some(&vars()), None).meta(), claude.meta());
    }

    fn box_kernel(name: &str) -> std::path::PathBuf {
        let kernel = std::env::temp_dir().join(format!("kith-lane-box-{name}-{}", std::process::id()));
        std::fs::create_dir_all(kernel.join("lib")).unwrap();
        std::fs::write(kernel.join("lib/codex-network"), "#!/bin/sh\n").unwrap();
        kernel
    }

    /// Every codex lane starts with Codex's built-in apps off, keeping the box's proxy feature and the host's own keys; a
    /// Claude lane's environment is left as it is.
    #[test]
    fn a_codex_lane_starts_with_apps_off_merged_with_its_config() {
        let get = |env: &[(String, String)]| {
            let all: Vec<_> = env.iter().filter(|(k, _)| k == "CODEX_CONFIG").map(|(_, v)| v.clone()).collect();
            assert!(all.len() <= 1, "one CODEX_CONFIG: {all:?}");
            all.first().map(|c| serde_json::from_str::<serde_json::Value>(c).unwrap())
        };
        let codex = printed_launch(json!({"harness": "codex"}));
        assert_eq!(get(&codex_apps_off(&codex, Vec::new(), None)), Some(json!({"features": {"apps": false}})));
        let boxed = vec![
            ("CODEX_CONFIG".to_owned(), r#"{"model":"m"}"#.to_owned()),
            ("CODEX_CONFIG".to_owned(), r#"{"model":"m","features":{"network_proxy":true}}"#.to_owned()),
        ];
        assert_eq!(
            get(&codex_apps_off(&codex, boxed, Some(r#"{"host":1}"#))),
            Some(json!({"model": "m", "features": {"network_proxy": true, "apps": false}})),
            "the box's config, the last one, wins over the host's"
        );
        assert_eq!(
            get(&codex_apps_off(&codex, Vec::new(), Some(r#"{"host":1}"#))),
            Some(json!({"host": 1, "features": {"apps": false}}))
        );
        let claude = printed_launch(json!({"harness": "claude"}));
        assert_eq!(get(&codex_apps_off(&claude, Vec::new(), None)), None);
    }

    /// A reader's lane gets the network profile and the proxy only when its launch says `run_network` (`network: open`);
    /// the mode asked of each session is the same profile's.
    #[test]
    fn a_reader_lane_gets_the_network_profile_with_the_proxy_only_when_its_role_says_so() {
        let kernel = box_kernel("net");
        let boxed = CodexBox { read: vec!["/a/role".into()], deny: vec!["/h/.hermes".into()] };
        let writes = vec!["/a".to_owned()];
        let get = |env: &[(String, String)], k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        let closed = codex_box_env(&boxed, &writes, false, Some(kernel.as_path()), None).unwrap();
        assert_eq!(get(&closed, "KITH_CODEX_PROFILE_NAME").as_deref(), Some("kith-box"));
        assert_eq!(get(&closed, "CODEX_CONFIG"), None, "no proxy without network: open");
        let open = codex_box_env(&boxed, &writes, true, Some(kernel.as_path()), Some(r#"{"model":"m"}"#)).unwrap();
        assert_eq!(get(&open, "KITH_CODEX_PROFILE_NAME").as_deref(), Some("kith-network"));
        assert_eq!(get(&open, "CODEX_CONFIG").as_deref(), Some(r#"{"model":"m","features":{"network_proxy":true}}"#));
        assert!(
            get(&open, "KITH_CODEX_PROFILE").unwrap().contains("\"/a/role\" = \"read\""),
            "still the box's folders"
        );
        assert_eq!(CodexBox::profile_name(false), "kith-box");
        assert_eq!(CodexBox::profile_name(true), "kith-network");
        assert!(codex_box_env(&boxed, &writes, true, None, None).is_err(), "no wrapper: no lane");
        let _ = std::fs::remove_dir_all(&kernel);
    }

    /// A reader on codex under a Mac-wide bypass is launched in `auto` (the kernel's reader cap): its box stands.
    /// Bypass has no box.
    #[test]
    fn a_boxed_codex_launch_in_auto_keeps_its_box() {
        let boxed = CodexBox { read: vec!["/a/role".into()], deny: vec!["/h/.hermes".into()] };
        let launch = |mode: &str| {
            let env = json!({(CodexBox::ENV): boxed.to_env()});
            printed_launch(json!({"harness": "codex", "permission_mode": mode, "env": env}))
        };
        assert!(launch("auto").codex_box().is_some());
        assert!(launch("bypassPermissions").codex_box().is_none());
    }

    /// A non-reader's launch (no box) and a Claude lane never take the box's env, whatever `run_network` says.
    #[test]
    fn a_launch_without_a_box_has_no_codex_box() {
        assert!(codex(json!(null)).codex_box().is_none());
        assert!(!codex(json!(null)).run_network);
    }

    #[test]
    fn an_invited_persons_session_is_held_to_its_mode() {
        assert!(mode_held(true, Some("auto"), Some("auto")));
        assert!(mode_held(true, Some("auto"), Some("default")));
        assert!(mode_held(true, Some("auto"), None));
        assert!(!mode_held(true, Some("default"), Some("acceptEdits")));
        assert!(mode_held(false, Some("default"), Some("acceptEdits")));
    }
}
