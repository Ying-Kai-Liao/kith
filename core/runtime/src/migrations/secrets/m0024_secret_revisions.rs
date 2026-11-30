//! Version 24: what the connector accounts of plan section 7 need the core to hold (O2a), none of it a secret.
//!
//! - `secret_grant_revs`: the revision of a grant row (agent or `agent@person`, service). Every write that changes what
//!   the row says bumps it, a delete too, and a row of this table is never deleted, so a connect that read the grant
//!   before a disconnect and a reconnect to the same value still finds the revision moved (`ifRev`).
//! - `secret_profiles.inc`: the incarnation of a profile, opaque, new on each create. NULL (every profile made before this
//!   step) reads as the fixed incarnation `0`.
//! - `secret_closing`: the delete marks. `kind` is `profile` (name `<service>/<account>`, `inc` the incarnation marked) or
//!   `service` (name the service, `inc` NULL). While a mark holds a grant, a re-point or a set refuses; the mark of a
//!   profile goes with the profile.
//!
//! - `secret_inc_used`: every incarnation ever given to a profile, kept after the profile is gone, so a name that is
//!   made again never gets one it had (a caller-picked incarnation is refused when it is in here).
//!
//! A database from before this step has none of the three, which says nothing wrong: no revision is 0, no incarnation is
//! `0`, no mark is open. Nothing is marked stale and no read deletes anything.

use super::Migration;

pub(super) const MIGRATION: Migration = Migration {
    version: 24,
    name: "secret_revisions",
    sql: "
        CREATE TABLE secret_grant_revs (
            agent TEXT NOT NULL,
            service TEXT NOT NULL,
            rev INTEGER NOT NULL,
            PRIMARY KEY (agent, service)
        ) WITHOUT ROWID;
        ALTER TABLE secret_profiles ADD COLUMN inc TEXT;
        CREATE TABLE secret_closing (
            kind TEXT NOT NULL CHECK (kind IN ('profile', 'service')),
            name TEXT NOT NULL,
            inc TEXT,
            PRIMARY KEY (kind, name)
        ) WITHOUT ROWID;
        CREATE TABLE secret_inc_used (
            inc TEXT NOT NULL PRIMARY KEY,
            profile TEXT NOT NULL
        ) WITHOUT ROWID;
    ",
};
