// Names and emails the sign-in token didn't carry are read from Clerk's Backend API (GET /v1/users/{id}), capped per
// request; a name is read again after a day or a user.updated webhook. Clerk is mocked; no real network.

import { applyD1Migrations } from "cloudflare:test";
import { env as rawEnv } from "cloudflare:workers";
import { sha256 } from "@noble/hashes/sha2.js";
import { Webhook } from "svix";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { call, clerkToken, env, newHost, type Json, type TestHost } from "./helpers";
import * as ref from "./ref";
import { cleanName, fillProfiles, markProfileDue, PROFILE_FETCH_CAP } from "../src/profile";

const realFetch = globalThis.fetch;
let seq = 0;
const uid = (n: string) => `user_${n}_${++seq}_${Array.from(ref.random(4), (b) => b.toString(16).padStart(2, "0")).join("")}`;

/** What Clerk answers per user id: a body, a status, or "down" for a network error. */
const clerk = new Map<string, Json | number | "down">();
let asked: string[] = [];
/** While set, Clerk's answers wait for it: the answer is what it held when asked. */
let gate: Promise<void> | null = null;

beforeEach(() => {
  clerk.clear();
  asked = [];
  gate = null;
  vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
    const url = new URL(typeof input === "string" ? input : input instanceof URL ? input.href : (input as Request).url);
    if (url.host !== "api.clerk.com") return realFetch(input, init);
    const m = /^\/v1\/users\/(.+)$/.exec(url.pathname);
    if (!m) return Response.json({}, { status: 404 });
    expect(new Headers(init?.headers).get("Authorization")).toBe(`Bearer ${env.CLERK_SECRET_KEY}`);
    asked.push(m[1]!);
    const a = clerk.get(m[1]!) ?? 404;
    if (gate) await gate;
    if (a === "down") throw new Error("clerk unreachable");
    return typeof a === "number" ? Response.json({ errors: [] }, { status: a }) : Response.json(a);
  });
});
afterEach(() => vi.restoreAllMocks());

const clerkUser = (first: string, last: string, email: string) => ({
  first_name: first,
  last_name: last,
  username: null,
  primary_email_address_id: "idn_2",
  email_addresses: [
    { id: "idn_1", email_address: "other@example.com" },
    { id: "idn_2", email_address: email },
  ],
});

/** A signed-in user whose token carries neither name nor email, with a registered device. */
async function bare(name: string, profile?: Json) {
  const userId = uid(name);
  if (profile) clerk.set(userId, profile);
  const token = await clerkToken(userId, { email: undefined });
  const key = ref.signKey();
  const r = await call("POST", "/v1/devices", { token, key, body: { name: "phone", platform: "ios" } });
  expect(r.status).toBe(200);
  return { userId, token, key };
}

const account = (id: string) => env.DB.prepare("SELECT name, email, profile_checked_at AS checked FROM accounts WHERE user_id = ?").bind(id).first<Json>();

/** An account row as an older cloud left it: no name, never checked. */
async function lonely(name: string, over: { name?: string | null } = {}) {
  const id = uid(name);
  await env.DB.prepare("INSERT INTO accounts(user_id, name, created_at) VALUES (?, ?, ?)").bind(id, over.name ?? null, Date.now()).run();
  return id;
}
async function befriend(me: string, other: string) {
  const [lo, hi] = me < other ? [me, other] : [other, me];
  await env.DB.prepare(
    "INSERT INTO contacts(contact_id, user_lo, user_hi, inviter_user_id, live, created_at, updated_at) VALUES (?, ?, ?, ?, 1, 1, 1)",
  )
    .bind(`ct_${ref.b64url(ref.random(8))}`, lo, hi, me)
    .run();
}
/** A membership of `host`'s computer, as an accepted invite leaves it. */
async function join(host: TestHost, userId: string) {
  const invite = `inv_${ref.b64url(ref.random(8))}`;
  await env.DB.batch([
    env.DB.prepare("INSERT INTO invites(invite_id, computer_id, token_hash, expires_at, created_at) VALUES (?, ?, 'h', 1, 1)").bind(invite, host.cid),
    env.DB.prepare("INSERT INTO memberships(membership_id, computer_id, user_id, invite_id, created_at) VALUES (?, ?, ?, ?, 1)")
      .bind(`mem_${ref.b64url(ref.random(8))}`, host.cid, userId, invite),
  ]);
}
const members = async (host: TestHost) => (await call("GET", "/v1/host/state", { key: host.sign })).body.memberships as Json[];
/** As if the last attempt that failed was over a minute ago. */
const unclaim = (userId: string) => env.DB.prepare("UPDATE accounts SET profile_claimed_at = NULL WHERE user_id = ?").bind(userId).run();
/** As if the last check was over a day ago. */
const age = (userId: string) =>
  env.DB.prepare("UPDATE accounts SET profile_checked_at = profile_checked_at - 90000000 WHERE user_id = ?").bind(userId).run();
const list = (u: { token: string; key: ref.SignKey }) => call("GET", "/v1/contacts", { token: u.token, key: u.key });

describe("profile fill from Clerk", () => {
  it("fills the other side's name and primary email on the contacts list", async () => {
    const me = await bare("me");
    const them = await lonely("them");
    await befriend(me.userId, them);
    clerk.set(them, clerkUser("Jasmine", "Lee", "jas@example.com"));
    const { body } = await list(me);
    expect(body.contacts[0].other).toEqual({ userId: them, name: "Jasmine Lee", email: "jas@example.com" });
    expect(await account(them)).toMatchObject({ name: "Jasmine Lee", email: "jas@example.com" });
  });

  it("falls back to the username", async () => {
    const me = await bare("me");
    const them = await lonely("them");
    await befriend(me.userId, them);
    clerk.set(them, { first_name: null, last_name: null, username: "jas", email_addresses: [] });
    expect((await list(me)).body.contacts[0].other).toMatchObject({ name: "jas", email: null });
  });

  it("takes Clerk's name over the stored one", async () => {
    const me = await bare("me");
    const them = await lonely("them", { name: "Jas" });
    await befriend(me.userId, them);
    clerk.set(them, clerkUser("Jasmine", "Lee", "jas@example.com"));
    expect((await list(me)).body.contacts[0].other).toMatchObject({ name: "Jasmine Lee", email: "jas@example.com" });
    expect((await account(them))!.name).toBe("Jasmine Lee");
  });

  it("does not ask again within a day: a second list does not", async () => {
    const me = await bare("me");
    const them = await lonely("them");
    await befriend(me.userId, them);
    clerk.set(them, clerkUser("Jasmine", "Lee", "jas@example.com"));
    await list(me);
    asked = [];
    await list(me);
    expect(asked).not.toContain(them);
  });

  it("remembers a user Clerk has nothing for (404 or no name) and leaves the names null", async () => {
    const me = await bare("me");
    const gone = await lonely("gone");
    await befriend(me.userId, gone);
    const r = await list(me);
    expect(r.status).toBe(200);
    expect(r.body.contacts[0].other).toEqual({ userId: gone, name: null, email: null });
    expect((await account(gone))!.checked).not.toBeNull();
    asked = [];
    await list(me);
    expect(asked).not.toContain(gone);
  });

  it("caps the Clerk calls per list and fills the rest on later lists", async () => {
    const me = await bare("me");
    const others: string[] = [];
    for (let i = 0; i < PROFILE_FETCH_CAP + 3; i++) {
      const o = await lonely(`o${i}`);
      others.push(o);
      await befriend(me.userId, o);
      clerk.set(o, clerkUser("N", String(i), `o${i}@example.com`));
    }
    await list(me);
    const theirs = () => asked.filter((id) => others.includes(id));
    expect(theirs()).toHaveLength(PROFILE_FETCH_CAP);
    await list(me);
    expect(new Set(theirs()).size).toBe(PROFILE_FETCH_CAP + 3);
    const names = (await list(me)).body.contacts.map((k: Json) => k.other.name);
    expect(names.every((n: unknown) => typeof n === "string")).toBe(true);
  });

  it("tolerates a Clerk outage, an error status or a missing secret key, and retries later", async () => {
    const me = await bare("me");
    const them = await lonely("them");
    await befriend(me.userId, them);
    clerk.set(them, "down");
    expect((await list(me)).body.contacts[0].other).toEqual({ userId: them, name: null, email: null });
    await unclaim(them);
    clerk.set(them, 429);
    expect((await list(me)).status).toBe(200);
    expect((await account(them))!.checked).toBeNull();

    const key = env.CLERK_SECRET_KEY;
    env.CLERK_SECRET_KEY = undefined;
    try {
      asked = [];
      expect((await list(me)).status).toBe(200);
      expect(asked).toEqual([]);
    } finally {
      env.CLERK_SECRET_KEY = key;
    }
    await unclaim(them);
    clerk.set(them, clerkUser("Jasmine", "Lee", "jas@example.com"));
    expect((await list(me)).body.contacts[0].other.name).toBe("Jasmine Lee");
  });

  it("never asks for a deleted account", async () => {
    const me = await bare("me");
    const them = await lonely("them");
    await befriend(me.userId, them);
    await env.DB.prepare("UPDATE accounts SET status = 'deleted', deleted_at = 1 WHERE user_id = ?").bind(them).run();
    clerk.set(them, clerkUser("Jasmine", "Lee", "jas@example.com"));
    await list(me);
    expect(asked).not.toContain(them);
  });

  it("fills the caller's own account when its token carried neither, once", async () => {
    const me = await bare("me", clerkUser("Kai", "Liao", "kai@example.com"));
    await vi.waitFor(async () => expect(await account(me.userId)).toMatchObject({ name: "Kai Liao", email: "kai@example.com" }));
    asked = [];
    await list(me);
    expect(asked).not.toContain(me.userId);
  });

  it("does not ask for an account whose token already gave both", async () => {
    const userId = uid("full");
    const token = await clerkToken(userId, { name: "Full Name" });
    const key = ref.signKey();
    await call("POST", "/v1/devices", { token, key, body: { name: "phone", platform: "ios" } });
    await new Promise((r) => setTimeout(r, 100));
    expect(asked).not.toContain(userId);
  });
});

describe("a name stays current", () => {
  it("reaches hostState when Clerk gets one after the first check found none", async () => {
    const host = await newHost();
    // Their own first request asks Clerk, which has no name yet.
    const them = (await bare("them", { first_name: null, last_name: null, username: null, email_addresses: [] })).userId;
    await vi.waitFor(async () => expect((await account(them))!.checked).not.toBeNull());
    await join(host, them);
    clerk.set(them, clerkUser("Jasmine", "Lee", "jas@example.com"));
    await age(them);
    await vi.waitFor(async () => expect((await members(host))[0].name).toBe("Jasmine Lee"));
  });
});

const hex = (b: Uint8Array) => Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");

function hold() {
  let open!: () => void;
  gate = new Promise<void>((resolve) => (open = resolve));
  return () => {
    gate = null;
    open();
  };
}

async function webhook(type: string, data: Json, id = `msg_${ref.b64url(ref.random(8))}`) {
  const payload = JSON.stringify({ type, data });
  const now = new Date();
  return call("POST", "/v1/webhooks/clerk", {
    body: JSON.parse(payload),
    headers: {
      "svix-id": id,
      "svix-timestamp": String(Math.floor(now.getTime() / 1000)),
      "svix-signature": new Webhook(env.CLERK_WEBHOOK_SECRET!).sign(id, now, payload),
    },
  });
}

/** An invite of a claimed computer whose owner is somebody else. */
async function invited() {
  const host = await newHost();
  const owner = await lonely("owner", { name: "Owner" });
  const inviteId = `inv_${ref.b64url(ref.random(8))}`;
  const token = ref.b64url(ref.random(32));
  await env.DB.batch([
    env.DB.prepare("UPDATE computers SET owner_user_id = ? WHERE id = ?").bind(owner, host.cid),
    env.DB.prepare("INSERT INTO invites(invite_id, computer_id, token_hash, expires_at, created_at) VALUES (?, ?, ?, ?, 1)").bind(
      inviteId,
      host.cid,
      hex(sha256(ref.enc.encode(token))),
      Date.now() + 3600_000,
    ),
  ]);
  return { host, inviteId, accept: (bearer: string) => call("POST", `/v1/invites/${inviteId}/accept`, { token: bearer, body: { token } }) };
}

const settled = (id: string) => vi.waitFor(async () => expect((await account(id))!.checked).toBeGreaterThan(0));

describe("a changed name", () => {
  it("is read again on user.updated, not taken from the payload", async () => {
    const me = await bare("me", clerkUser("Old", "Name", "me@example.com"));
    await settled(me.userId);
    clerk.set(me.userId, clerkUser("New", "Name", "me@example.com"));
    const id = `msg_${ref.b64url(ref.random(8))}`;
    const event = { id: me.userId, first_name: "Payload", last_name: "Name" };
    expect((await webhook("user.updated", event, id)).status).toBe(200);
    await vi.waitFor(async () => expect((await account(me.userId))!.name).toBe("New Name"));
    await settled(me.userId);
    asked = [];
    expect((await webhook("user.updated", event, id)).status).toBe(200);
    expect(asked).toEqual([]);
  });

  it("keeps the stored name when Clerk has a blank one or cannot be asked, and retries", async () => {
    const id = await lonely("kept", { name: "Kept" });
    clerk.set(id, { first_name: " ", last_name: null, username: "", email_addresses: [] });
    await fillProfiles(env, Date.now(), [id]);
    expect((await account(id))!.name).toBe("Kept");
    await markProfileDue(env, id);
    clerk.set(id, "down");
    await fillProfiles(env, Date.now(), [id]);
    expect(await account(id)).toMatchObject({ name: "Kept", checked: 0 });
    clerk.set(id, clerkUser("Later", "Name", "l@example.com"));
    // Not again within the minute, then again.
    asked = [];
    await fillProfiles(env, Date.now(), [id]);
    expect(asked).toEqual([]);
    await fillProfiles(env, Date.now() + 61_000, [id]);
    expect((await account(id))!.name).toBe("Later Name");
  });

  it("does not let a read that began before the webhook write its older answer", async () => {
    const id = await lonely("race");
    clerk.set(id, clerkUser("Old", "Name", "r@example.com"));
    const release = hold();
    const early = fillProfiles(env, Date.now(), [id]);
    await vi.waitFor(() => expect(asked).toContain(id));
    await markProfileDue(env, id);
    release();
    await early;
    expect(await account(id)).toMatchObject({ name: null, checked: 0 });
  });

  it("is asked for once by two requests at once", async () => {
    const id = await lonely("twice");
    clerk.set(id, clerkUser("One", "Read", "o@example.com"));
    const release = hold();
    const both = [fillProfiles(env, Date.now(), [id]), fillProfiles(env, Date.now(), [id])];
    await vi.waitFor(() => expect(asked).toContain(id));
    await new Promise((r) => setTimeout(r, 50));
    release();
    await Promise.all(both);
    expect(asked.filter((a) => a === id)).toHaveLength(1);
  });

  it("is not undone or overwritten by a token once Clerk has answered", async () => {
    const me = await bare("me", clerkUser("From", "Clerk", "me@example.com"));
    await settled(me.userId);
    for (const claims of [{ email: undefined }, { email: undefined, name: "Stale Token" }]) {
      await call("GET", "/v1/contacts", { token: await clerkToken(me.userId, claims), key: me.key });
      expect((await account(me.userId))!.name).toBe("From Clerk");
    }
  });

  it("is never an email address, from a token or from Clerk", async () => {
    const userId = uid("mail");
    clerk.set(userId, { first_name: "a@example.com", last_name: null, username: null, email_addresses: [] });
    const token = await clerkToken(userId, { name: "b@example.com" });
    await call("POST", "/v1/devices", { token, key: ref.signKey(), body: { name: "phone", platform: "ios" } });
    await fillProfiles(env, Date.now(), [userId], { now: true });
    expect((await account(userId))!.name).toBeNull();
  });

  it("is cleaned to one short line without control or direction characters", () => {
    expect(cleanName("  Jas\n\tLee\u0000 ")).toBe("Jas Lee");
    expect(cleanName("\u202eeel\u2066 saj\u200f")).toBe("eel saj");
    expect(cleanName("x".repeat(150))).toBe("x".repeat(100));
    for (const v of ["", "   ", "\u200b", "\u202e", "jas@example.com", "jas\uff20example.com", null, 7]) expect(cleanName(v)).toBeNull();
  });

  it("stops being asked for when Clerk has no such user", async () => {
    const id = await lonely("gone");
    await fillProfiles(env, Date.now(), [id]);
    asked = [];
    await fillProfiles(env, Date.now() + 100 * 86_400_000, [id]);
    expect(asked).toEqual([]);
  });

  it("is refreshed by host state a few members at a time, without repeating them", async () => {
    const host = await newHost();
    const ids: string[] = [];
    for (let i = 0; i < PROFILE_FETCH_CAP + 2; i++) {
      const id = await lonely(`m${i}`);
      ids.push(id);
      clerk.set(id, clerkUser("M", String(i), `m${i}@example.com`));
      await join(host, id);
    }
    const release = hold();
    await Promise.all([members(host), members(host)]);
    await vi.waitFor(() => expect(asked.length).toBeGreaterThanOrEqual(2));
    release();
    await vi.waitFor(async () => expect((await members(host)).every((m) => m.name)).toBe(true));
    expect([...asked].sort()).toEqual([...ids].sort());
  });
});

describe("a nameless account's own requests", () => {
  const nobody = { first_name: null, last_name: null, username: null, email_addresses: [] };

  it("ask Clerk again after a minute, not within it, and once for two at once", async () => {
    const me = await bare("me", nobody);
    await settled(me.userId);
    clerk.set(me.userId, clerkUser("Set", "Later", "s@example.com"));
    asked = [];
    await list(me);
    await new Promise((r) => setTimeout(r, 50));
    expect(asked).not.toContain(me.userId);

    await env.DB.prepare("UPDATE accounts SET profile_checked_at = profile_checked_at - 61000 WHERE user_id = ?").bind(me.userId).run();
    const release = hold();
    await Promise.all([list(me), list(me)]);
    await vi.waitFor(() => expect(asked).toContain(me.userId));
    release();
    await vi.waitFor(async () => expect((await account(me.userId))!.name).toBe("Set Later"));
    expect(asked.filter((a) => a === me.userId)).toHaveLength(1);
  });

  it("never ask again about a user Clerk does not have", async () => {
    const me = await bare("me");
    await vi.waitFor(async () => expect((await account(me.userId))!.checked).not.toBeNull());
    asked = [];
    await fillProfiles(env, Date.now() + 61_000, [me.userId], { maxAge: 60_000 });
    expect(asked).toEqual([]);
  });
});

describe("accepting an invite without a name", () => {
  it("waits for Clerk's answer, even when another read is in flight", async () => {
    const me = await bare("me");
    await vi.waitFor(async () => expect((await account(me.userId))!.checked).not.toBeNull());
    const { host, accept } = await invited();
    clerk.set(me.userId, clerkUser("Joins", "Named", "j@example.com"));
    await env.DB.prepare("UPDATE accounts SET profile_claimed_at = ? WHERE user_id = ?").bind(Date.now(), me.userId).run();
    expect((await accept(me.token)).status).toBe(200);
    expect((await members(host))[0].name).toBe("Joins Named");
  });

  it("goes on without one when Clerk is down", async () => {
    const me = await bare("me");
    const { host, accept } = await invited();
    clerk.set(me.userId, "down");
    expect((await accept(me.token)).status).toBe(200);
    expect((await members(host))[0].name).toBeNull();
  });
});

describe("a deleted account", () => {
  it("loses its name and email, and a late read, webhook or token puts neither back", async () => {
    const me = await bare("me", clerkUser("Kai", "Liao", "kai@example.com"));
    await settled(me.userId);
    await markProfileDue(env, me.userId);
    const release = hold();
    const late = fillProfiles(env, Date.now(), [me.userId]);
    await vi.waitFor(() => expect(asked).toContain(me.userId));
    expect((await webhook("user.deleted", { id: me.userId })).status).toBe(200);
    release();
    await late;
    expect((await webhook("user.updated", { id: me.userId })).status).toBe(200);
    const token = await clerkToken(me.userId, { name: "Kai Liao" });
    expect((await call("GET", "/v1/contacts", { token, key: me.key })).body.error.code).toBe("accountDeleted");
    expect(await account(me.userId)).toMatchObject({ name: null, email: null });
  });
});

describe("migration 0020", () => {
  it("makes nameless accounts due again and keeps every row", async () => {
    const db = (rawEnv as unknown as { ANDROID_MIGRATION_DB: D1Database }).ANDROID_MIGRATION_DB;
    const at = env.TEST_MIGRATIONS.findIndex((m) => m.name === "0020_profile_refresh.sql");
    await applyD1Migrations(db, env.TEST_MIGRATIONS.slice(0, at));
    await db.batch([
      db.prepare("INSERT INTO accounts(user_id, created_at, profile_checked_at) VALUES ('nameless', 1, 5)"),
      db.prepare("INSERT INTO accounts(user_id, name, created_at, profile_checked_at) VALUES ('named', 'N', 1, 5)"),
    ]);
    // 0020 alone: 0021 makes every checked account due.
    await applyD1Migrations(db, env.TEST_MIGRATIONS.slice(at, at + 1));
    const { results } = await db.prepare("SELECT user_id, name, profile_checked_at AS checked FROM accounts ORDER BY user_id").all();
    expect(results).toEqual([
      { user_id: "named", name: "N", checked: 5 },
      { user_id: "nameless", name: null, checked: 0 },
    ]);
  });
});
