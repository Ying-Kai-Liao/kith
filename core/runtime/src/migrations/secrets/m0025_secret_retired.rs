//! Version 25: the connector migration's retired host profile (O5a), none of it a secret.
//!
//! - `secret_retired`: a connector's `<id>/host` profile that was moved to `<id>/default` (`people.secretRepoint`):
//!   `profile` is the retired one, `to_profile` the account its grants went to. A grant that still names the retired
//!   profile (a `connect` that read the file before the move) is written as `to_profile`. The retired profile keeps its refs
//!   and grants readable. The mark goes with the profile when a delete drops it.
//!
//! A rollback exports the tables to auth.json (`snapshot_rows`), which drops `retired_profiles`: after a rollback a stale
//! connect to `<id>/host` lands on host and reads `missing secrets`. Accepted: the migration driver does not run in file
//! mode, and the rolled-back grants still name `<id>/default`, which the file holds.
//!
//! A database from before this step has no row, which says nothing wrong: nothing is retired.

use super::Migration;

pub(super) const MIGRATION: Migration = Migration {
    version: 25,
    name: "secret_retired",
    sql: "
        CREATE TABLE secret_retired (
            profile TEXT NOT NULL PRIMARY KEY,
            to_profile TEXT NOT NULL
        ) WITHOUT ROWID;
    ",
};
