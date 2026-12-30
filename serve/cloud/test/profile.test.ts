// Names and emails the sign-in token didn't carry are filled from Clerk's Backend API (GET /v1/users/{id}), once per
// account, capped per request, without overwriting what is there. Clerk is mocked; no real network.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { call, clerkToken, env, newHost, type Json, type TestHost } from "./helpers";
import * as ref from "./ref";
import { PROFILE_FETCH_CAP } from "../src/profile";

const realFetch = globalThis.fetch;
let seq = 0;
const uid = (n: string) => `user_${n}_${++seq}_${Array.from(ref.random(4), (b) => b.toString(16).padStart(2, "0")).join("")}`;

/** What Clerk answers per user id: a body, a status, or "down" for a network error. */
const clerk = new Map<string, Json | number | "down">();
let asked: string[] = [];

beforeEach(() => {
  clerk.clear();
  asked = [];
  vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
    const url = new URL(typeof input === "string" ? input : input instanceof URL ? input.href : (input as Request).url);
    if (url.host !== "api.clerk.com") return realFetch(input, init);
    const m = /^\/v1\/users\/(.+)$/.exec(url.pathname);
    if (!m) return Response.json({}, { status: 404 });
    expect(new Headers(init?.headers).get("Authorization")).toBe(`Bearer ${env.CLERK_SECRET_KEY}`);
    asked.push(m[1]!);
    const a = clerk.get(m[1]!) ?? 404;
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

  it("never overwrites a name that is already there", async () => {
    const me = await bare("me");
    const them = await lonely("them", { name: "Jas" });
    await befriend(me.userId, them);
    clerk.set(them, clerkUser("Jasmine", "Lee", "jas@example.com"));
    expect((await list(me)).body.contacts[0].other).toMatchObject({ name: "Jas", email: "jas@example.com" });
    expect((await account(them))!.name).toBe("Jas");
  });

  it("asks Clerk once per account: a second list does not", async () => {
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
