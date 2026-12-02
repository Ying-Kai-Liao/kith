//! Agent renames (design 2026-12-01-agent-rename, package P1): `kith rename OLD NEW` re-keys every row of the core that
//! is keyed by the agent's name and records `old -> new`, so the host (and the folder mover) can follow the record.
//! Experimental, owner only, not in `released.json`; served by the daemon (`core/runtime/src/authority/agents.rs`), because
//! the write needs `&mut Core`.
//!
//! `agents.rename` is not on the embedded writes (a rename widens nothing, but it must never run beside the Python
//! `kith-auth`, which holds the same tables in auth.json) and is refused unless authority is switched. The folder is per
//! Mac and the record is per core, so each Mac needs its own run.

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

pub(super) const ROWS: &[Method] = &[
    row(
        "agents.rename",
        "Rename an agent: every core row keyed by its name (memberships, secret grants and env, agent access, room grants, conversations, schedules, cards, doors, wake sessions, asks) takes the new name in one transaction, and `old -> new` is recorded for the host and the folder mover. Where the new name already has a row for the same key the new name's row wins and the dropped old one is listed. With the old folder gone and the new one there (moved by hand) it is recorded with `handMoved` and the mover still does the copies outside the folder. Run again, it answers the same record. After the commit the core moves the folder and the files outside it (room ledger, transcripts, cost rows, schedule keys) and then marks the record `done`; a crash is repaired at the next start. With `dryRun` nothing is kept.",
        &[
            pos("old", "string", true, "The agent's name now."),
            pos("to", "string", true, "The new name."),
            sw(
                "dryRun",
                &["--dry-run"],
                "Run every re-key and refusal, then roll it all back: the answer is what the real run would change and drop, with no record, no queue and no disk work.",
            ),
            KERNEL,
            HOME,
            ENV,
        ],
        "json",
        &["rename"],
        Served::Core,
        Stability::Experimental,
    )
    .formats(J),
    row(
        "agents.renames",
        "The recorded agent renames after a cursor, oldest first: `{seq, old, new, at, state, steps}`, `state` being `moving` (the folder still has to follow) or `done`. The host polls this with the last `seq` it applied.",
        // `kernel`, `home` and `env` are what the host's owner calls add to every method (the core's table rejects a param a
        // row does not declare), as `agents.rename` takes them.
        &[
            flag(
                "after",
                "int",
                &["--after"],
                "Only records with a `seq` above this (default 0: all).",
            ),
            KERNEL,
            HOME,
            ENV,
        ],
        "json",
        &["agents", "renames"],
        Served::Core,
        Stability::Experimental,
    )
    .formats(J),
];
