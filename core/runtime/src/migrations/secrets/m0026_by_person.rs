//! Version 26: `secret_profiles.by_person`, 1 for a profile the person connected themselves (a guest's own account of a
//! connector, guest own connectors). Its `person` is that person's canonical id. NULL is every profile made before this
//! step: the owner's, or made by the owner, which no switch ever deletes.
//!
//! The mark is what lets "switch off" and "unshare" delete exactly the rows that hold a guest's own account, and nothing
//! the owner wrote for them.

use super::Migration;

pub(super) const MIGRATION: Migration = Migration {
    version: 26,
    name: "by_person",
    sql: "ALTER TABLE secret_profiles ADD COLUMN by_person INTEGER CHECK (by_person IN (0, 1));",
};
