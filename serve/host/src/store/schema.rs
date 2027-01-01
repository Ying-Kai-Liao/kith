//! Opening the database: tables, pragmas and schema migrations.

use super::Store;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};
use std::path::Path;
use std::sync::Mutex;

/// Current schema version (kv `schema`).
pub(super) const SCHEMA: i64 = 44;

/// 3: authorized devices (keys, not push tickets) with their push and Live Activity
/// tickets. The old ticket-only `devices` table is dropped; phones re-register on connect.
/// 4: threads (`entries.thread_id`); instruction snapshots are kept per session, so the
/// per-bot ones go.
/// 5: invitee people: `devices.person_id` (NULL is the owner), invites, the memberships this host
/// accepted, the people it made and the audit log of what non-owners asked.
/// 6: bot guests (docs/kith-bot-guests.md 4.3): the bots, their invites and conversations, and `people.auto_bots`.
/// 7: approval cards (host card store): what a run asked for beyond its limits, and what became of it.
/// 8: a card asked from a `kith ask` run answers that ask (`cards.reply_to`, `cards.asked_by`).
/// 9: who may answer a card (`cards.answerable_by`, NULL is the owner) and whether what it names was within the
/// asker's grants when it opened (`cards.in_grants`), so the approver can be derived again later.
/// 10: when a card's resume reached a turn that started (`cards.applied_at`, M5); a claimed resume without it is owed
/// again after a restart. Resumes claimed before this version count as applied.
/// 11: room conversations (`conversations`): a person's message to a group opens one with a turn budget; its queue and
/// what is left are written with each step so a restart resumes it, and its epoch (per lane) only grows.
/// 12: a bot guest's room settings: how long a room waits for its post (`turn_timeout_s`) and the kith-auth profile
/// the host wakes it through (`wake_profile`, NULL: no wake).
/// 13: Mac link (designs/2026-10-29-mac-link): the owner's computers let in here (`peers_in`) and the ones this
/// computer may ask (`peers_out`), each pinned to the keys of its code exchange.
/// 14: where an outside bot's view of a room starts (`room_bots`) and why a conversation ended or opened.
/// 15: room secrets (designs/2026-10-31-room-secrets): who handed whom a one-time secret in a room, and where it stands.
/// The value is never in this table (it is a Keychain item of kith-auth's).
/// 16: a revoked person's devices, memberships and open invites are kept (`suspended_*`) instead of deleted, so undo
/// gives them back; and the revokes of people known only by a chat handle (`handle_revokes`), for the owner's other
/// computers (Mac link).
/// 17: a device's `PushKit` (`VoIP`) ticket (`push_tickets.voip_ticket`), for call pushes.
/// 18: "This session" grants (`session_grants`, designs/2026-11-02-grant-card): an action the owner allowed for the rest
/// of one conversation of an owner run.
/// 19: people in a group room (`room_people`, designs/2026-11-12-rooms-with-people) and the gen each entry came from
/// (`entries.origin_gen`; NULL is unstamped, which a person in a room never sees).
/// 20: the rooms an invite names (`invite_rooms`, with a done mark per room), so the cloud's invite format stays as it was.
/// 21: the owner's Feed (`posts`, designs/2026-11-24-app-to-design/phase2-feed): one row per fold key, written only by
/// `Store::put_post`; and `entries_kind_at`, for the stories row.
/// 22: person chats (designs/2026-11-24-app-to-design/phase4a-build §4.1): the cloud's contacts as last pulled
/// (`pc_contacts`), the contact epoch an account binding was made under (`memberships.contact_epoch`, and the same on
/// `suspended_memberships`), and the history tables the person-chat package fills (`pc_messages`, `pc_read`).
/// 23: the agents the owner brought into a person chat and the runs their @'s started (`pc_agents`, `pc_agent_runs`).
/// 24: topics (designs/2026-11-29-work-topics, v52): the topic records (`topics`), which topic each thread is in
/// (`thread_topics`), a PR topic's stops (`topic_prs`), and the topic an entry belongs to (`entries.topic_id`, NULL is
/// not in Work).
/// 26: the topic of each person-chat message an agent run is part of (`pc_topic_msgs`).
/// 27: the address an invite is for (`invite_addresses`, designs/2026-12-04-guest-onboarding D1). Retired by people share: the table stays, nothing writes or reads it.
/// 39: what each invite made (`invite_made`): the grants the person did not have, and whether it made the person, so that
/// cancelling it, or its expiring, unused takes exactly that back. An invite from before has no row and takes nothing back.
/// 40: group routines (`room_routines`, `room_routine_runs`, designs/2026-12-23-group-routines): a room's scheduled task for one
/// of its roles, and each slot it fired. Here, never in an agent's jobs.json, so no older reader can run one as the owner.
/// 41: a person's account name (`people.account_name`) and the key people in a room know them by (`person_keys`).
/// 42: the profile photos this computer keeps (`person_photos`, see `store::photos`).
/// 43: the newest `seq` when people's messages began to count as unread (kv `unread.floor`), so an upgrade shows none
/// of the old ones.
/// 44: whose pauses stand here (`pause_makers`, see `store::pause_makers`).
fn migrate(c: &Connection) -> Result<()> {
    let version: i64 =
        c.query_row("SELECT CAST(v AS INTEGER) FROM kv WHERE k = 'schema'", [], |r| r.get(0)).optional()?.unwrap_or(0);
    if version >= SCHEMA {
        return Ok(());
    }
    if version < 3 {
        migrate_3(c)?;
    }
    if version < 4 {
        migrate_4(c)?;
    }
    if version < 5 {
        migrate_5(c)?;
    }
    if version < 6 {
        migrate_6(c)?;
    }
    if version < 7 {
        migrate_7(c)?;
    }
    if version < 8 {
        migrate_8(c)?;
    }
    if version < 9 {
        migrate_9(c)?;
    }
    if version < 10 {
        migrate_10(c)?;
    }
    if version < 11 {
        migrate_11(c)?;
    }
    if version < 12 {
        migrate_12(c)?;
    }
    migrate_13(c)?;
    migrate_14(c)?;
    migrate_15(c)?;
    migrate_16(c)?;
    migrate_17(c)?;
    migrate_18(c)?;
    migrate_19(c)?;
    migrate_20(c)?;
    migrate_21(c)?;
    migrate_22(c)?;
    migrate_23(c)?;
    migrate_24(c)?;
    migrate_25(c)?;
    migrate_26(c)?;
    migrate_27(c)?;
    migrate_28(c, version)?;
    migrate_29(c)?;
    migrate_30(c)?;
    migrate_31(c)?;
    migrate_32(c, version)?;
    migrate_33(c)?;
    migrate_34(c)?;
    migrate_35(c)?;
    migrate_36(c)?;
    migrate_37(c)?;
    migrate_38(c)?;
    migrate_39(c)?;
    migrate_40(c)?;
    migrate_41(c)?;
    migrate_42(c)?;
    migrate_43(c)?;
    migrate_44(c, version)
}

/// Chats whose lines can carry `aside`: the owner's agent chats (not an invited person's, not a group room).
const OWNER_CHATS: &str = "SELECT id FROM bots WHERE json_extract(config, '$.person') IS NULL
     AND COALESCE(json_extract(config, '$.kind'), 'agent') <> 'group'";

/// 40: group routines (see [`migrate`]). One routine belongs to one room; a run is one slot of it (`UNIQUE(routine, slot)`, so a
/// slot is never fired twice), in one of the states queued, running, done, failed, skipped, stopped, interrupted.
fn migrate_40(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS room_routines(
            id TEXT PRIMARY KEY, room TEXT NOT NULL, role TEXT NOT NULL, name TEXT NOT NULL, task TEXT NOT NULL,
            trigger TEXT NOT NULL, timeout_s INTEGER NOT NULL DEFAULT 600, paused INTEGER NOT NULL DEFAULT 0,
            next_at INTEGER, told_empty INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS room_routines_room ON room_routines(room);
         CREATE TABLE IF NOT EXISTS room_routine_runs(
            id TEXT PRIMARY KEY, routine TEXT NOT NULL, slot INTEGER NOT NULL, state TEXT NOT NULL, agent TEXT, entry TEXT,
            detail TEXT, owed_tell INTEGER NOT NULL DEFAULT 0, at INTEGER NOT NULL, UNIQUE(routine, slot));
         CREATE INDEX IF NOT EXISTS room_routine_runs_state ON room_routine_runs(state);
         INSERT INTO kv(k, v) VALUES('schema', '40') ON CONFLICT(k) DO UPDATE SET v = '40';
         COMMIT;",
    )?;
    Ok(())
}

/// 42: photos (see [`migrate`]). A table of its own, so an older host opening this store reads as before.
fn migrate_42(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS person_photos(
            person TEXT PRIMARY KEY, account TEXT, hash TEXT NOT NULL, type TEXT, data BLOB);
         INSERT INTO kv(k, v) VALUES('schema', '42') ON CONFLICT(k) DO UPDATE SET v = '42';
         COMMIT;",
    )?;
    Ok(())
}

/// 44: who made each pause (see [`migrate`]). The accounts the cloud last listed as revoked were the pinned owner's. Only on
/// the way up from 43, before any pull can move the pin: run again later, it could name a maker that is not one.
fn migrate_44(c: &Connection, version: i64) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS pause_makers(
            account TEXT NOT NULL, owner TEXT NOT NULL, PRIMARY KEY(account, owner));",
    )?;
    if version < 44 {
        c.execute_batch(
            "INSERT OR IGNORE INTO pause_makers(account, owner)
             SELECT l.value, json_extract(p.v, '$.userId')
             FROM kv r JOIN kv p ON p.k = 'owner_pin',
                  json_each(CASE WHEN json_valid(r.v) THEN r.v ELSE '[]' END) l
             WHERE r.k = 'cloud.revoked' AND CASE WHEN json_valid(p.v) THEN json_extract(p.v, '$.userId') END IS NOT NULL;",
        )?;
    }
    c.execute_batch(
        "INSERT INTO kv(k, v) VALUES('schema', '44') ON CONFLICT(k) DO UPDATE SET v = '44';
         COMMIT;",
    )?;
    Ok(())
}

/// 43: the unread floor (see [`migrate`]). `INSERT OR IGNORE`: this step runs again on every later upgrade, and a floor
/// that moved would wipe what is unread.
fn migrate_43(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         INSERT OR IGNORE INTO kv(k, v) SELECT 'unread.floor', COALESCE(MAX(seq), 0) FROM entries;
         INSERT INTO kv(k, v) VALUES('schema', '43') ON CONFLICT(k) DO UPDATE SET v = '43';
         COMMIT;",
    )?;
    Ok(())
}

/// 41: names (see [`migrate`] and `chat::names`).
fn migrate_41(c: &Connection) -> Result<()> {
    add_column(c, "people", "account_name", "TEXT")?;
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS person_keys(person_id TEXT PRIMARY KEY, key TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS person_keys_key ON person_keys(key);
         INSERT INTO kv(k, v) VALUES('schema', '41') ON CONFLICT(k) DO UPDATE SET v = '41';",
    )?;
    Ok(())
}

/// 39: `invite_made` (see [`migrate`]).
fn migrate_39(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS invite_made(
            invite_id TEXT PRIMARY KEY, person_id TEXT NOT NULL, made_person INTEGER NOT NULL,
            agents TEXT NOT NULL DEFAULT '{}', created_at INTEGER NOT NULL);
         INSERT INTO kv(k, v) VALUES('schema', '39') ON CONFLICT(k) DO UPDATE SET v = '39';
         COMMIT;",
    )?;
    Ok(())
}

/// 38: roles in a group room (`room_roles`, designs/2026-12-23-group-routines): which member agent holds each named role.
/// A table of its own, not a field of the room's config, so an edit of the room (`updateBot`) or a host from before cannot
/// write them away. The room's lead stays `config.lead` and reads as the reserved role `lead`.
fn migrate_38(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS room_roles(
            room TEXT NOT NULL, id TEXT NOT NULL, name TEXT NOT NULL, holder TEXT NOT NULL, PRIMARY KEY(room, id));
         CREATE INDEX IF NOT EXISTS room_roles_holder ON room_roles(holder);
         INSERT INTO kv(k, v) VALUES('schema', '38') ON CONFLICT(k) DO UPDATE SET v = '38';
         COMMIT;",
    )?;
    Ok(())
}

/// 37: a connect card's own row (`card_connect`, cards/connect.rs): the app and plan it is for, the pending account, and the
/// settle's durable marks (`g0`, the app's removal generation when the claim was taken, and `granting`), so a restart can finish
/// or take back a grant (verification/connect-settle).
fn migrate_37(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS card_connect(
            card_id TEXT PRIMARY KEY, service TEXT NOT NULL, kind TEXT NOT NULL, plan TEXT NOT NULL,
            pending TEXT, url TEXT, g0 INTEGER, claim_deadline INTEGER, granting INTEGER NOT NULL DEFAULT 0);
         INSERT INTO kv(k, v) VALUES('schema', '37') ON CONFLICT(k) DO UPDATE SET v = '37';
         COMMIT;",
    )?;
    Ok(())
}

/// 36: members who left (designs/2026-12-07-leave): one row per membership the cloud listed as left that this Mac has
/// forgotten the person of (`people_left`, the membership id is the key so a second pull inserts nothing), with the name and
/// the agents as they were before the forget removed them, when the cloud says they left, and whether the Feed line was written.
fn migrate_36(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS people_left(
            membership_id TEXT PRIMARY KEY, user_id TEXT NOT NULL, name TEXT NOT NULL, agents_json TEXT NOT NULL,
            left_at INTEGER NOT NULL, noticed INTEGER NOT NULL DEFAULT 0);
         CREATE INDEX IF NOT EXISTS people_left_user ON people_left(user_id, left_at);
         INSERT INTO kv(k, v) VALUES('schema', '36') ON CONFLICT(k) DO UPDATE SET v = '36';
         COMMIT;",
    )?;
    Ok(())
}

/// 35: Feed topics (a tool post's fold slug is its topic). `content_rev` counts the writes that changed what the card shows
/// (the `basis` a write is checked against), `life` how many times the topic was started (a write to an ended topic starts
/// a new one on the same row), `ended_at` when its agent ended it and `until_at` when a write said it ends by itself. A row
/// from before is life 1, `content_rev` 0, not ended.
fn migrate_35(c: &Connection) -> Result<()> {
    add_column(c, "posts", "content_rev", "INTEGER NOT NULL DEFAULT 0")?;
    add_column(c, "posts", "life", "INTEGER NOT NULL DEFAULT 1")?;
    add_column(c, "posts", "ended_at", "INTEGER")?;
    add_column(c, "posts", "until_at", "INTEGER")?;
    c.execute_batch(
        "BEGIN;
         INSERT INTO kv(k, v) VALUES('schema', '35') ON CONFLICT(k) DO UPDATE SET v = '35';
         COMMIT;",
    )?;
    Ok(())
}

/// 34: what a Feed post shows, as a hash (`posts.content_hash`: kind, title, line, attachment), so a tool write of what the
/// card already shows is a no-op. NULL on a row from before: its first write sets it.
fn migrate_34(c: &Connection) -> Result<()> {
    add_column(c, "posts", "content_hash", "TEXT")?;
    c.execute_batch(
        "BEGIN;
         INSERT INTO kv(k, v) VALUES('schema', '34') ON CONFLICT(k) DO UPDATE SET v = '34';
         COMMIT;",
    )?;
    Ok(())
}

/// 33: team agents P2 (PR items): what the sweep needs of a tracked PR beyond its ref, head and state: the checks as last read
/// (`pr_checks`), when the PR was last read (`pr_checked_at`, so a restart does not read again at once), when its head or checks
/// last changed (`pr_changed_at`, the stall clock) and when a read first found it missing (`pr_missing_since`, T6.2) and why the last read failed (`pr_error`).
fn migrate_33(c: &Connection) -> Result<()> {
    add_column(c, "team_items", "pr_checks", "TEXT")?;
    add_column(c, "team_items", "pr_checked_at", "INTEGER")?;
    add_column(c, "team_items", "pr_changed_at", "INTEGER")?;
    add_column(c, "team_items", "pr_missing_since", "INTEGER")?;
    add_column(c, "team_items", "pr_error", "TEXT")?;
    c.execute_batch(
        "BEGIN;
         INSERT INTO kv(k, v) VALUES('schema', '33') ON CONFLICT(k) DO UPDATE SET v = '33';
         COMMIT;",
    )?;
    Ok(())
}

/// 32: team agents P1 (the sweep): the newest seq of the goal thread when the lead's last turn started (`lead_seen_seq`: a
/// notice or a line of Kai's above it is unseen, T5), why a goal is stuck (`stuck_reason`, NULL for the quiet bound) and when
/// the churn count starts again (`churn_from`, G4). A goal that exists now counts what its thread holds as seen, so an
/// upgrade kicks no lead for what it was told before.
fn migrate_32(c: &Connection, version: i64) -> Result<()> {
    add_column(c, "team_goals", "lead_seen_seq", "INTEGER NOT NULL DEFAULT 0")?;
    add_column(c, "team_goals", "stuck_reason", "TEXT")?;
    add_column(c, "team_goals", "churn_from", "INTEGER NOT NULL DEFAULT 0")?;
    // Only when this store is below 32: the steps run again on a store that is already at 32 or 33 (a 32 store never got
    // 33's columns), and a goal's `lead_seen_seq` there is the lead's real mark; resetting it would hide unseen lines and
    // drop a pending kick.
    if version < 32 {
        c.execute_batch(
            "UPDATE team_goals SET lead_seen_seq = COALESCE(
                (SELECT MAX(seq) FROM entries WHERE entries.bot_id = team_goals.room AND entries.thread_id = team_goals.thread), 0);",
        )?;
    }
    c.execute_batch("INSERT INTO kv(k, v) VALUES('schema', '32') ON CONFLICT(k) DO UPDATE SET v = '32';")?;
    Ok(())
}

/// 31: team agents (designs/2026-12-08-team-agents T2-T5): the goals a lead works in a room's thread (`team_goals`), the
/// items it handed to members (`team_items`, each pointing at ordinary `kith ask` ids; an item's state is derived, never
/// stored) and the delivered marks (`team_deliveries`, one row per result, written in the transaction that posts its notice).
fn migrate_31(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS team_goals(
            id TEXT PRIMARY KEY, room TEXT NOT NULL, thread TEXT NOT NULL, topic TEXT, lead TEXT NOT NULL,
            title TEXT NOT NULL, project TEXT, state TEXT NOT NULL, progress_seq INTEGER NOT NULL DEFAULT 0,
            quiet_n INTEGER NOT NULL DEFAULT 0, waiting_on_kai INTEGER NOT NULL DEFAULT 0, asked_seq INTEGER NOT NULL DEFAULT 0,
            outcome TEXT,
            created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
         CREATE UNIQUE INDEX IF NOT EXISTS team_goals_thread ON team_goals(room, thread)
            WHERE state IN ('open', 'stuck', 'paused');
         CREATE TABLE IF NOT EXISTS team_items(
            id TEXT PRIMARY KEY, goal TEXT NOT NULL, member TEXT NOT NULL, title TEXT NOT NULL,
            brief_hash TEXT NOT NULL, ask_ids TEXT NOT NULL DEFAULT '[]', result TEXT,
            pr_ref TEXT, pr_head TEXT, pr_state TEXT, created_at INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS team_items_goal ON team_items(goal);
         CREATE TABLE IF NOT EXISTS team_deliveries(
            item TEXT NOT NULL, ask TEXT NOT NULL, kind TEXT NOT NULL, head TEXT NOT NULL DEFAULT '',
            at INTEGER NOT NULL, PRIMARY KEY(item, ask, kind, head));
         INSERT INTO kv(k, v) VALUES('schema', '31') ON CONFLICT(k) DO UPDATE SET v = '31';
         COMMIT;",
    )?;
    Ok(())
}

/// 30: agent follow-ups (designs/2026-12-08-follow-ups 1): the host's row for each one-time job an agent set for itself,
/// which alone holds what the job may do (who set it, owner-requested, source, expiry), and the marks of the jobs the owner
/// made themselves (`owner_routine_marks`: agent + job + task hash). Nothing here is in jobs.json, which the agent can write.
fn migrate_30(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS follow_ups(
            id TEXT PRIMARY KEY, agent TEXT NOT NULL, key TEXT NOT NULL, job_id TEXT NOT NULL,
            trigger_json TEXT NOT NULL, task_hash TEXT NOT NULL, state TEXT NOT NULL,
            set_by_kind TEXT NOT NULL, set_by_run TEXT, owner_requested INTEGER NOT NULL DEFAULT 0,
            urgent INTEGER NOT NULL DEFAULT 0, reason TEXT NOT NULL, topic TEXT,
            source_chat TEXT, source_thread TEXT, source_entry TEXT, source_excerpt TEXT,
            at_ms INTEGER NOT NULL, expires_at INTEGER NOT NULL, until_card TEXT,
            created_at INTEGER NOT NULL, set_at INTEGER, ended_at INTEGER, ended_kind TEXT, ended_why TEXT,
            reply_chat TEXT, reply_entry TEXT);
         CREATE UNIQUE INDEX IF NOT EXISTS follow_ups_set_key ON follow_ups(agent, key) WHERE state = 'set';
         CREATE INDEX IF NOT EXISTS follow_ups_job ON follow_ups(job_id);
         CREATE INDEX IF NOT EXISTS follow_ups_agent ON follow_ups(agent, state);
         CREATE TABLE IF NOT EXISTS owner_routine_marks(
            agent TEXT NOT NULL, job_id TEXT NOT NULL, task_hash TEXT NOT NULL, at INTEGER NOT NULL,
            PRIMARY KEY(agent, job_id));
         INSERT INTO kv(k, v) VALUES('schema', '30') ON CONFLICT(k) DO UPDATE SET v = '30';
         COMMIT;",
    )?;
    Ok(())
}

/// 29: people share (design 2026-12-06-people-share 5.2). A person made for one account (`for_user`, with the base of
/// that account's contact when the person was made), and an invite bound to one account (`for_user`, `made_base`).
/// `token` is kept for a bound invite only (the card carries it), and cleared when the invite is used, revoked or
/// expired; it is never logged. Rows from before are NULL: unbound, as they always were, so there is nothing to backfill.
fn migrate_29(c: &Connection) -> Result<()> {
    add_column(c, "people", "for_user", "TEXT")?;
    add_column(c, "people", "contact_base", "INTEGER")?;
    for table in ["invites", "suspended_invites"] {
        add_column(c, table, "for_user", "TEXT")?;
        add_column(c, table, "made_base", "INTEGER")?;
        add_column(c, table, "token", "TEXT")?;
    }
    // Who ended a contact (`owner`, `other`, `system`): an undo is the owner's only for what the owner ended.
    add_column(c, "pc_contacts", "ender", "TEXT")?;
    c.execute_batch("INSERT INTO kv(k, v) VALUES('schema', '29') ON CONFLICT(k) DO UPDATE SET v = '29';")?;
    Ok(())
}

/// 28: when a membership was first seated (guest onboarding D2-lite): the account showed the invite's token on a device.
fn migrate_28(c: &Connection, version: i64) -> Result<()> {
    // NULL: not yet. Every membership that exists now was accepted with its token before this (a device could not call
    // anything else until it showed it), so each is seated from the day it joined: no device join, because a member whose
    // devices were all removed, or who is mid re-pair, is still a member, and a person with two memberships has both.
    add_column(c, "memberships", "seated_at", "INTEGER")?;
    add_column(c, "suspended_memberships", "seated_at", "INTEGER")?;
    // The cloud account a device was approved for (NULL: not said), so only that account's token seats it.
    add_column(c, "devices", "account", "TEXT")?;
    add_column(c, "suspended_devices", "account", "TEXT")?;
    // Only when this store is below 28: the steps run again on a store that is already there, and a membership added
    // since (not seated until a device shows its token) must stay unseated.
    if version < 28 {
        c.execute_batch(
            "BEGIN;
             UPDATE memberships SET seated_at = created_at WHERE seated_at IS NULL;
             UPDATE suspended_memberships SET seated_at = created_at WHERE seated_at IS NULL;
             COMMIT;",
        )?;
    }
    c.execute_batch("INSERT INTO kv(k, v) VALUES('schema', '28') ON CONFLICT(k) DO UPDATE SET v = '28';")?;
    Ok(())
}

/// The address each invite is for (an email or a phone), in its own table keyed by invite.
fn migrate_27(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS invite_addresses(
            invite_id TEXT PRIMARY KEY, kind TEXT NOT NULL CHECK (kind IN ('email', 'phone')), address TEXT NOT NULL);
         INSERT INTO kv(k, v) VALUES('schema', '27') ON CONFLICT(k) DO UPDATE SET v = '27';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_26(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS pc_topic_msgs(
            msg_id TEXT PRIMARY KEY, topic TEXT NOT NULL, contact_id TEXT NOT NULL, epoch INTEGER NOT NULL,
            at INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS pc_topic_msgs_chat ON pc_topic_msgs(contact_id, epoch, at);
         INSERT INTO kv(k, v) VALUES('schema', '26') ON CONFLICT(k) DO UPDATE SET v = '26';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_25(c: &Connection) -> Result<()> {
    c.execute_batch("BEGIN;")?;
    let has: i64 =
        c.query_row("SELECT COUNT(*) FROM pragma_table_info('entries') WHERE name = 'aside'", [], |r| r.get(0))?;
    if has == 0 {
        c.execute_batch("ALTER TABLE entries ADD COLUMN aside INTEGER NOT NULL DEFAULT 0;")?;
    }
    // The one-time backfill (design 8). It only ever sets the mark, so a repeat changes nothing, and nothing is moved or
    // deleted. Main-lane replies to an aside prompt stay visible: nothing stored proves they share the prompt's turn.
    c.execute_batch(&format!(
        "UPDATE entries SET aside = 1 WHERE aside = 0 AND bot_id IN ({OWNER_CHATS}) AND (
            (kind = 'user' AND (
               json_extract(data, '$.prompter.kind') IN ('manager', 'schedule', 'agent', 'person')
               OR (json_extract(data, '$.prompter.kind') IS NULL AND (
                    json_extract(data, '$.thread.originLabel') LIKE 'scheduled%'
                 OR json_extract(data, '$.thread.originLabel') LIKE 'asked by%'
                 OR json_extract(data, '$.thread.originLabel') LIKE 'asked from a terminal%'
                 OR json_extract(data, '$.thread.originLabel') LIKE 'helper of%'))))
            OR (kind = 'notice' AND (json_type(data, '$.routineId') IS NOT NULL
                 OR json_type(data, '$.coreTurn') IS NOT NULL OR json_type(data, '$.botMessage') = 'object')));
         UPDATE entries SET aside = 1 WHERE aside = 0 AND thread_id IS NOT NULL AND bot_id IN ({OWNER_CHATS})
           AND EXISTS (SELECT 1 FROM entries root WHERE root.id = entries.thread_id AND root.bot_id = entries.bot_id
                       AND root.aside = 1);
         INSERT INTO kv(k, v) VALUES('schema', '25') ON CONFLICT(k) DO UPDATE SET v = '25';
         COMMIT;"
    ))?;
    Ok(())
}

/// Adds `column` to `table` unless it is there: steps from 13 on run again, so an `ALTER` must not fail the second time.
fn add_column(c: &Connection, table: &str, column: &str, ty: &str) -> Result<()> {
    let has: i64 =
        c.query_row(&format!("SELECT COUNT(*) FROM pragma_table_info('{table}') WHERE name = '{column}'"), [], |r| {
            r.get(0)
        })?;
    if has == 0 {
        c.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {ty};"))?;
    }
    Ok(())
}

fn migrate_23(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS pc_agents(
            contact_id TEXT NOT NULL, agent TEXT NOT NULL, level TEXT NOT NULL, applied TEXT,
            joined_at INTEGER NOT NULL, PRIMARY KEY(contact_id, agent));
         CREATE TABLE IF NOT EXISTS pc_agent_runs(
            msg_id TEXT NOT NULL, agent TEXT NOT NULL, contact_id TEXT NOT NULL, epoch INTEGER NOT NULL,
            chat_id TEXT, turn INTEGER, state TEXT NOT NULL DEFAULT 'running', PRIMARY KEY(msg_id, agent));
         CREATE INDEX IF NOT EXISTS pc_agent_runs_turn ON pc_agent_runs(chat_id, turn);
         INSERT INTO kv(k, v) VALUES('schema', '23') ON CONFLICT(k) DO UPDATE SET v = '23';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_22(c: &Connection) -> Result<()> {
    // NULL epoch: a binding made before contacts, taken as the contact's current epoch at its first sync.
    add_column(c, "memberships", "contact_epoch", "INTEGER")?;
    add_column(c, "suspended_memberships", "contact_epoch", "INTEGER")?;
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS pc_contacts(
            user_id TEXT PRIMARY KEY, contact_id TEXT NOT NULL, epoch INTEGER NOT NULL, base INTEGER NOT NULL,
            live INTEGER NOT NULL, pgen INTEGER NOT NULL DEFAULT 0, ended_by TEXT, pulled_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS pc_messages(
            msg_id TEXT PRIMARY KEY, contact_id TEXT NOT NULL, epoch INTEGER NOT NULL, sender_user_id TEXT NOT NULL,
            sender_key TEXT NOT NULL, sender_device TEXT, plaintext TEXT NOT NULL, sent_at INTEGER NOT NULL,
            received_at INTEGER NOT NULL, state TEXT NOT NULL DEFAULT 'ok');
         CREATE INDEX IF NOT EXISTS pc_messages_contact ON pc_messages(contact_id, sent_at);
         CREATE TABLE IF NOT EXISTS pc_read(contact_id TEXT PRIMARY KEY, read_through INTEGER NOT NULL DEFAULT 0);
         INSERT INTO kv(k, v) VALUES('schema', '22') ON CONFLICT(k) DO UPDATE SET v = '22';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_24(c: &Connection) -> Result<()> {
    // Run again by a test that sets the version back, so a column already there is left alone.
    let has: i64 =
        c.query_row("SELECT COUNT(*) FROM pragma_table_info('entries') WHERE name = 'topic_id'", [], |r| r.get(0))?;
    c.execute_batch("BEGIN;")?;
    if has == 0 {
        c.execute_batch("ALTER TABLE entries ADD COLUMN topic_id TEXT;")?;
    }
    c.execute_batch(
        "CREATE INDEX IF NOT EXISTS entries_topic ON entries(topic_id, created_at) WHERE topic_id IS NOT NULL;
         CREATE TABLE IF NOT EXISTS topics(
            id TEXT PRIMARY KEY, kind TEXT NOT NULL CHECK (kind IN ('thread', 'pr', 'schedule', 'small')),
            title TEXT NOT NULL,
            title_src TEXT NOT NULL CHECK (title_src IN ('owner', 'summary', 'agent', 'prompt', 'fallback')),
            project TEXT, key TEXT UNIQUE, merged_into TEXT,
            created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS thread_topics(
            bot TEXT NOT NULL, thread TEXT NOT NULL, topic TEXT NOT NULL, PRIMARY KEY(bot, thread));
         CREATE TABLE IF NOT EXISTS topic_prs(
            topic TEXT NOT NULL, repo TEXT NOT NULL, pr INTEGER NOT NULL, state TEXT, merged_at INTEGER,
            PRIMARY KEY(topic, repo, pr));
         DROP TABLE IF EXISTS work_items;
         DROP TABLE IF EXISTS work_members;
         INSERT INTO kv(k, v) VALUES('schema', '24') ON CONFLICT(k) DO UPDATE SET v = '24';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_21(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS posts(
            id TEXT PRIMARY KEY, rev INTEGER NOT NULL, fold_key TEXT NOT NULL UNIQUE, agent TEXT NOT NULL,
            kind TEXT NOT NULL, title TEXT NOT NULL, line TEXT NOT NULL DEFAULT '', attachment TEXT,
            items TEXT NOT NULL DEFAULT '[]', fact_at INTEGER NOT NULL, fact_id TEXT NOT NULL,
            streak INTEGER NOT NULL DEFAULT 0, source_chat TEXT NOT NULL, source_thread TEXT, source_entry TEXT,
            \"by\" TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, liked_at INTEGER,
            noted_at INTEGER, hidden_at INTEGER);
         CREATE INDEX IF NOT EXISTS posts_feed ON posts(hidden_at, updated_at DESC);
         CREATE INDEX IF NOT EXISTS posts_rev ON posts(rev);
         CREATE INDEX IF NOT EXISTS entries_kind_at ON entries(kind, created_at);
         INSERT INTO kv(k, v) VALUES('schema', '21') ON CONFLICT(k) DO UPDATE SET v = '21';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_20(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS invite_rooms(
            invite_id TEXT NOT NULL, room TEXT NOT NULL, done_at INTEGER, PRIMARY KEY(invite_id, room));
         INSERT INTO kv(k, v) VALUES('schema', '20') ON CONFLICT(k) DO UPDATE SET v = '20';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_19(c: &Connection) -> Result<()> {
    // Run again by a test that sets the version back, so a column already there is left alone.
    let has: i64 =
        c.query_row("SELECT COUNT(*) FROM pragma_table_info('entries') WHERE name = 'origin_gen'", [], |r| r.get(0))?;
    c.execute_batch("BEGIN;")?;
    if has == 0 {
        c.execute_batch("ALTER TABLE entries ADD COLUMN origin_gen INTEGER;")?;
    }
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS room_people(
            room TEXT NOT NULL, person TEXT NOT NULL, joined_gen INTEGER NOT NULL, left_gen INTEGER,
            PRIMARY KEY(room, joined_gen));
         CREATE UNIQUE INDEX IF NOT EXISTS room_people_open ON room_people(room, person) WHERE left_gen IS NULL;
         INSERT INTO kv(k, v) VALUES('schema', '19') ON CONFLICT(k) DO UPDATE SET v = '19';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_18(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS session_grants(
            id TEXT PRIMARY KEY, agent TEXT NOT NULL, run_session TEXT NOT NULL, claude_session TEXT NOT NULL DEFAULT '',
            kind TEXT NOT NULL, rule TEXT NOT NULL, settings TEXT NOT NULL DEFAULT '', card_id TEXT NOT NULL UNIQUE,
            entry_id TEXT, state TEXT NOT NULL CHECK (state IN ('live','removed','ended')), end_reason TEXT,
            created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL, ended_at INTEGER, tools TEXT NOT NULL DEFAULT '[]');
         CREATE INDEX IF NOT EXISTS session_grants_live ON session_grants(agent, run_session) WHERE state = 'live';
         INSERT INTO kv(k, v) VALUES('schema', '18') ON CONFLICT(k) DO UPDATE SET v = '18';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_15(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS room_secrets(
            id TEXT PRIMARY KEY,
            room TEXT NOT NULL,
            sender_kind TEXT NOT NULL CHECK(sender_kind IN ('owner','agent')), sender TEXT NOT NULL,
            recipient_kind TEXT NOT NULL CHECK(recipient_kind IN ('agent','bot')), recipient TEXT NOT NULL,
            agent TEXT,
            label TEXT,
            notice_seq INTEGER,
            created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL,
            state TEXT NOT NULL CHECK(state IN ('pending','taking','taken','expired','dropped')), done_at INTEGER);
         CREATE INDEX IF NOT EXISTS room_secrets_by_recipient ON room_secrets(recipient, state);
         INSERT INTO kv(k, v) VALUES('schema', '15') ON CONFLICT(k) DO UPDATE SET v = '15';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_17(c: &Connection) -> Result<()> {
    // Run again by a test that sets the version back, so a column already there is left alone.
    let has: i64 =
        c.query_row("SELECT COUNT(*) FROM pragma_table_info('push_tickets') WHERE name = 'voip_ticket'", [], |r| {
            r.get(0)
        })?;
    c.execute_batch("BEGIN;")?;
    if has == 0 {
        c.execute_batch("ALTER TABLE push_tickets ADD COLUMN voip_ticket TEXT;")?;
    }
    c.execute_batch("INSERT INTO kv(k, v) VALUES('schema', '17') ON CONFLICT(k) DO UPDATE SET v = '17'; COMMIT;")?;
    Ok(())
}

fn migrate_16(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS suspended_devices(
            key TEXT PRIMARY KEY, name TEXT NOT NULL, platform TEXT NOT NULL, source TEXT NOT NULL, grant_id TEXT,
            scopes TEXT NOT NULL, lease_until INTEGER, created_at INTEGER NOT NULL, last_seen_at INTEGER,
            person_id TEXT NOT NULL, proven INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS suspended_memberships(
            membership_id TEXT PRIMARY KEY, user_id TEXT NOT NULL, person_id TEXT NOT NULL,
            invite_id TEXT NOT NULL, created_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS suspended_invites(
            invite_id TEXT PRIMARY KEY, person_id TEXT NOT NULL, token_hash TEXT NOT NULL,
            agents TEXT NOT NULL, created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL,
            used_at INTEGER, revoked_at INTEGER);
         CREATE TABLE IF NOT EXISTS handle_revokes(
            handle TEXT PRIMARY KEY, revoked INTEGER NOT NULL, at INTEGER NOT NULL);
         INSERT INTO kv(k, v) VALUES('schema', '16') ON CONFLICT(k) DO UPDATE SET v = '16';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_14(c: &Connection) -> Result<()> {
    // Run again by a test that sets the version back, so a column already there is left alone.
    let has = |col: &str| -> Result<bool> {
        Ok(c.query_row("SELECT COUNT(*) FROM pragma_table_info('conversations') WHERE name = ?1", [col], |r| {
            r.get::<_, i64>(0)
        })? > 0)
    };
    for col in ["ended_why", "opening"] {
        if !has(col)? {
            c.execute_batch(&format!("ALTER TABLE conversations ADD COLUMN {col} TEXT;"))?;
        }
    }
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS room_bots(
            room TEXT NOT NULL, bot_id TEXT NOT NULL, point_seq INTEGER NOT NULL, point_rev INTEGER NOT NULL,
            added_at INTEGER NOT NULL, PRIMARY KEY(room, bot_id));",
    )?;
    // Bots in a room today lose its back history: their point is now.
    c.execute(
        "INSERT OR IGNORE INTO room_bots(room, bot_id, point_seq, point_rev, added_at)
         SELECT b.id, m.value, (SELECT COALESCE(MAX(seq), 0) FROM entries),
                (SELECT COALESCE(CAST(v AS INTEGER), 0) FROM kv WHERE k = 'rev'), ?1
         FROM bots b, json_each(b.config, '$.members') m
         WHERE b.deleted = 0 AND json_extract(b.config, '$.kind') = 'group'
           AND m.value IN (SELECT bot_id FROM bot_guests)",
        [super::now_ms()],
    )?;
    c.execute_batch(
        "INSERT INTO kv(k, v) VALUES('schema', '14') ON CONFLICT(k) DO UPDATE SET v = '14';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_13(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS peers_in(
            computer_id TEXT PRIMARY KEY, name TEXT NOT NULL, device_key TEXT NOT NULL UNIQUE, epoch TEXT NOT NULL,
            grant_id TEXT NOT NULL, paired_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS peers_out(
            computer_id TEXT PRIMARY KEY, name TEXT NOT NULL, sign_key TEXT NOT NULL, device_key TEXT NOT NULL,
            request_id TEXT, epoch TEXT, grant_id TEXT,
            state TEXT NOT NULL CHECK (state IN ('pending','paired')), created_at INTEGER NOT NULL);
         INSERT INTO kv(k, v) VALUES('schema', '13') ON CONFLICT(k) DO UPDATE SET v = '13';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_12(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         ALTER TABLE bot_guests ADD COLUMN turn_timeout_s INTEGER NOT NULL DEFAULT 300;
         ALTER TABLE bot_guests ADD COLUMN wake_profile TEXT;
         INSERT INTO kv(k, v) VALUES('schema', '12') ON CONFLICT(k) DO UPDATE SET v = '12';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_11(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS conversations(
            id TEXT PRIMARY KEY, chat TEXT NOT NULL, thread TEXT NOT NULL DEFAULT '', epoch INTEGER NOT NULL,
            budget INTEGER NOT NULL, left INTEGER NOT NULL,
            state TEXT NOT NULL CHECK (state IN ('open','ended','stopped')),
            opened_by TEXT NOT NULL, opened_at INTEGER NOT NULL, last_at INTEGER NOT NULL,
            queue TEXT NOT NULL DEFAULT '{}');
         CREATE UNIQUE INDEX IF NOT EXISTS conversations_open ON conversations(chat, thread) WHERE state = 'open';
         CREATE INDEX IF NOT EXISTS conversations_lane ON conversations(chat, thread, epoch);
         INSERT INTO kv(k, v) VALUES('schema', '11') ON CONFLICT(k) DO UPDATE SET v = '11';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_10(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         ALTER TABLE cards ADD COLUMN applied_at INTEGER;
         UPDATE cards SET applied_at = resumed_at WHERE resumed_at IS NOT NULL;
         INSERT INTO kv(k, v) VALUES('schema', '10') ON CONFLICT(k) DO UPDATE SET v = '10';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_9(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         ALTER TABLE cards ADD COLUMN answerable_by TEXT;
         ALTER TABLE cards ADD COLUMN in_grants INTEGER NOT NULL DEFAULT 0;
         UPDATE cards SET answerable_by = person, in_grants = 1 WHERE approver = 'member';
         INSERT INTO kv(k, v) VALUES('schema', '9') ON CONFLICT(k) DO UPDATE SET v = '9';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_8(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         ALTER TABLE cards ADD COLUMN reply_to TEXT;
         ALTER TABLE cards ADD COLUMN asked_by TEXT;
         INSERT INTO kv(k, v) VALUES('schema', '8') ON CONFLICT(k) DO UPDATE SET v = '8';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_7(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS cards(
            id TEXT PRIMARY KEY, session TEXT NOT NULL, source TEXT NOT NULL CHECK (source IN ('acp','run')),
            bot_id TEXT, run_id TEXT, entry_id TEXT, person TEXT NOT NULL DEFAULT '', agent TEXT NOT NULL DEFAULT '',
            approver TEXT NOT NULL CHECK (approver IN ('owner','member')), tool TEXT NOT NULL, input TEXT NOT NULL,
            resource TEXT NOT NULL, shown TEXT NOT NULL DEFAULT '', scope TEXT NOT NULL DEFAULT 'once',
            state TEXT NOT NULL CHECK (state IN ('pending','live','parked','approved','denied','expired','withdrawn','used')),
            created_at INTEGER NOT NULL, deadline INTEGER NOT NULL, answer TEXT, allowed INTEGER, answered_by TEXT,
            answered_at INTEGER, answered_parked INTEGER NOT NULL DEFAULT 0, granted_at INTEGER, resumed_at INTEGER,
            used_by_ask INTEGER NOT NULL DEFAULT 0);
         CREATE UNIQUE INDEX IF NOT EXISTS cards_open ON cards(session, resource)
            WHERE state IN ('pending','live','parked');
         CREATE INDEX IF NOT EXISTS cards_entry ON cards(entry_id);
         CREATE INDEX IF NOT EXISTS cards_person ON cards(person, state);
         INSERT INTO kv(k, v) VALUES('schema', '7') ON CONFLICT(k) DO UPDATE SET v = '7';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_6(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS bot_guests(
            bot_id TEXT PRIMARY KEY, person_id TEXT NOT NULL UNIQUE, owner_person TEXT, name TEXT NOT NULL,
            provider TEXT NOT NULL DEFAULT 'other', agents TEXT NOT NULL,
            state TEXT NOT NULL CHECK (state IN ('invited','joining','pending','active','denied','revoked')),
            device_key TEXT, cloud_device TEXT, rate_per_hour INTEGER NOT NULL DEFAULT 60,
            concurrent INTEGER NOT NULL DEFAULT 2, created_at INTEGER NOT NULL, joined_at INTEGER, decided_at INTEGER,
            decided_by TEXT, last_seen_at INTEGER, revoked_at INTEGER, revoked_why TEXT);
         CREATE INDEX IF NOT EXISTS bot_guests_owner ON bot_guests(owner_person);
         CREATE UNIQUE INDEX IF NOT EXISTS bot_guests_device ON bot_guests(device_key)
            WHERE device_key IS NOT NULL AND revoked_at IS NULL;
         CREATE TABLE IF NOT EXISTS bot_invites(
            invite_id TEXT PRIMARY KEY, bot_id TEXT NOT NULL REFERENCES bot_guests(bot_id), token_hash TEXT NOT NULL,
            created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL, used_at INTEGER, revoked_at INTEGER);
         CREATE TABLE IF NOT EXISTS bot_conversations(
            conversation_id TEXT PRIMARY KEY, bot_id TEXT NOT NULL REFERENCES bot_guests(bot_id),
            agent TEXT NOT NULL, chat_bot_id TEXT NOT NULL, thread_root TEXT NOT NULL, external_ref TEXT,
            room_id TEXT, speaker TEXT, origin_label TEXT NOT NULL, created_at INTEGER NOT NULL,
            last_at INTEGER NOT NULL);
         CREATE UNIQUE INDEX IF NOT EXISTS bot_conv_ref ON bot_conversations(bot_id, external_ref)
            WHERE external_ref IS NOT NULL;
         CREATE INDEX IF NOT EXISTS bot_conv_bot ON bot_conversations(bot_id, last_at);
         CREATE INDEX IF NOT EXISTS bot_conv_thread ON bot_conversations(chat_bot_id, thread_root);
         ALTER TABLE people ADD COLUMN auto_bots INTEGER NOT NULL DEFAULT 0;
         INSERT INTO kv(k, v) VALUES('schema', '6') ON CONFLICT(k) DO UPDATE SET v = '6';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_5(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         ALTER TABLE devices ADD COLUMN person_id TEXT;
         ALTER TABLE devices ADD COLUMN proven INTEGER NOT NULL DEFAULT 0;
         CREATE TABLE IF NOT EXISTS invites(
            invite_id TEXT PRIMARY KEY, person_id TEXT NOT NULL, token_hash TEXT NOT NULL,
            agents TEXT NOT NULL, created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL,
            used_at INTEGER, revoked_at INTEGER);
         CREATE TABLE IF NOT EXISTS people(
            person_id TEXT PRIMARY KEY, name TEXT NOT NULL, agents TEXT NOT NULL DEFAULT '{}',
            projects TEXT NOT NULL DEFAULT '[]', made TEXT NOT NULL DEFAULT '[]', created_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS memberships(
            membership_id TEXT PRIMARY KEY, user_id TEXT NOT NULL, person_id TEXT NOT NULL,
            invite_id TEXT NOT NULL, created_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS audit(
            id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, person_id TEXT NOT NULL,
            device_key TEXT NOT NULL, method TEXT NOT NULL, target TEXT, allowed INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS audit_at ON audit(at);
         INSERT INTO kv(k, v) VALUES('schema', '5') ON CONFLICT(k) DO UPDATE SET v = '5';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_4(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         ALTER TABLE entries ADD COLUMN thread_id TEXT;
         CREATE INDEX IF NOT EXISTS entries_thread ON entries(bot_id, thread_id, seq);
         DELETE FROM kv WHERE k GLOB 'context.*';
         INSERT INTO kv(k, v) VALUES('schema', '4') ON CONFLICT(k) DO UPDATE SET v = '4';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_3(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         DROP TABLE IF EXISTS devices;
         CREATE TABLE devices(
            key TEXT PRIMARY KEY, name TEXT NOT NULL, platform TEXT NOT NULL,
            source TEXT NOT NULL, grant_id TEXT, scopes TEXT NOT NULL,
            lease_until INTEGER, created_at INTEGER NOT NULL, last_seen_at INTEGER);
         CREATE TABLE IF NOT EXISTS push_tickets(
            ticket TEXT PRIMARY KEY, device_key TEXT NOT NULL, push_key TEXT, ctx TEXT, name TEXT,
            created_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS activity_tickets(
            ticket TEXT PRIMARY KEY, bot_id TEXT NOT NULL, device_key TEXT NOT NULL, created_at INTEGER NOT NULL);
         INSERT INTO kv(k, v) VALUES('schema', '3') ON CONFLICT(k) DO UPDATE SET v = '3';
         COMMIT;",
    )?;
    Ok(())
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let c = Connection::open(path)?;
        c.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA secure_delete=ON;
             CREATE TABLE IF NOT EXISTS kv(k TEXT PRIMARY KEY, v TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS bots(
                id TEXT PRIMARY KEY, rev INTEGER NOT NULL, deleted INTEGER NOT NULL DEFAULT 0,
                config TEXT NOT NULL, session_id TEXT, read_rev INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE IF NOT EXISTS entries(
                seq INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT UNIQUE NOT NULL, bot_id TEXT NOT NULL,
                rev INTEGER NOT NULL, kind TEXT NOT NULL, turn INTEGER NOT NULL, data TEXT NOT NULL,
                created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
             CREATE INDEX IF NOT EXISTS entries_rev ON entries(rev);
             CREATE INDEX IF NOT EXISTS entries_bot ON entries(bot_id, seq);",
        )?;
        migrate(&c)?;
        kith_mem::schema::migrate(&c)?;
        // A test never talks to a daemon: its vault is an in-memory stand-in for the core's envelope, open for a memory
        // store and locked until `unlock` for a file one, as the real one is.
        #[cfg(test)]
        let vault = crate::market::vault::memory::vault(path == Path::new(":memory:"));
        #[cfg(not(test))]
        let vault = crate::market::vault::Vault::new();
        Ok(Self { db: Mutex::new(c), connector_lock: Mutex::new(()), vault })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_five_adds_people_and_keeps_existing_devices_as_the_owners() {
        let dir = std::env::temp_dir().join(format!("kith-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("t.db");
        {
            let s = Store::open(&db).unwrap();
            drop(s);
            let c = Connection::open(&db).unwrap();
            // Back to a version-4 database: no person column, no people tables.
            c.execute_batch(
                "DROP TABLE invites; DROP TABLE people; DROP TABLE memberships; DROP TABLE audit;
                 ALTER TABLE devices DROP COLUMN account; ALTER TABLE devices DROP COLUMN proven; ALTER TABLE devices DROP COLUMN person_id;
                 ALTER TABLE cards DROP COLUMN reply_to; ALTER TABLE cards DROP COLUMN asked_by;
                 ALTER TABLE cards DROP COLUMN answerable_by; ALTER TABLE cards DROP COLUMN in_grants;
                 ALTER TABLE cards DROP COLUMN applied_at;
                 ALTER TABLE bot_guests DROP COLUMN turn_timeout_s; ALTER TABLE bot_guests DROP COLUMN wake_profile;
                 INSERT INTO devices VALUES('old', 'Phone', 'ios', 'local', NULL, '[\"control\"]', NULL, 1, NULL);
                 UPDATE kv SET v = '4' WHERE k = 'schema';",
            )
            .unwrap();
        }
        let s = Store::open(&db).unwrap();
        assert_eq!(s.kv_get("schema").as_deref(), Some(SCHEMA.to_string().as_str()));
        assert_eq!(s.device("old").unwrap().person_id, None, "an old device is the owner's");
        assert!(s.invites().unwrap().is_empty() && s.people().unwrap().is_empty());
    }

    #[test]
    fn schema_eleven_adds_conversations_to_an_existing_v10_database() {
        let dir = std::env::temp_dir().join(format!("kith-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("t.db");
        {
            let s = Store::open(&db).unwrap();
            drop(s);
            let c = Connection::open(&db).unwrap();
            c.execute_batch(
                "DROP TABLE conversations; ALTER TABLE bot_guests DROP COLUMN turn_timeout_s;
                 ALTER TABLE bot_guests DROP COLUMN wake_profile; UPDATE kv SET v = '10' WHERE k = 'schema';",
            )
            .unwrap();
        }
        let s = Store::open(&db).unwrap();
        assert_eq!(s.kv_get("schema").as_deref(), Some(SCHEMA.to_string().as_str()));
        let lane = crate::store::Lane::main("g");
        assert_eq!(s.lane_epoch(&lane), 0);
        let conv = s.open_conversation(&lane, 10, "owner").unwrap();
        assert_eq!((conv.epoch, conv.left), (1, 10));
        drop(s);
        let s = Store::open(&db).unwrap();
        assert_eq!(s.open_conversations().unwrap().len(), 1, "reopening keeps the table and its rows");
    }

    #[test]
    fn the_unread_floor_is_set_at_the_upgrade_and_no_later_one_moves_it() {
        use crate::store::{EntryKind, Lane, ReadScope};
        let dir = std::env::temp_dir().join(format!("kith-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("t.db");
        let room = Lane::main("g");
        let said = |s: &Store, text: &str| {
            let data = serde_json::json!({"text": text, "status": "sent", "sender": {"person": "sam"}});
            s.insert_entry_from_gen(&room, EntryKind::User, 1, &data, 1, 1).unwrap();
        };
        let owner = |s: &Store| s.unread("g", 0, ReadScope::All);
        let tom = |s: &Store| s.room_unread("g", "tom", 1, &["tom".to_owned()]).0;
        {
            let s = Store::open(&db).unwrap();
            said(&s, "from before");
            drop(s);
            let c = Connection::open(&db).unwrap();
            c.execute_batch("DELETE FROM kv WHERE k = 'unread.floor'; UPDATE kv SET v = '42' WHERE k = 'schema';")
                .unwrap();
            c.execute("INSERT INTO bots(id, config, rev, read_rev) VALUES('g', '{\"kind\":\"group\"}', 0, 0)", [])
                .unwrap();
        }
        let s = Store::open(&db).unwrap();
        assert_eq!((owner(&s), tom(&s)), (0, 0), "an upgrade shows no old unread");
        said(&s, "after");
        assert_eq!((owner(&s), tom(&s)), (1, 1));
        let floor = s.kv_get("unread.floor");
        // A later upgrade runs this step again.
        s.kv_set("schema", "42").unwrap();
        drop(s);
        let s = Store::open(&db).unwrap();
        assert_eq!(s.kv_get("unread.floor"), floor);
        assert_eq!((owner(&s), tom(&s)), (1, 1), "what was unread still is");
    }

    #[test]
    fn schema_thirteen_adds_the_peer_tables_to_a_v12_database() {
        let dir = std::env::temp_dir().join(format!("kith-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("t.db");
        {
            let s = Store::open(&db).unwrap();
            drop(s);
            let c = Connection::open(&db).unwrap();
            c.execute_batch("DROP TABLE peers_in; DROP TABLE peers_out; UPDATE kv SET v = '12' WHERE k = 'schema';")
                .unwrap();
        }
        let s = Store::open(&db).unwrap();
        assert_eq!(s.kv_get("schema").as_deref(), Some(SCHEMA.to_string().as_str()));
        assert!(s.peers_in().unwrap().is_empty() && s.peers_out().unwrap().is_empty());
    }

    #[test]
    fn migrations_replace_the_old_ticket_table_and_add_threads() {
        let dir = std::env::temp_dir().join(format!("kith-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("t.db");
        {
            let c = Connection::open(&db).unwrap();
            c.execute_batch(
                "CREATE TABLE kv(k TEXT PRIMARY KEY, v TEXT NOT NULL);
                 CREATE TABLE devices(ticket TEXT PRIMARY KEY, name TEXT, created_at INTEGER NOT NULL);
                 INSERT INTO devices VALUES('old', 'iPhone', 1);",
            )
            .unwrap();
        }
        let s = Store::open(&db).unwrap();
        assert!(s.devices().unwrap().is_empty());
        assert_eq!(s.kv_get("schema").as_deref(), Some(SCHEMA.to_string().as_str()));
        assert!(s.thread("b", "root", 10).unwrap().is_empty(), "entries have a thread column");
        assert!(s.push_tickets().is_empty(), "push tickets have a voip column");
        drop(s);
        let s = Store::open(&db).unwrap();
        assert!(s.devices().unwrap().is_empty(), "reopening keeps the new table");
    }

    #[test]
    fn schema_twenty_two_adds_the_contact_epoch_and_the_contact_tables_and_runs_again_harmlessly() {
        let dir = std::env::temp_dir().join(format!("kith-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("t.db");
        {
            let s = Store::open(&db).unwrap();
            drop(s);
            let c = Connection::open(&db).unwrap();
            c.execute_batch(
                "DROP TABLE pc_contacts; DROP TABLE pc_messages; DROP TABLE pc_read;
                 ALTER TABLE memberships DROP COLUMN seated_at;
                 ALTER TABLE suspended_memberships DROP COLUMN seated_at;
                 ALTER TABLE memberships DROP COLUMN contact_epoch;
                 ALTER TABLE suspended_memberships DROP COLUMN contact_epoch;
                 INSERT INTO memberships VALUES('m1', 'user_a', 'sam', 'i1', 1);
                 UPDATE kv SET v = '21' WHERE k = 'schema';",
            )
            .unwrap();
        }
        let s = Store::open(&db).unwrap();
        assert_eq!(s.kv_get("schema").as_deref(), Some(SCHEMA.to_string().as_str()));
        assert_eq!(s.membership_epoch("m1").unwrap(), None, "a binding from before contacts has no epoch");
        // A repeat of the step (the version set back) leaves the columns and tables as they are.
        drop(s);
        Connection::open(&db).unwrap().execute_batch("UPDATE kv SET v = '21' WHERE k = 'schema';").unwrap();
        let s = Store::open(&db).unwrap();
        assert_eq!(s.kv_get("schema").as_deref(), Some(SCHEMA.to_string().as_str()));
        assert_eq!(s.contacts().unwrap(), vec![]);
        let c = Connection::open(&db).unwrap();
        for table in ["suspended_memberships", "memberships"] {
            let n: i64 = c
                .query_row(
                    &format!("SELECT COUNT(*) FROM pragma_table_info('{table}') WHERE name = 'contact_epoch'"),
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(n, 1, "{table}");
        }
    }

    #[test]
    fn schema_twenty_four_adds_topics_and_the_topic_column_to_a_v22_and_a_v23_database() {
        for from in ["22", "23"] {
            let dir = std::env::temp_dir().join(format!("kith-test-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            let db = dir.join("t.db");
            {
                let s = Store::open(&db).unwrap();
                drop(s);
                let c = Connection::open(&db).unwrap();
                c.execute_batch(
                &format!("DROP INDEX entries_topic; ALTER TABLE entries DROP COLUMN topic_id;
                 DROP TABLE topics; DROP TABLE thread_topics; DROP TABLE topic_prs; UPDATE kv SET v = '{from}' WHERE k = 'schema';
                 INSERT INTO bots(id, rev, config) VALUES('b', 1, '{{}}');
                 INSERT INTO entries(id, bot_id, rev, kind, turn, data, created_at, updated_at)
                 VALUES('old', 'b', 2, 'user', 1, '{{}}', 1, 1);"),
            )
            .unwrap();
            }
            let s = Store::open(&db).unwrap();
            assert_eq!(s.kv_get("schema").as_deref(), Some(SCHEMA.to_string().as_str()));
            assert_eq!(s.entry("old").unwrap().topic_id, None, "old rows are plain chat");
            let job = s.job_topic("b", "daily", "daily").unwrap();
            drop(s);
            let s = Store::open(&db).unwrap();
            assert!(s.topic(&job).is_some(), "reopening keeps the new tables");
        }
    }

    #[test]
    fn schema_twenty_seven_adds_invite_addresses_to_a_v26_database() {
        let dir = std::env::temp_dir().join(format!("kith-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("t.db");
        {
            let s = Store::open(&db).unwrap();
            drop(s);
            let c = Connection::open(&db).unwrap();
            c.execute_batch("DROP TABLE invite_addresses; UPDATE kv SET v = '26' WHERE k = 'schema';").unwrap();
        }
        let s = Store::open(&db).unwrap();
        assert_eq!(s.kv_get("schema").as_deref(), Some(SCHEMA.to_string().as_str()));
        drop(s);
        let c = Connection::open(&db).unwrap();
        let tables: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'invite_addresses'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, 1, "a store at 26 gets the invite_addresses table when it reopens");
    }

    #[test]
    fn schema_twenty_eight_seats_every_membership_in_both_tables_and_a_rerun_changes_nothing() {
        use crate::store::Membership;
        let dir = std::env::temp_dir().join(format!("kith-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("t.db");
        {
            let s = Store::open(&db).unwrap();
            let member = |id: &str, person: &str, invite: &str| Membership {
                membership_id: id.into(),
                user_id: format!("user_{id}"),
                person_id: person.into(),
                invite_id: invite.into(),
                created_at: 7,
            };
            // sam: two memberships; ben: one and no device at all; cy: one that a revoke set aside.
            for m in [member("m1", "sam", "i1"), member("m2", "sam", "i2"), member("m3", "ben", "i3")] {
                s.add_membership(&m).unwrap();
            }
            drop(s);
            let c = Connection::open(&db).unwrap();
            c.execute_batch(
                "INSERT INTO suspended_memberships(membership_id, user_id, person_id, invite_id, created_at)
                   VALUES('m4', 'user_m4', 'cy', 'i4', 9);
                 UPDATE memberships SET seated_at = NULL; UPDATE suspended_memberships SET seated_at = NULL;
                 UPDATE kv SET v = '27' WHERE k = 'schema';",
            )
            .unwrap();
        }
        let s = Store::open(&db).unwrap();
        assert_eq!(s.kv_get("schema").as_deref(), Some(SCHEMA.to_string().as_str()));
        assert!(s.membership_seated("sam", "i1") && s.membership_seated("sam", "i2"));
        assert!(s.membership_seated("ben", "i3"), "a member with no device is still a member");
        drop(s);
        let seated = |sql: &str| -> Vec<(String, i64)> {
            let c = Connection::open(&db).unwrap();
            let mut st = c.prepare(sql).unwrap();
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
        };
        assert_eq!(seated("SELECT membership_id, seated_at FROM suspended_memberships"), [("m4".to_owned(), 9)]);
        // The step run again (the version set back) keeps what it set: seated_at is the join day, not now.
        Connection::open(&db).unwrap().execute_batch("UPDATE kv SET v = '27' WHERE k = 'schema';").unwrap();
        let s = Store::open(&db).unwrap();
        assert_eq!(s.kv_get("schema").as_deref(), Some(SCHEMA.to_string().as_str()));
        assert_eq!(seated("SELECT membership_id, seated_at FROM memberships ORDER BY 1").len(), 3);
        assert!(seated("SELECT membership_id, seated_at FROM memberships").iter().all(|(_, t)| *t == 7));
    }

    #[test]
    fn schema_twenty_eight_leaves_a_membership_added_at_28_unseated_after_a_reopen() {
        use crate::store::Membership;
        let dir = std::env::temp_dir().join(format!("kith-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("t.db");
        let s = Store::open(&db).unwrap();
        s.add_membership(&Membership {
            membership_id: "m1".into(),
            user_id: "user_m1".into(),
            person_id: "sam".into(),
            invite_id: "i1".into(),
            created_at: 7,
        })
        .unwrap();
        drop(s);
        // A host restart opens the store again: the membership no device has proven stays unseated.
        let s = Store::open(&db).unwrap();
        assert!(!s.membership_seated("sam", "i1"));
    }

    #[test]
    fn schema_thirty_two_keeps_a_goals_seen_mark_on_a_store_already_at_33() {
        let dir = std::env::temp_dir().join(format!("kith-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("t.db");
        let s = Store::open(&db).unwrap();
        s.exec_for_test(
            "INSERT INTO entries(id, bot_id, thread_id, rev, kind, turn, data, created_at, updated_at)
             VALUES('e1', 'room', 'th', 1, 'user', 1, '{}', 1, 1), ('e2', 'room', 'th', 1, 'user', 1, '{}', 1, 1);
             INSERT INTO team_goals(id, room, thread, lead, title, state, lead_seen_seq, created_at, updated_at)
             VALUES('g1', 'room', 'th', 'lead', 'Goal', 'open', 1, 1, 1);
             UPDATE kv SET v = '33' WHERE k = 'schema';",
        );
        drop(s);
        let seen = |db: &Path| -> i64 {
            Connection::open(db).unwrap().query_row("SELECT lead_seen_seq FROM team_goals", [], |r| r.get(0)).unwrap()
        };
        // A store at 33 only needs 34: the lead has not seen the second line, and still has not.
        let s = Store::open(&db).unwrap();
        assert_eq!(s.kv_get("schema").as_deref(), Some(SCHEMA.to_string().as_str()));
        assert_eq!(seen(&db), 1);
        drop(s);
        // A store from before 32 counts what its goals hold as seen.
        Connection::open(&db).unwrap().execute_batch("UPDATE kv SET v = '31' WHERE k = 'schema';").unwrap();
        let _ = Store::open(&db).unwrap();
        assert_eq!(seen(&db), 2);
    }

    #[test]
    fn schema_thirty_five_gives_an_old_post_content_rev_zero_and_life_one_and_not_ended() {
        let dir = std::env::temp_dir().join(format!("kith-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("t.db");
        let s = Store::open(&db).unwrap();
        // A store as it was at 34: the posts table without the four columns of 35.
        s.exec_for_test(
            "ALTER TABLE posts DROP COLUMN content_rev; ALTER TABLE posts DROP COLUMN life;
             ALTER TABLE posts DROP COLUMN ended_at; ALTER TABLE posts DROP COLUMN until_at;
             INSERT INTO posts(id, rev, fold_key, agent, kind, title, fact_at, fact_id, source_chat, \"by\", created_at, updated_at)
             VALUES('p1', 1, 'tool:ops:trip', 'ops', 'note', 'Trip', 1, 'f', 'c', 'agent', 1, 1);
             UPDATE kv SET v = '34' WHERE k = 'schema';",
        );
        drop(s);
        let s = Store::open(&db).unwrap();
        assert_eq!(s.kv_get("schema").as_deref(), Some(SCHEMA.to_string().as_str()));
        let row: (i64, i64, Option<i64>, Option<i64>) = Connection::open(&db)
            .unwrap()
            .query_row("SELECT content_rev, life, ended_at, until_at FROM posts WHERE id = 'p1'", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .unwrap();
        assert_eq!(row, (0, 1, None, None));
    }

    #[test]
    fn schema_forty_two_adds_an_empty_photo_table_to_a_store_at_41() {
        let dir = std::env::temp_dir().join(format!("kith-schema42-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.db");
        drop(Store::open(&path).unwrap());
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch("DROP TABLE person_photos; UPDATE kv SET v = '41' WHERE k = 'schema';").unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.kv_get("schema").as_deref(), Some(SCHEMA.to_string().as_str()));
        assert!(s.photo_people().is_empty() && s.photo_wanted().is_empty(), "the table is there and empty");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn schema_thirty_nine_adds_invite_made_to_a_store_already_at_38() {
        let dir = std::env::temp_dir().join(format!("kith-schema39-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.db");
        drop(Store::open(&path).unwrap());
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch("DROP TABLE invite_made; UPDATE kv SET v = '38' WHERE k = 'schema';").unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.kv_get("schema").as_deref(), Some(SCHEMA.to_string().as_str()));
        assert_eq!(s.invite_made("inv_x").unwrap(), None, "the table is there and empty");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn schema_thirty_six_makes_an_empty_people_left_and_a_second_insert_changes_nothing() {
        let dir = std::env::temp_dir().join(format!("kith-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("t.db");
        let s = Store::open(&db).unwrap();
        // A store as it was at 35: no people_left.
        s.exec_for_test("DROP TABLE people_left; UPDATE kv SET v = '35' WHERE k = 'schema';");
        drop(s);
        let s = Store::open(&db).unwrap();
        assert_eq!(s.kv_get("schema").as_deref(), Some(SCHEMA.to_string().as_str()));
        assert_eq!(s.people_left_unnoticed().unwrap().len(), 0);
        let row = crate::store::PeopleLeft {
            membership_id: "mem_a".into(),
            user_id: "user_a".into(),
            name: "Ben".into(),
            agents: vec![crate::store::LeftAgent { agent: "house".into(), name: "House".into() }],
            left_at: 7,
            noticed: false,
        };
        assert!(s.put_people_left(&row).unwrap());
        assert!(!s.put_people_left(&crate::store::PeopleLeft { name: "Other".into(), ..row.clone() }).unwrap());
        assert_eq!(s.left_of_user("user_a").unwrap(), row);
    }
}
