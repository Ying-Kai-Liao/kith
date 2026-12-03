//! Version 130: a project's page binding and the data its sections hold (P2 of docs/plans/dynamic-ui.md).
//!
//! - `project_pages`: one row per bound project; no row means the default kind `kith/topics`. `agent` is the resolved
//!   `@owner` (NULL only for a kind with no agent sections). `extra` and `hidden` are `[]` until proposals (P5). `rev`
//!   changes only with the binding, so a fill never makes a proposal stale; `prev` is the row before the last bind, as
//!   JSON. `kind_hash` is informational: nothing decides what is shown from it.
//! - `section_data`: the blocks a fill stored for (project, section), with the `schema` they were validated under. A
//!   read shows them only while that schema equals the section's current one, so a kind edit, a rebind or a rename
//!   hides data without a write. `rev` is per section and bumped by each fill. No SQL foreign key (the lane rule).

use super::Migration;

pub(super) const MIGRATION: Migration = Migration {
    version: 130,
    name: "pages",
    sql: "
        CREATE TABLE project_pages (
            project TEXT PRIMARY KEY,
            kind TEXT NOT NULL,
            agent TEXT,
            kind_hash TEXT NOT NULL,
            inputs TEXT NOT NULL DEFAULT '{}',
            extra TEXT NOT NULL DEFAULT '[]',
            hidden TEXT NOT NULL DEFAULT '[]',
            rev INTEGER NOT NULL,
            prev TEXT,
            at INTEGER NOT NULL
        );
        CREATE TABLE section_data (
            project TEXT NOT NULL,
            section TEXT NOT NULL,
            schema TEXT NOT NULL,
            blocks TEXT NOT NULL,
            filled_by TEXT NOT NULL,
            run TEXT,
            rev INTEGER NOT NULL,
            at INTEGER NOT NULL,
            PRIMARY KEY (project, section)
        );
    ",
};
