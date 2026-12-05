// POST /v1/invites/claim: the signed-in account's verified email (from a mocked Clerk Backend API) finds the one live
// invite sent to it. Read-only, one identical answer for every miss, limited per account.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { sha256 } from "@noble/hashes/sha2.js";
import worker from "../src/index";
import { call, clerkToken, env, newHost, type Json } from "./helpers";
import * as ref from "./ref";

const realFetch = globalThis.fetch;
let seq = 0;
const uid = (n: string) => `user_${n}_${++seq}_${hex(ref.random(4))}`;
const hex = (b: Uint8Array) => Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");
const addrHash = (a: string) => hex(sha256(ref.enc.encode(`kith-invite-addr|${a}`)));

/** Clerk's user bodies (or a failing status) per user id. */
const clerk = new Map<string, Json | number>();
beforeEach(() => {
  clerk.clear();
  vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
    const url = new URL(typeof input === "string" ? input : input instanceof URL ? input.href : (input as Request).url);
    if (url.host !== "api.clerk.com") return realFetch(input, init);
    const a = clerk.get(url.pathname.split("/").pop()!) ?? 404;
    return typeof a === "number" ? Response.json({ errors: [] }, { status: a }) : Response.json(a);
  });
});
afterEach(() => vi.restoreAllMocks());

const addr = (email: string, status = "verified") => ({ id: `idn_${email}`, email_address: email, verification: { status } });

async function newUser(name: string, emails: ReturnType<typeof addr>[] = []) {
  const userId = uid(name);
  clerk.set(userId, { first_name: name, last_name: null, username: null, primary_email_address_id: emails[0]?.id ?? null, email_addresses: emails });
  const token = await clerkToken(userId, { email: undefined });
  return { userId, token };
}

async function ownerWithInvite(o: { addr?: string; ttl?: number } = {}) {
  const owner = await newUser("Kai");
  const host = await newHost();
  const c = await call("POST", "/v1/claims", { token: owner.token });
  const boxKey = ref.b64url(host.box.pub);
  const sig = ref.b64url(ref.sign(host.sign, ref.enc.encode(ref.claimCanonical(c.body.claimId, c.body.nonce, owner.userId, host.cid, boxKey))));
  const done = await call("POST", `/v1/claims/${c.body.claimId}/complete`, {
    token: owner.token,
    body: { computerId: host.cid, signKey: ref.b64url(host.sign.pub), boxKey, name: "Studio", platform: "macos", device: "mac", version: "0.1.0", sig },
  });
  expect(done.status).toBe(200);
  const inviteId = `inv_${ref.b64url(ref.random(8))}`;
  const token = ref.b64url(ref.random(32));
  const r = await call("POST", "/v1/host/invites", {
    key: host.sign,
    body: { inviteId, tokenHash: hex(sha256(ref.enc.encode(token))), expiresAt: Date.now() + (o.ttl ?? 24 * 3600_000), ...(o.addr ? { addrHash: addrHash(o.addr) } : {}) },
  });
  expect(r.status).toBe(200);
  return { owner, host, inviteId, token };
}

const claim = (u: { token: string }) => call("POST", "/v1/invites/claim", { token: u.token });
const NONE = { status: 404, body: expect.objectContaining({ error: expect.objectContaining({ code: "notFound", message: "No invite for this address" }) }) };

describe("claim an invite by the account's verified email", () => {
  it("matches a verified address, normalised, and answers only the ids and the owner's name", async () => {
    const { host, inviteId } = await ownerWithInvite({ addr: "ben@example.com" });
    const ben = await newUser("Ben", [addr("Ben@Example.com")]);
    const r = await claim(ben);
    expect(r.status).toBe(200);
    expect(r.body).toEqual({ computerId: host.cid, inviteId, ownerName: "Kai" });
  });

  it("is read-only: the invite stays unaccepted and the claim can repeat", async () => {
    const { inviteId } = await ownerWithInvite({ addr: "ben@example.com" });
    const ben = await newUser("Ben", [addr("ben@example.com")]);
    expect((await claim(ben)).status).toBe(200);
    expect((await claim(ben)).status).toBe(200);
    const row = await env.DB.prepare("SELECT accepted_by FROM invites WHERE invite_id = ?").bind(inviteId).first<Json>();
    expect(row.accepted_by).toBeNull();
    expect((await env.DB.prepare("SELECT count(*) AS n FROM memberships WHERE invite_id = ?").bind(inviteId).first<Json>()).n).toBe(0);
  });

  it("finds the invite by any verified address, not only the primary one", async () => {
    const { inviteId } = await ownerWithInvite({ addr: "ben@work.example" });
    const ben = await newUser("Ben", [addr("ben@example.com"), addr("ben@work.example")]);
    expect((await claim(ben)).body.inviteId).toBe(inviteId);
  });

  it("does not match an unverified address", async () => {
    await ownerWithInvite({ addr: "ben@example.com" });
    const ben = await newUser("Ben", [addr("ben@example.com", "unverified")]);
    expect(await claim(ben)).toEqual(NONE);
  });

  it("answers the same for no match, expired, used and cancelled", async () => {
    const none = await claim(await newUser("Eve", [addr("eve@example.com")]));
    expect(none).toEqual(NONE);

    const expired = await ownerWithInvite({ addr: "x1@example.com" });
    await env.DB.prepare("UPDATE invites SET expires_at = 1 WHERE invite_id = ?").bind(expired.inviteId).run();
    const used = await ownerWithInvite({ addr: "x2@example.com" });
    await env.DB.prepare("UPDATE invites SET accepted_by = ?, accepted_at = 1 WHERE invite_id = ?").bind(used.owner.userId, used.inviteId).run();
    const cancelled = await ownerWithInvite({ addr: "x3@example.com" });
    expect((await call("POST", `/v1/host/invites/${cancelled.inviteId}/revoke`, { key: cancelled.host.sign })).status).toBe(200);

    for (const a of ["x1@example.com", "x2@example.com", "x3@example.com"]) {
      const r = await claim(await newUser("P", [addr(a)]));
      expect(r).toEqual(NONE);
      expect(r.body.error).toEqual(none.body.error);
      expect(r.body.error.message).toBe(none.body.error.message);
    }
  });

  it("never matches an account with no verified address, and not the owner's own invite", async () => {
    await ownerWithInvite({ addr: "ben@example.com" });
    expect(await claim(await newUser("Nobody"))).toEqual(NONE);
    const { owner } = await ownerWithInvite({ addr: "own@example.com" });
    clerk.set(owner.userId, { email_addresses: [addr("own@example.com")] });
    expect(await claim(owner)).toEqual(NONE);
  });

  it("needs a signed-in account and answers a Clerk outage as an error, not as no invite", async () => {
    expect((await call("POST", "/v1/invites/claim")).status).toBe(401);
    const ben = await newUser("Ben", [addr("ben@example.com")]);
    clerk.set(ben.userId, 500);
    expect((await claim(ben)).status).toBe(500);
  });

  it("is limited per account, with its own key", async () => {
    const keys: string[] = [];
    const limited = vi.fn(async ({ key }: { key: string }) => (keys.push(key), { success: false }));
    const ben = await newUser("Ben", [addr("ben@example.com")]);
    const ctx = { waitUntil() {}, passThroughOnException() {} } as unknown as ExecutionContext;
    const res = await worker.fetch(
      new Request("https://cloud.test/v1/invites/claim", { method: "POST", headers: { Authorization: `Bearer ${ben.token}` } }),
      { ...env, HOOK_LIMITER: { limit: limited } },
      ctx,
    );
    expect(res.status).toBe(429);
    expect(keys).toEqual([`invite-claim|${ben.userId}`]);
  });
});

const acceptBy = (u: { token: string }, inviteId: string, body: Json = { byAddress: true }) =>
  call("POST", `/v1/invites/${inviteId}/accept`, { token: u.token, body });
const DEAD = { status: 403, body: expect.objectContaining({ error: expect.objectContaining({ code: "forbidden", message: "This invite link isn't valid" }) }) };
const memberCount = async (inviteId: string) =>
  (await env.DB.prepare("SELECT count(*) AS n FROM memberships WHERE invite_id = ?").bind(inviteId).first<Json>()).n;

describe("accept an invite by the account's verified email", () => {
  it("seats the account with the same membership and contact as the link path", async () => {
    const { host, owner, inviteId, token } = await ownerWithInvite({ addr: "ben@example.com" });
    const ben = await newUser("Ben", [addr("Ben@Example.com")]);
    const r = await acceptBy(ben, inviteId);
    expect(r.status).toBe(200);
    expect(r.body.computerId).toBe(host.cid);
    const m = await env.DB.prepare("SELECT computer_id, user_id, invite_id, revoked_at FROM memberships WHERE membership_id = ?").bind(r.body.membershipId).first<Json>();
    expect(m).toEqual({ computer_id: host.cid, user_id: ben.userId, invite_id: inviteId, revoked_at: null });
    const [lo, hi] = [owner.userId, ben.userId].sort();
    const ct = await env.DB.prepare("SELECT inviter_user_id, live FROM contacts WHERE user_lo = ? AND user_hi = ?").bind(lo, hi).first<Json>();
    expect(ct).toEqual({ inviter_user_id: owner.userId, live: 1 });
    // The same account repeating gets the same membership, by address or by the link's token.
    expect((await acceptBy(ben, inviteId)).body).toEqual(r.body);
    const viaToken = await call("POST", `/v1/invites/${inviteId}/accept`, { token: ben.token, body: { token } });
    expect(viaToken.body).toEqual(r.body);
  });

  it("refuses an unverified, a different or no address, and an invite with none, all as a wrong proof", async () => {
    const { inviteId } = await ownerWithInvite({ addr: "ben@example.com" });
    expect(await acceptBy(await newUser("U", [addr("ben@example.com", "unverified")]), inviteId)).toEqual(DEAD);
    expect(await acceptBy(await newUser("E", [addr("eve@example.com")]), inviteId)).toEqual(DEAD);
    expect(await acceptBy(await newUser("N"), inviteId)).toEqual(DEAD);
    const plain = await ownerWithInvite();
    expect(await acceptBy(await newUser("B", [addr("ben@example.com")]), plain.inviteId)).toEqual(DEAD);
    expect(await memberCount(inviteId)).toBe(0);
  });

  it("answers a Clerk outage as an error, not as a wrong proof", async () => {
    const { inviteId } = await ownerWithInvite({ addr: "ben@example.com" });
    const ben = await newUser("Ben", [addr("ben@example.com")]);
    clerk.set(ben.userId, 500);
    expect((await acceptBy(ben, inviteId)).status).toBe(500);
  });

  it("takes exactly one of token and byAddress", async () => {
    const { inviteId, token } = await ownerWithInvite({ addr: "ben@example.com" });
    const ben = await newUser("Ben", [addr("ben@example.com")]);
    for (const body of [{}, { byAddress: true, token }, { byAddress: "yes" }, { byAddress: false }]) {
      expect((await acceptBy(ben, inviteId, body as Json)).status).toBe(400);
    }
    expect((await acceptBy(ben, "inv_unknown")).status).toBe(404);
  });

  it("refuses a used, cancelled or expired invite like the token path does", async () => {
    const used = await ownerWithInvite({ addr: "ben@example.com" });
    await env.DB.prepare("UPDATE invites SET accepted_by = ?, accepted_at = 1 WHERE invite_id = ?").bind(used.owner.userId, used.inviteId).run();
    expect((await acceptBy(await newUser("A", [addr("ben@example.com")]), used.inviteId)).body.error.code).toBe("conflict");
    const gone = await ownerWithInvite({ addr: "ben@example.com" });
    await call("POST", `/v1/host/invites/${gone.inviteId}/revoke`, { key: gone.host.sign });
    expect((await acceptBy(await newUser("B", [addr("ben@example.com")]), gone.inviteId)).body.error.code).toBe("inviteRevoked");
    const old = await ownerWithInvite({ addr: "ben@example.com" });
    await env.DB.prepare("UPDATE invites SET expires_at = 1 WHERE invite_id = ?").bind(old.inviteId).run();
    expect((await acceptBy(await newUser("C", [addr("ben@example.com")]), old.inviteId)).body.error.code).toBe("inviteExpired");
  });

  it("two accounts with the address race: one wins, the other is told it was used", async () => {
    const { inviteId } = await ownerWithInvite({ addr: "ben@example.com" });
    const a = await newUser("A", [addr("ben@example.com")]);
    const b = await newUser("B", [addr("ben@example.com")]);
    const [ra, rb] = await Promise.all([acceptBy(a, inviteId), acceptBy(b, inviteId)]);
    expect([ra.status, rb.status].sort()).toEqual([200, 409]);
    expect(await memberCount(inviteId)).toBe(1);
  });

  it("checks the address inside the UPDATE: an address that changes between the read and the write seats nobody", async () => {
    const { inviteId } = await ownerWithInvite({ addr: "ben@example.com" });
    const ben = await newUser("Ben", [addr("ben@example.com")]);
    // The Clerk read is the last step before the UPDATE, so changing the row there lands exactly in the window.
    const inner = globalThis.fetch;
    vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
      const res = await inner(input, init);
      await env.DB.prepare("UPDATE invites SET addr_hash = ? WHERE invite_id = ?").bind(addrHash("other@example.com"), inviteId).run();
      return res;
    });
    const r = await acceptBy(ben, inviteId);
    expect(r.status).not.toBe(200);
    expect(await memberCount(inviteId)).toBe(0);
    expect((await env.DB.prepare("SELECT accepted_by FROM invites WHERE invite_id = ?").bind(inviteId).first<Json>()).accepted_by).toBeNull();
  });

  it("the claim skips a computer where the account already has a live membership", async () => {
    const { inviteId } = await ownerWithInvite({ addr: "member@skip.example" });
    const ben = await newUser("Ben", [addr("member@skip.example")]);
    expect((await claim(ben)).status).toBe(200);
    expect((await acceptBy(ben, inviteId)).status).toBe(200);
    // A second invite to the same address on that computer: already a member, nothing to offer.
    const row = await env.DB.prepare("SELECT computer_id FROM invites WHERE invite_id = ?").bind(inviteId).first<Json>();
    await env.DB.prepare("INSERT INTO invites(invite_id, computer_id, token_hash, expires_at, created_at, addr_hash) VALUES (?, ?, ?, ?, ?, ?)")
      .bind("inv_second", row.computer_id, "00", Date.now() + 3600_000, Date.now(), addrHash("member@skip.example"))
      .run();
    expect(await claim(ben)).toEqual(NONE);
  });
});
