//! Version 18: `memberships.own_accounts`, the owner's switch "may use their own accounts" on one share (auth.json's
//! `members.<agent>.<person>.own_accounts`; guest own connectors, docs/plans/guest-own-connectors.md section 4).
//!
//! NULL is off: every share that exists today stays off until the owner turns it on. It sits on the membership row, so it
//! follows the row's rules: a suspension leaves it, an undo finds it as it was, an unshare drops it with the row.

use super::Migration;

pub(super) const MIGRATION: Migration = Migration {
    version: 18,
    name: "own_accounts",
    sql: "ALTER TABLE memberships ADD COLUMN own_accounts INTEGER CHECK (own_accounts IN (0, 1));",
};
