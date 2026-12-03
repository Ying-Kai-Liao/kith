//! Project pages (P2 of docs/plans/dynamic-ui.md): the binding of a project to a work kind, and the data a fill left in
//! each of the kind's sections. Experimental, kept out of `released.json`; served by the daemon
//! (`core/runtime/src/pages/`), because a fill is two short claim transactions with the kind's files read between them.
//!
//! Who may call: the owner reads (`page.get`, `page.glances`) and fills (`page.fill`) and the host does the same for a
//! run's token (`page.fill` as the Host carries the run's `agent` and `run`; from the Owner both are refused). `page.bind`
//! is the owner's alone. No row is on the run socket: a guest's token reaches nothing here.
//!
//! `kernel`, `home` and `env` are what the host's owner calls add to every method (the core's check refuses a param a row
//! does not declare), as `agents.renames` takes them. The core ignores them: kinds are read from its own kernel folder only.

use super::build::*;

const HOME: Param = caller(
    "home",
    "string",
    "The caller's home folder (ignored: the core reads kinds from its own kernel folder).",
);
const ENV: Param = caller(
    "env",
    "{string}",
    "The caller's KITH_* and HQ_* variables (ignored).",
);

pub(super) const ROWS: &[Method] = &[
    row(
        "page.get",
        "A project's page: its binding (no row is `kith/topics`, `bound: false`, rev 0) and each section of the bound kind with its current schema and, only while the schema the data was filled under equals it, the data. A bound kind that cannot be read gives `error` and no sections. `from` is the kinds folder the core read.",
        &[
            caller_required("project", "string", "The project's id."),
            KERNEL,
            HOME,
            ENV,
        ],
        "json",
        &[],
        Served::Core,
        Stability::Experimental,
    )
    .principals(OWNER_HOST)
    .no_cli(),
    row(
        "page.glances",
        "Every bound project with its kind's title and its glance section's blocks (null when there are none or the schema moved on), for Work. One call, each kind read once.",
        &[KERNEL, HOME, ENV],
        "json",
        &[],
        Served::Core,
        Stability::Experimental,
    )
    .principals(OWNER_HOST)
    .no_cli(),
    row(
        "page.fill",
        "Fill one section of a project's page with blocks. Answers `{ok, code, ...}` with `code` one of `filled`, `checked` (a dry run), `refused` (with the validator's lines), `stale` (the schema, section or binding moved on; `schema` says the current one), `notBound`, `notFiller`, `tooLarge` or `files`. Only a real fault is an error. From the Host `agent` (the run's agent) and `run` are required and `agent` must be the binding's filler; from the Owner both are refused and the filler is recorded as `owner`.",
        &[
            caller_required("project", "string", "The project's id."),
            caller_required("section", "string", "The section's id in the bound kind."),
            caller_required(
                "schema",
                "string",
                "The section's schema as `page.get` gave it: what the blocks were written for.",
            ),
            caller_required(
                "blocksJson",
                "string",
                "The blocks, as the JSON text of a list (at most 32 KiB, checked before it is parsed).",
            ),
            caller("agent", "string", "The Host only: the run's agent."),
            caller("run", "string", "The Host only: the run's id."),
            caller("dryRun", "bool", "Check everything, write nothing."),
            KERNEL,
            HOME,
            ENV,
        ],
        "json",
        &[],
        Served::Core,
        Stability::Experimental,
    )
    .principals(OWNER_HOST)
    .no_cli(),
    row(
        "page.bind",
        "Bind a project to a work kind (`kith/topics` removes the binding). The project is its id or one of its aliases in projects.json; `agent` is required when the kind has sections an agent fills and must be an agent folder here; `inputs` are checked against the kind's. A bind again of the same kind keeps the previous row as `prev`. Applied directly in P2 (a card comes later). Answers `{ok, project, kind, rev, sections, jobs}`.",
        &[
            caller_required("project", "string", "The project's id or an alias of it."),
            caller_required("kind", "string", "The kind's full name (`kith/release`)."),
            caller("agent", "string", "Who fills the kind's agent sections."),
            caller(
                "inputs",
                "{string}",
                "The kind's inputs by id (4 KiB in all).",
            ),
            caller("dryRun", "bool", "Check everything, write nothing."),
            KERNEL,
            HOME,
            ENV,
        ],
        "json",
        &[],
        Served::Core,
        Stability::Experimental,
    )
    .no_cli(),
];
