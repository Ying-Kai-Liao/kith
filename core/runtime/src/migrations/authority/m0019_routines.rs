//! Version 19: a guest's routines. `memberships.routines` is the owner's switch on one share (NULL is off: every share
//! that exists today stays off). `memberships.share` numbers one act of sharing: every row that is a person's own gets one
//! (`authority/routines.rs` `mint_shares`), the `*` row none. A job stores the number it was asked under, so a share that
//! was taken away and given again does not run the old jobs. The counter has a table of its own, which no import or
//! re-import empties, so a number is never used again.

use super::Migration;

pub(super) const MIGRATION: Migration = Migration {
    version: 19,
    name: "routines",
    sql: "ALTER TABLE memberships ADD COLUMN routines INTEGER CHECK (routines IN (0, 1));
          ALTER TABLE memberships ADD COLUMN share INTEGER;
          CREATE TABLE share_counter (one INTEGER PRIMARY KEY CHECK (one = 1), next INTEGER NOT NULL);
          UPDATE memberships SET share = (SELECT COUNT(*) FROM memberships m
              WHERE m.person <> '*' AND (m.agent, m.person) <= (memberships.agent, memberships.person))
          WHERE person <> '*';
          INSERT INTO share_counter (one, next) VALUES (1, COALESCE((SELECT MAX(share) FROM memberships), 0) + 1);",
};
