//! Version 17: `people.budget`, the most a person's runs of all their agents (their bots' too) may cost together a
//! calendar month, as the decimal string `memberships.budget` uses (auth.json's `people.<id>.budget`; package J, one
//! monthly limit per person).
//!
//! NULL is no cap: an old person has none until the owner sets one, and no per-agent budget is read into it.

use super::Migration;

pub(super) const MIGRATION: Migration = Migration {
    version: 17,
    name: "person_budget",
    sql: "ALTER TABLE people ADD COLUMN budget TEXT;",
};
