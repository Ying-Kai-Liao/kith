//! M3-10f: the host's door onto the writer claims (`core/runtime/src/hostclaim.rs`). Host principal only, never the owner,
//! a member or a bot (the host decides who may write; these rows only keep the one-writer rule). Experimental and
//! unswitched: nothing calls them unless the host runs with `KITH_HOST_CORE_CLAIMS=1`, which is off by default. No command
//! line reaches them.
//!
//! A conversation here is the core's row. An older host names it by the Claude session id it names its claim files by; a
//! room's conversation is the core's own (`hostclaim.ensure` with `room`), and the session a turn prompts is the one the
//! row is bound to on the account (`hostclaim.turn`: `sessionId` and `rebind`). A turn claim is only made by
//! `hostclaim.turn` (`claim_next`, which records the account the host's process runs as and may refuse it); `hostclaim.claim` makes the terminal and `external` kinds.

use super::build::*;

const HOME: Param = caller(
    "home",
    "string",
    "The caller's home folder (a daemon has its own).",
);
const ENV: Param = caller(
    "env",
    "{string}",
    "The caller's KITH_* and HQ_* variables (a daemon has its own).",
);

/// A param the host always sends.
const fn need(name: &'static str, ty: &'static str, summary: &'static str) -> Param {
    Param {
        name,
        ty,
        required: true,
        arg: crate::Arg::Caller,
        summary,
    }
}

const fn opt(name: &'static str, ty: &'static str, summary: &'static str) -> Param {
    caller(name, ty, summary)
}

const fn host(name: &'static str, summary: &'static str, params: &'static [Param]) -> Method {
    row(
        name,
        summary,
        params,
        "json",
        &[],
        Served::Core,
        Stability::Experimental,
    )
    .principals(HOST)
    .no_cli()
}

pub(super) const ROWS: &[Method] = &[
    host(
        "hostclaim.ensure",
        "The conversation row, made when it is missing (the host's terminal and turns name sessions the core may not have imported yet). Answers `{conversation}`. With `bind` (the host speaks the bind protocol) a new conversation named by another conversation's session is refused (`{refused: session}`); an older host sends none and is answered as before. With `room` the conversation is the one of (agent, room, joinEpoch): it is answered whatever id is offered, so a caller that lost it gets it again; with no `conversation` the core makes the id; an id that names a conversation of another agent, room or epoch is refused.",
        &[
            opt(
                "conversation",
                "string",
                "The session id (an older host's conversation id). Required without `room`; with `room` it is the id to give a new conversation, and may be left out.",
            ),
            need("agent", "string", "The agent."),
            need("engine", "string", "The engine (claude)."),
            opt(
                "room",
                "string",
                "A room conversation: the conversation of (agent, room, joinEpoch), made when missing. A second one for the same key is never made.",
            ),
            opt("joinEpoch", "int", "The room's join epoch (with `room`)."),
            opt(
                "bind",
                "bool",
                "True: the host speaks the bind protocol, and a new conversation named by another conversation's session is refused.",
            ),
        ],
    ),
    host(
        "hostclaim.epoch",
        "The person's revoke epoch: read it before the may check and carry it into `claim`, `turn` or `enqueue`. Answers `{epoch}`.",
        &[need("person", "string", "The claim's principal.")],
    ),
    host(
        "hostclaim.claim",
        "A terminal or `external` writer claim (step 1), or a `scheduleRun` / `wakeRun` / `askRun`: the claim of a pulled schedule, wake or ask turn for a run that has no process yet (`turn` required; the run attaches itself with `claim.attach`). Refused when a writer holds the conversation; `paused` when the turn's job is paused (the turn is cancelled). An `external` claim names its process. Answers `{claimId, generation}`.",
        &[
            need("conversation", "string", "The session id."),
            need(
                "kind",
                "string",
                "terminal, external, scheduleRun, wakeRun or askRun.",
            ),
            opt(
                "turn",
                "int",
                "The schedule, wake or ask turn a `scheduleRun` / `wakeRun` / `askRun` claim runs.",
            ),
            need(
                "person",
                "string",
                "The principal revoke sweeps by (empty: the owner).",
            ),
            need(
                "revokeSeen",
                "int",
                "`hostclaim.epoch` read before the may check.",
            ),
            opt("pid", "int", "The external run's process."),
            opt("started", "string", "That process's start stamp."),
            opt(
                "holderInstance",
                "string",
                "The holder instance the spawn goes to.",
            ),
        ],
    ),
    host(
        "hostclaim.enqueue",
        "Queues a turn for a conversation (created when missing). Refused when the person was revoked after `revokeSeen`, or, for a room turn, when a `basis` person was revoked after their `epochs` entry (`revoked`), the turn has no basis, a bot's post opens a chain, or the conversation belongs to another join epoch (`other`), or the chain's turn budget is spent (`budget`), or, with `bind`, the conversation is new and named by another conversation's session (`session`). A room turn's basis, room, gen, level, author and budget are fixed here and never change. `key` makes a retry after a lost reply answer the same turn without spending the budget again. Answers `{turn}`.",
        &[
            need("conversation", "string", "The session id."),
            need("agent", "string", "The agent."),
            need("engine", "string", "The engine."),
            need(
                "source",
                "string",
                "Who sent it (app, ask, wake, schedule ...).",
            ),
            need("person", "string", "The turn's principal."),
            need("prompt", "string", "The prompt."),
            need(
                "revokeSeen",
                "int",
                "`hostclaim.epoch` read before the may check.",
            ),
            opt(
                "deadline",
                "int",
                "Expire a waiting turn at this time (ms).",
            ),
            opt(
                "level",
                "string",
                "`owner` (default) or `room`: a room turn speaks for the people of its basis.",
            ),
            opt("basis", "[string]", "The people the turn speaks for."),
            opt(
                "epochs",
                "{int}",
                "`hostclaim.epoch` of each basis person, read before the may check.",
            ),
            opt("room", "string", "The room."),
            opt(
                "gen",
                "int",
                "The room's membership generation at the start.",
            ),
            opt(
                "joinEpoch",
                "int",
                "The room's join epoch: which conversation it goes to.",
            ),
            opt(
                "author",
                "string",
                "Whose post made the turn: a person, `bot:<id>` or an agent name.",
            ),
            opt(
                "budget",
                "int",
                "A person's post: the follow-up rounds the chain may have.",
            ),
            opt(
                "budgetFrom",
                "int",
                "A bot's or agent's turn: the turn that caused it. It spends one of that turn's rounds.",
            ),
            opt(
                "bind",
                "bool",
                "True: the host speaks the bind protocol, and a new conversation named by another conversation's session is refused.",
            ),
            opt(
                "key",
                "string",
                "The caller's id for this enqueue, so a retry is not counted twice.",
            ),
        ],
    ),
    host(
        "hostclaim.proc",
        "A host engine process, idle or not, with a session it has loaded: registers it or adds one more session to it (one core row per process and session; a process loads its agent's main session and its chat's threads), so a revoke reaches an idle one. `revokeSeen` is required for any person but the owner; refused (`revoked`) when stale. Answers `{registered}`.",
        &[
            need("pid", "int", "The process."),
            need("started", "string", "Its start stamp."),
            need("instance", "string", "The host instance that runs it."),
            opt(
                "person",
                "string",
                "Whose process it is (a guest's principal).",
            ),
            opt("agent", "string", "The agent."),
            opt(
                "conversation",
                "string",
                "A session it has loaded. Leave out for a process with none yet.",
            ),
            opt(
                "revokeSeen",
                "int",
                "`hostclaim.epoch` of `person`, read before the process was started.",
            ),
        ],
    ),
    host(
        "hostclaim.procGone",
        "The process exited: forget it, unless a kill is owed for it (a revoke or host change marked it): then it stays until `hostclaim.settle` finds it gone. With `conversation`, only that session is forgotten (the process stays known, with its other sessions). Answers `{gone}`.",
        &[
            need("pid", "int", "The process."),
            need("started", "string", "Its start stamp."),
            opt(
                "conversation",
                "string",
                "Forget only this session of the process (it unloaded or forked it away).",
            ),
        ],
    ),
    host(
        "hostclaim.adopt",
        "This host start's instance takes over: every claim and process of another host instance is ended (a claim never redeemed at once and its turn given back; one with a process goes to `ending`, its process to be killed until gone). Answers `{ended, kill}`.",
        &[need(
            "instance",
            "string",
            "`kith-serve-host/<pid>-<start stamp>`.",
        )],
    ),
    host(
        "hostclaim.turn",
        "The claim for a queued or parked turn, through `claim_next` (it binds the session to the conversation's row on the account). The account is the one the host's process already runs as (`account`), recorded as it is: the core may refuse it, never swap it. Refusals come after the claim's own checks (revoked, stopped, held, waiting, budget), inside the claim's transaction: when `account` ran out of usage on this turn, or is really out in the core's marks (a `usage_95` mark and a usage reading alone are not), and `accountElse` holds an account that is neither out nor ran out on this turn, the answer is `{refused: account, account, outUntil, reason, why}` and nothing is written (no claim, no session row; the turn stays queued, its requeues unchanged): the host starts its process on another account and asks again. A turn that ran out on `account` with every `accountElse` entry out or tried is failed: `{status: exhausted, text}`. Anything else, including a missing or empty `accountElse` (an older host) or an account outside the agent's chain (a guest's), is accepted. Without `account` the core picks from its own marks (an error until accounts are switched). Accounts are compared without their `@model`. A stopped ask's turn is cancelled by the core and the refusal says so (`stopped`); any other refusal leaves the turn as it is, and the caller cancels it with `hostclaim.cancel` when it will not retry. With `rebind` (true or false: the host speaks the bind protocol) `sessionId` is the session to prompt, and the bind runs after the claim's checks (revoke epoch, room basis, stopped ask) in the claim's transaction: a conversation with no session on the account takes it, one that holds it accepts it, one that holds another is refused with `{refused: session, have}` (the host loads `have`) unless `rebind` is true, and a session another conversation holds is refused whatever `rebind` says (`have` is then null or the conversation's own). A refusal leaves nothing written. With `replaces` too (a session id, only with `rebind: true`; anything else is a bad-params error) the rebind is a compare-and-set in the same transaction: a row that holds `sessionId` is accepted and nothing is written, one that holds `replaces` is rebound, one that holds another session is refused `{refused: session, have}` (another lane rebound it first: load `have`) with nothing written, and none inserts; a session another conversation holds is refused in every case. Rows an old wake wrote (conversations named `acp:...`) hold no session against another conversation. A turn whose stored source is `wake` binds nothing, whatever it sends: no session row is written or changed, it is never refused for the binding, and it is answered with the session it offered (`fresh` false). Without `rebind` (an older host) the row the account already has is kept and `sessionId` is only the id for a new row. Answers `{status: claimed, claimId, generation, account, fresh, session}` (`session`: the session the row is bound to, the one to prompt) or `{status: exhausted, text}`.",
        &[
            need("conversation", "string", "The session id."),
            need("turn", "int", "The turn."),
            need("person", "string", "The turn's principal."),
            need(
                "revokeSeen",
                "int",
                "`hostclaim.epoch` read before the may check.",
            ),
            need("cwd", "string", "The run's working folder."),
            need(
                "sessionId",
                "string",
                "The session to prompt (an older host, which sends no `rebind`: the id for a NEW engine session row).",
            ),
            opt(
                "rebind",
                "bool",
                "Send it, true or false, to speak the bind protocol. True: move a conversation bound to another session onto `sessionId`, if no conversation holds that one.",
            ),
            opt(
                "replaces",
                "string",
                "With `rebind: true`: the session the caller believes the conversation is bound to. The rebind happens only if the row still holds it, else the answer is `{refused: session, have}`.",
            ),
            opt(
                "holderInstance",
                "string",
                "The holder instance the spawn goes to.",
            ),
            opt(
                "account",
                "string",
                "The account the host's process runs as. Recorded as it is (the core may refuse it, see above); without it the core picks.",
            ),
            opt(
                "accountElse",
                "[string]",
                "The other account ids the host could start this turn on. Only with it can the core refuse `account`.",
            ),
            opt("kernel", "string", "The kernel folder."),
            HOME,
            ENV,
        ],
    ),
    host(
        "hostclaim.redeem",
        "The claim's process started (step 3): `claimed` to `running` on this pid. Answers `{running, again}` or `{refused: <state>}`.",
        &[
            need("claimId", "int", "The claim."),
            need("pid", "int", "The process."),
            need("started", "string", "Its start stamp."),
            need("holderInstance", "string", "The holder instance."),
        ],
    ),
    host(
        "hostclaim.report",
        "What the process said about its claim (step 4): `done`, `exit`, `busy` or `spawned`, with the JSON `body` (`pid`, `out_of_usage`, `started`). Answers `{stored, applied}`; an unknown claim `{unknown: true}`.",
        &[
            need("claimId", "int", "The claim."),
            need("kind", "string", "done, exit, busy or spawned."),
            need("body", "string", "JSON."),
        ],
    ),
    host(
        "hostclaim.stop",
        "Stops a live claim (a take-over, a Stop): the claim goes to `ending` and stays the writer until its process is gone (`hostclaim.settle`). Answers `{kill}` (pid and start stamp to signal) or `{kill: null}`.",
        &[
            need("claimId", "int", "The claim."),
            need("reason", "string", "Why."),
            opt(
                "requeue",
                "bool",
                "Queue its turn again instead of cancelling it.",
            ),
            opt(
                "outcome",
                "string",
                "`done`: the host ended a turn that finished (a room turn's end), so its turn is recorded done, not cancelled. Not with requeue.",
            ),
        ],
    ),
    host(
        "hostclaim.settle",
        "Ends the `ending` claims whose process the core confirms gone. Answers `{ended: [claimId]}`.",
        &[],
    ),
    host(
        "hostclaim.show",
        "The conversation's writer, if any: `{claim: {claimId, state, kind, person, pid, started, holderInstance} | null}`; with `claimId`, that claim in whatever state it is.",
        &[
            opt("conversation", "string", "The session id."),
            opt("claimId", "int", "One claim."),
        ],
    ),
    host(
        "hostclaim.cancel",
        "Cancels a turn that nothing runs yet (queued, parked, or claimed with no process): what a caller does after a refused claim it will not retry. Answers `{cancelled}`.",
        &[
            need("turn", "int", "The turn."),
            need("reason", "string", "Why (logged)."),
        ],
    ),
    host(
        "hostclaim.strays",
        "The turns a host enqueued (they carry its `key`) that are still queued or parked: `{turns: [{turn, conversation, key}]}`. The host cancels those it has no item for (a turn requeued after a restart, whose item is gone). A turn the core made itself carries no key and is never listed.",
        &[],
    ),
    host(
        "hostclaim.queued",
        "The turns the core queued that no host began (a schedule's fire, a wake's take or a `--bg` ask: `enq_key` NULL, source `schedule`, `wake` or `ask`) and that wait (queued or parked): `{turns: [{turn, source, conversation, agent, engine, job, person, owner, prompt, deadline, parkedReason, redeemedBefore}]}`. An `ask` turn also carries `ask` (the ask's id) `out` (the file its run gives the callee as stdout), `opts` (`{model, effort, folder, project}` the caller gave, or null), `askedBy` (the asking agent) and `askSession` (the callee's session once it has one) and `originComputer` (the paired computer that sent it, else null). A `wake` turn also carries `door` (`run` or `host`), `requestIds` (the requests it carries, in order) and `note`. The host runs each by its id, or cancels one whose earlier claim was redeemed (`redeemedBefore`: its prompt may have gone; it is never run again). `owner` says the turn runs as the owner. A turn a host enqueued (it carries a key) is never listed. `sources` (default `[\"schedule\"]`) picks which detached sources are listed: a host that runs only cron jobs never sees a wake's turn.",
        &[opt(
            "sources",
            "[string]",
            "The turn sources to list: schedule, wake, ask (default schedule).",
        )],
    ),
    host(
        "hostclaim.scheduleEnded",
        "The scheduled turns of persons (never the owner's) that ended at `since` or later without working, for a reason the owner did not cause: `{turns: [{turn, agent, person, job, share, state, interrupted}]}`, `share` being the number of the share the job was asked under, `null` for a job with none, and left out when it can't be told, `state` being `failed`, `expired`, or `cancelled` by the host's own `hostclaim.cancel`. A turn ended by a revoke, a share switched off, or a paused or removed job is never listed. Read only; the host tells each person once.",
        &[need("since", "int", "Unix time in ms.")],
    ),
    host(
        "hostclaim.park",
        "A queued turn waits (`lock_busy` or `terminal_live`). Answers `{parked}`.",
        &[
            need("turn", "int", "The turn."),
            need("reason", "string", "lock_busy or terminal_live."),
        ],
    ),
    host(
        "hostclaim.unpark",
        "Parked turns of the conversation go back to queued once nothing holds it. Answers `{turns}`.",
        &[
            need("conversation", "string", "The session id."),
            need("lockFree", "bool", "The writer lock could be taken."),
            need("terminalLive", "bool", "A terminal session is open."),
        ],
    ),
];
