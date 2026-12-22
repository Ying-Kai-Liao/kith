// Add people by code (design 2026-12-06-people-share 2.2): the code, the add, either side's remove and undo, bound
// invites, and the page. The model of the design (PeopleShare.tla) names the broken variants these tests rule out:
// B1 (the ender ignored), B2 (either side undoes), B3 (a code checked at read only), B5 (no madeBase at accept), B6 (no
// fresh start), B8 (a fresh start keeping its base) and finding F1 (undo restoring an older start's rows).
// Every JSON answer is also held to its route's contract type (KITH_CONTRACT_STRICT).

import { describe, expect, it } from "vitest";
import { SELF } from "cloudflare:test";
import { sha256 } from "@noble/hashes/sha2.js";
import { call, clerkToken, env, newHost, ORIGIN, type Json, type TestHost } from "./helpers";
import * as ref from "./ref";
import { CONTACT_SCRIPT } from "../src/routes/pages";
import { finishAlreadyEnded, type ContactRow } from "../src/routes/contacts";
import type { Ctx } from "../src/routes/common";

const migration = import.meta.glob<string>("../migrations/0016_contact_codes.sql", { query: "?raw", import: "default", eager: true });
const inviterMigration = import.meta.glob<string>("../migrations/0020_code_contact_inviter.sql", { query: "?raw", import: "default", eager: true });

let seq = 0;
interface User {
  userId: string;
  token: string;
  key: ref.SignKey;
}

const boxSigBytes = (userId: string, boxKey: string) =>
  new Uint8Array([...ref.enc.encode("kith/pc-box/v1"), ...ref.enc.encode(userId), ...ref.unb64url(boxKey)]);

async function newUser(name: string): Promise<User> {
  const userId = `user_${name}_${++seq}_${ref.b64url(ref.random(4))}`;
  const token = await clerkToken(userId, { name });
  const key = ref.signKey();
  const boxKey = ref.b64url(ref.boxKey().pub);
  const r = await call("POST", "/v1/devices", {
    token,
    key,
    body: { name: "iPhone", platform: "ios", boxKey, boxSig: ref.b64url(ref.sign(key, boxSigBytes(userId, boxKey))) },
  });
  expect(r.status).toBe(200);
  return { userId, token, key };
}

const as = (u: User) => ({ token: u.token, key: u.key });
const getCode = (u: User) => call("GET", "/v1/me/code", as(u));
const reset = (u: User) => call("POST", "/v1/me/code/reset", as(u));
const lookup = (u: User, code: string) => call("GET", `/v1/codes/${code}`, as(u));
const add = (u: User, code: string, o: { via?: string; epoch?: number } = {}) =>
  call("POST", "/v1/contacts/add", { ...as(u), body: { code, via: o.via ?? "scan", ...(o.epoch === undefined ? {} : { epoch: o.epoch }) } });
const list = async (u: User) => (await call("GET", "/v1/contacts", as(u))).body.contacts as Json[];
const end = (u: User, contactId: string, epoch: number) => call("POST", `/v1/contacts/${contactId}/end`, { ...as(u), body: { epoch } });
const undo = (u: User, contactId: string, epoch: number) => call("POST", `/v1/contacts/${contactId}/undo`, { ...as(u), body: { epoch } });

const hex = (b: Uint8Array) => Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");
const count = async (sql: string, ...binds: unknown[]) => (await env.DB.prepare(sql).bind(...binds).first<{ n: number }>())!.n;
const row = (contactId: string) => env.DB.prepare("SELECT * FROM contacts WHERE contact_id = ?").bind(contactId).first<Json>();
const pairRows = (a: User, b: User) =>
  count("SELECT COUNT(*) AS n FROM contacts WHERE user_lo IN (?1, ?2) AND user_hi IN (?1, ?2)", a.userId, b.userId);
const revocations = (owner: User, who: User) =>
  count("SELECT COUNT(*) AS n FROM revocations WHERE owner_user_id = ? AND user_id = ?", owner.userId, who.userId);
const liveMemberships = (who: User) => count("SELECT COUNT(*) AS n FROM memberships WHERE user_id = ? AND revoked_at IS NULL", who.userId);
const activeGrants = (who: User) =>
  count("SELECT COUNT(*) AS n FROM grants g JOIN devices d ON d.id = g.device_id WHERE d.owner_user_id = ? AND g.status = 'active'", who.userId);

async function claim(user: User, host: TestHost) {
  const c = await call("POST", "/v1/claims", { token: user.token });
  const boxKey = ref.b64url(host.box.pub);
  const sig = ref.b64url(ref.sign(host.sign, ref.enc.encode(ref.claimCanonical(c.body.claimId, c.body.nonce, user.userId, host.cid, boxKey))));
  const r = await call("POST", `/v1/claims/${c.body.claimId}/complete`, {
    token: user.token,
    body: { computerId: host.cid, signKey: ref.b64url(host.sign.pub), boxKey, name: "Studio", platform: "macos", device: "mac", version: "0.1.0", sig },
  });
  expect(r.status).toBe(200);
}

/** A Mac the user owns. */
async function mac(owner: User) {
  const host = await newHost();
  await claim(owner, host);
  return host;
}

async function makeInvite(host: TestHost, o: { ttl?: number; forUser?: string; madeBase?: number } = {}) {
  const inviteId = `inv_${ref.b64url(ref.random(8))}`;
  const token = ref.b64url(ref.random(32));
  const r = await call("POST", "/v1/host/invites", {
    key: host.sign,
    body: {
      inviteId,
      tokenHash: hex(sha256(ref.enc.encode(token))),
      expiresAt: Date.now() + (o.ttl ?? 3600_000),
      ...(o.forUser === undefined ? {} : { forUser: o.forUser }),
      ...(o.madeBase === undefined ? {} : { madeBase: o.madeBase }),
    },
  });
  return { r, inviteId, token };
}
const accept = (u: User, i: { inviteId: string; token: string }) =>
  call("POST", `/v1/invites/${i.inviteId}/accept`, { token: u.token, body: { token: i.token } });
const join = async (u: User, host: TestHost) => {
  const i = await makeInvite(host);
  expect(i.r.status).toBe(200);
  expect((await accept(u, i)).status).toBe(200);
};

/** The member's phone gets a grant on the owner's Mac (the request flow), so an end has a grant to cut. */
async function giveDevice(member: User, host: TestHost) {
  const nD = ref.random(32);
  const req = await call("POST", `/v1/computers/${host.cid}/access-requests`, {
    token: member.token,
    key: member.key,
    body: { commit: ref.b64url(ref.sasCommit(member.key.pub, nD)) },
  });
  await call("POST", `/v1/host/access-requests/${req.body.requestId}/nonce`, { key: host.sign, body: { nonce: ref.b64url(ref.random(32)) } });
  await call("POST", `/v1/access-requests/${req.body.requestId}/reveal`, { token: member.token, key: member.key, body: { nonce: ref.b64url(nD) } });
  expect((await call("POST", `/v1/host/access-requests/${req.body.requestId}/decision`, { key: host.sign, body: { decision: "approve" } })).status).toBe(200);
}

/** Kai owns the code; Jasmine scanned it. The contact is Kai's (the code's owner is the inviter, never the scanner). */
async function codePair() {
  const kai = await newUser("kai");
  const jas = await newUser("jas");
  const code = (await getCode(kai)).body.code as string;
  const made = await add(jas, code);
  expect(made.status).toBe(200);
  return { kai, jas, code, contactId: made.body.contactId as string };
}

/** Both sides have a Mac the other joined, and Jasmine's phone holds a grant on Kai's: what an end has to cut. */
async function lent() {
  const p = await codePair();
  const kaiMac = await mac(p.kai);
  const jasMac = await mac(p.jas);
  await join(p.jas, kaiMac);
  await join(p.kai, jasMac);
  await giveDevice(p.jas, kaiMac);
  return { ...p, kaiMac, jasMac };
}

describe("the code", () => {
  it("is made on the first read, 22 base64url characters, the same on every read, with a link", async () => {
    const kai = await newUser("kai");
    const a = await getCode(kai);
    expect(a.status).toBe(200);
    expect(a.body.code).toMatch(/^[A-Za-z0-9_-]{22}$/);
    expect(a.body.link).toBe(`https://kithbot.app/p/${a.body.code}`);
    expect((await getCode(kai)).body).toEqual(a.body);
    expect((await getCode(await newUser("jas"))).body.code).not.toBe(a.body.code);
  });

  it("reset gives a new code and the old one matches nothing from then on", async () => {
    const kai = await newUser("kai");
    const jas = await newUser("jas");
    const old = (await getCode(kai)).body.code as string;
    const next = (await reset(kai)).body.code as string;
    expect(next).not.toBe(old);
    expect((await getCode(kai)).body.code).toBe(next);
    expect((await lookup(jas, next)).body).toEqual({ userId: kai.userId, name: "kai" });
    // B3: the add checks the code inside its own WHERE, so a reset that lands after any earlier read still refuses it.
    expect((await lookup(jas, old)).status).toBe(404);
    expect((await add(jas, old)).status).toBe(404);
    expect(await pairRows(kai, jas)).toBe(0);
    // A reset before any read makes the first code.
    expect((await reset(jas)).body.code).toMatch(/^[A-Za-z0-9_-]{22}$/);
  });

  it("a reset leaves the contacts it already made", async () => {
    const { kai, jas } = await codePair();
    await reset(kai);
    expect(await list(jas)).toHaveLength(1);
    expect((await list(jas))[0].live).toBe(true);
  });
});

describe("lookup", () => {
  it("answers the owner's id and name, never an email", async () => {
    const kai = await newUser("kai");
    const jas = await newUser("jas");
    const r = await lookup(jas, (await getCode(kai)).body.code);
    expect(r).toMatchObject({ status: 200, body: { userId: kai.userId, name: "kai" } });
    expect(JSON.stringify(r.body)).not.toContain("@");
  });

  it("answers one identical 404 for unknown, reset, own and a pair its owner ended", async () => {
    const { kai, jas, code, contactId } = await codePair();
    const jasCode = (await getCode(jas)).body.code as string;
    const stranger = await newUser("stranger");
    const bad = [
      await lookup(jas, "x".repeat(22)), // unknown
      await lookup(jas, "short"), // not even a code
      await lookup(kai, code), // his own
    ];
    // The owner removes the pair: its code now says nothing to the one removed.
    expect((await end(kai, contactId, 1)).status).toBe(200);
    bad.push(await lookup(jas, code));
    for (const r of bad) expect(r).toEqual({ status: 404, body: { error: { code: "notFound", message: "notFound" }, requestId: expect.any(String) } });
    // Everyone else still finds it, and the one who ended the pair still finds the other's code.
    expect((await lookup(stranger, code)).status).toBe(200);
    expect((await lookup(kai, jasCode)).status).toBe(200);
  });
});

describe("add", () => {
  it("makes one live contact: epoch 1, base 1, the adder made it, via kept, nothing else made (C0)", async () => {
    const kai = await newUser("kai");
    const jas = await newUser("jas");
    await mac(kai);
    const before = [
      await count("SELECT COUNT(*) AS n FROM memberships"),
      await count("SELECT COUNT(*) AS n FROM invites"),
      await count("SELECT COUNT(*) AS n FROM grants"),
    ];
    const r = await add(jas, (await getCode(kai)).body.code, { via: "link" });
    expect(r).toMatchObject({
      status: 200,
      body: { role: "invitee", epoch: 1, base: 1, live: true, via: "link", enderUserId: null, mayUndo: false, other: { userId: kai.userId, name: "kai" } },
    });
    expect(r.body.directory.devices.map((d: Json) => d.userId).sort()).toEqual([jas.userId, kai.userId].sort());
    expect(await row(r.body.contactId)).toMatchObject({ inviter_user_id: kai.userId, made_via: "link", live: 1, epoch: 1, base: 1, made_rev: 0, ender_user_id: null });
    // C0: the contact is the only thing that changed.
    expect([
      await count("SELECT COUNT(*) AS n FROM memberships"),
      await count("SELECT COUNT(*) AS n FROM invites"),
      await count("SELECT COUNT(*) AS n FROM grants"),
    ]).toEqual(before);
    expect((await list(kai))[0]).toMatchObject({ role: "inviter", via: "link", other: { userId: jas.userId } });
  });

  it("a double add changes nothing, and two people adding each other at once make one row", async () => {
    const { kai, jas, code, contactId } = await codePair();
    const again = await add(jas, code, { via: "link" });
    expect(again).toMatchObject({ status: 200, body: { contactId, epoch: 1, via: "scan" } });
    // Kai adds Jasmine back: the pair is live, so it is returned as it is.
    const back = await add(kai, (await getCode(jas)).body.code);
    expect(back.body).toMatchObject({ contactId, role: "inviter", via: "scan" });
    expect(await pairRows(kai, jas)).toBe(1);

    const a = await newUser("a");
    const b = await newUser("b");
    const [ca, cb] = [(await getCode(a)).body.code, (await getCode(b)).body.code];
    const both = await Promise.all([add(a, cb), add(b, ca)]);
    expect(both.map((r) => r.status)).toEqual([200, 200]);
    expect(both[0]!.body.contactId).toBe(both[1]!.body.contactId);
    expect(await pairRows(a, b)).toBe(1);
  });

  it("refuses your own code, an unknown one and a bad body with the same 404 / 400", async () => {
    const kai = await newUser("kai");
    const code = (await getCode(kai)).body.code;
    expect((await add(kai, code)).status).toBe(404);
    expect((await add(kai, "y".repeat(22))).status).toBe(404);
    expect((await add(kai, code, { via: "nope" })).status).toBe(400);
    expect((await call("POST", "/v1/contacts/add", { ...as(kai), body: { code, via: "scan", epoch: 0 } })).status).toBe(400);
    expect(await count("SELECT COUNT(*) AS n FROM contacts WHERE user_lo = ?1 OR user_hi = ?1", kai.userId)).toBe(0);
  });
});

describe("removal sticks (P1)", () => {
  it("after the code owner removes it, the adder's add and lookup are the same 404 and nothing changes", async () => {
    const { kai, jas, code, contactId } = await codePair();
    expect((await end(kai, contactId, 1)).body.status).toBe("ok");
    const before = await row(contactId);
    for (const r of [await add(jas, code), await add(jas, code, { epoch: 1 }), await add(jas, code, { epoch: 2 }), await lookup(jas, code)]) {
      expect(r.status).toBe(404);
    }
    expect(await row(contactId)).toEqual(before);
    // Nor does an invite bring it back (the pair's contact is ended).
    const host = await mac(kai);
    const i = await makeInvite(host);
    expect(await accept(jas, i)).toMatchObject({ status: 409, body: { error: { code: "contactEnded" } } });
  });

  it("after the adder removes it, the code owner's own add is refused too (the ender alone re-lives it)", async () => {
    const { kai, jas, contactId } = await codePair();
    expect((await end(jas, contactId, 1)).body.status).toBe("ok");
    const jasCode = (await getCode(jas)).body.code as string;
    expect((await add(kai, jasCode, { epoch: 1 })).status).toBe(404);
    expect((await lookup(kai, jasCode)).status).toBe(404);
    expect((await row(contactId))!.live).toBe(0);
  });

  it("an account deletion's end belongs to nobody: no add brings it back", async () => {
    const { jas, code, contactId } = await codePair();
    await env.DB.prepare("UPDATE contacts SET live = 0, ended_by = 'accountDeleted', ended_at = 5 WHERE contact_id = ?").bind(contactId).run();
    expect((await add(jas, code, { epoch: 1 })).status).toBe(404);
    expect((await lookup(jas, code)).status).toBe(404);
  });
});

describe("a fresh re-live (P5, B6, B8)", () => {
  it("is for the ender with the ended epoch: epoch+1, base = it, the rows go, nothing is restored", async () => {
    const { kai, jas, code, contactId, kaiMac } = await lent();
    expect((await end(jas, contactId, 1)).body.status).toBe("ok");
    expect(await row(contactId)).toMatchObject({ live: 0, ender_user_id: jas.userId, made_rev: 3, pgen: 1 });
    expect([await revocations(kai, jas), await revocations(jas, kai)]).toEqual([1, 1]);
    expect(await liveMemberships(jas)).toBe(0);
    expect(await liveMemberships(kai)).toBe(0);
    expect(await activeGrants(jas)).toBe(0);

    // Without the ended epoch, or with an older one, the ender's own add changes nothing.
    expect((await add(jas, code)).status).toBe(404);
    expect((await add(jas, code, { epoch: 7 })).status).toBe(404);
    expect((await row(contactId))!.live).toBe(0);

    const r = await add(jas, code, { via: "link", epoch: 1 });
    expect(r).toMatchObject({ status: 200, body: { contactId, epoch: 2, base: 2, live: true, via: "link", role: "invitee" } });
    expect(await row(contactId)).toMatchObject({ live: 1, epoch: 2, base: 2, ended_by: null, ender_user_id: null, ended_at: null, made_rev: 0, pgen: 2, inviter_user_id: kai.userId });
    expect([await revocations(kai, jas), await revocations(jas, kai)]).toEqual([0, 0]);
    // C0 and P5: a fresh start grants nothing and brings nothing back.
    expect(await liveMemberships(jas)).toBe(0);
    expect(await liveMemberships(kai)).toBe(0);
    expect(await activeGrants(jas)).toBe(0);
    const state = (await call("GET", "/v1/host/state", { key: kaiMac.sign })).body;
    expect(state.memberships).toEqual([]);
    expect(state.contacts[0]).toMatchObject({ epoch: 2, base: 2, live: true, ender: null });
  });

  it("a late copy of an older add can't re-live it again after a second end", async () => {
    const { kai, jas, code, contactId } = await codePair();
    await end(jas, contactId, 1);
    expect((await add(jas, code, { epoch: 1 })).body.epoch).toBe(2);
    await end(jas, contactId, 2);
    // The first re-add arrives again, late: it names epoch 1, the pair is ended at 2.
    expect((await add(jas, code, { epoch: 1 })).status).toBe(404);
    expect((await row(contactId))!.live).toBe(0);
    expect((await add(jas, code, { epoch: 2 })).body).toMatchObject({ epoch: 3, base: 3 });
    expect(kai.userId).toBeTruthy();
  });

  it("a code that was reset since can't re-live the pair", async () => {
    const { kai, jas, code, contactId } = await codePair();
    await end(jas, contactId, 1);
    await reset(kai);
    expect((await add(jas, code, { epoch: 1 })).status).toBe(404);
    expect((await row(contactId))!.live).toBe(0);
  });
});

describe("either side removes; only the ender undoes", () => {
  it("the adder's remove cuts both directions, and her undo restores exactly that (B2)", async () => {
    const { kai, jas, contactId, kaiMac } = await lent();
    expect(await liveMemberships(jas)).toBe(1);
    expect(await liveMemberships(kai)).toBe(1);
    expect(await activeGrants(jas)).toBe(1);

    expect((await end(jas, contactId, 1)).body).toMatchObject({ status: "ok", epoch: 1, live: false });
    expect(await liveMemberships(jas)).toBe(0);
    expect(await liveMemberships(kai)).toBe(0);
    expect(await activeGrants(jas)).toBe(0);
    const k = (await list(kai))[0];
    expect(k).toMatchObject({ live: false, endedBy: "them", enderUserId: jas.userId, mayUndo: false });
    expect((await list(jas))[0]).toMatchObject({ endedBy: "me", enderUserId: jas.userId, mayUndo: true });
    const hostState = (await call("GET", "/v1/host/state", { key: kaiMac.sign })).body;
    expect(hostState.contacts[0]).toMatchObject({ live: false, ender: "other" });
    expect(hostState.revoked).toEqual([jas.userId]);

    // B1/B2: the one who did not end it can't undo it, on the route or from a Mac.
    expect((await undo(kai, contactId, 1)).status).toBe(403);
    expect((await call("POST", "/v1/host/people/unrevoke", { key: kaiMac.sign, body: { userId: jas.userId, mode: "remove", epoch: 1 } })).status).toBe(403);
    expect((await row(contactId))!.live).toBe(0);

    expect((await undo(jas, contactId, 1)).body).toMatchObject({ status: "ok", epoch: 2, live: true });
    expect(await row(contactId)).toMatchObject({ live: 1, epoch: 2, base: 1, ender_user_id: null, made_rev: 0 });
    expect(await liveMemberships(jas)).toBe(1);
    expect(await liveMemberships(kai)).toBe(1);
    expect(await activeGrants(jas)).toBe(1);
    expect([await revocations(kai, jas), await revocations(jas, kai)]).toEqual([0, 0]);
  });

  it("the code owner's remove (a Mac's remove too) is undone by him alone", async () => {
    const { kai, jas, contactId, kaiMac, jasMac } = await lent();
    const r = await call("POST", "/v1/host/people/revoke", { key: kaiMac.sign, body: { userId: jas.userId, mode: "remove", epoch: 1 } });
    expect(r.body).toMatchObject({ ok: true, status: "ok", epoch: 1, live: false });
    expect(await row(contactId)).toMatchObject({ live: 0, ender_user_id: kai.userId, ended_by: `computer:${kaiMac.cid}` });
    expect((await call("GET", "/v1/host/state", { key: kaiMac.sign })).body.contacts[0]).toMatchObject({ live: false, ender: "owner" });
    expect((await call("GET", "/v1/host/state", { key: jasMac.sign })).body.contacts[0]).toMatchObject({ live: false, ender: "other" });
    expect((await undo(jas, contactId, 1)).status).toBe(403);
    expect((await call("POST", "/v1/host/people/unrevoke", { key: jasMac.sign, body: { userId: kai.userId } })).status).toBe(403);
    expect((await call("POST", "/v1/host/people/unrevoke", { key: kaiMac.sign, body: { userId: jas.userId, mode: "remove", epoch: 1 } })).body).toMatchObject({ status: "ok", epoch: 2, live: true });
    expect(await liveMemberships(jas)).toBe(1);
    expect(await liveMemberships(kai)).toBe(1);
  });

  it("a Mac whose owner did not make the contact still ends it (the inviter test is gone)", async () => {
    const { kai, jas, contactId, jasMac, kaiMac } = await lent();
    // Jasmine scanned Kai's code (he is the inviter); her own Mac removes him all the same.
    const r = await call("POST", "/v1/host/people/revoke", { key: jasMac.sign, body: { userId: kai.userId, mode: "remove", epoch: 1 } });
    expect(r.body).toMatchObject({ ok: true, status: "ok", live: false });
    expect((await row(contactId))!.ender_user_id).toBe(jas.userId);
    // No mode (an old host) is still a pause that can't end a contact: Kai is the inviter, so it is his to pause.
    const kaiMacState = await call("POST", "/v1/host/people/revoke", { key: kaiMac.sign, body: { userId: jas.userId } });
    expect(kaiMacState.body).toMatchObject({ ok: false, status: "removed" });
  });

  it("undo restores only the rows its own end cut, never an older start's (F1, P8)", async () => {
    const { kai, jas, code, contactId } = await lent();
    // Start 1: Kai ends it (his remove cuts Jasmine's membership and grant, and his own on her Mac).
    await end(kai, contactId, 1);
    expect(await liveMemberships(jas)).toBe(0);
    // Kai starts afresh by adding Jasmine's code: epoch 2, base 2, and the old cuts stay.
    const jasCode = (await getCode(jas)).body.code as string;
    expect((await add(kai, jasCode, { epoch: 1 })).body).toMatchObject({ epoch: 2, base: 2 });
    expect(await liveMemberships(jas)).toBe(0);
    // Jasmine ends the new start (it cuts nothing: nothing is live), and undoes it. The older start's rows stay cut.
    expect((await end(jas, contactId, 2)).body.status).toBe("ok");
    expect((await undo(jas, contactId, 2)).body).toMatchObject({ status: "ok", epoch: 3, live: true });
    expect(await liveMemberships(jas)).toBe(0);
    expect(await liveMemberships(kai)).toBe(0);
    expect(await activeGrants(jas)).toBe(0);
    expect(await row(contactId)).toMatchObject({ epoch: 3, base: 2, live: 1 });
    expect(code).toBeTruthy();
  });

  it("a person paused before the remove stays paused through the undo (a made_rev bit per row)", async () => {
    const { kai, jas, contactId, kaiMac } = await lent();
    // Kai pauses Jasmine from his Mac: his row exists, her memberships are cut. Kai is the code's owner, so this is the contact's pause.
    await call("POST", "/v1/host/people/revoke", { key: kaiMac.sign, body: { userId: jas.userId } });
    expect(await revocations(kai, jas)).toBe(1);
    await end(jas, contactId, 1);
    // Only Jasmine's own direction was made by the end.
    expect(await row(contactId)).toMatchObject({ made_rev: jas.userId < kai.userId ? 1 : 2 });
    await undo(jas, contactId, 1);
    expect(await revocations(kai, jas)).toBe(1);
    expect(await revocations(jas, kai)).toBe(0);
    expect(await liveMemberships(kai)).toBe(1); // her Mac's side comes back
    expect(await liveMemberships(jas)).toBe(0); // his pause stands
  });

  it("a remove by the side that did not end it is kept: the ender's undo or fresh re-add doesn't undo it", async () => {
    for (const how of ["undo", "relive"]) {
      const { kai, jas, code, contactId, kaiMac } = await lent();
      expect((await end(jas, contactId, 1)).body.status).toBe("ok");
      // Kai removes it too (before it, a pre-0016 end left his side with neither row nor cuts); his Mac counts it as done.
      await env.DB.prepare("UPDATE memberships SET revoked_at = NULL WHERE user_id = ?").bind(jas.userId).run(); // lent back, as an old end would have left it
      const r = await call("POST", "/v1/host/people/revoke", { key: kaiMac.sign, body: { userId: jas.userId, mode: "remove", epoch: 1 } });
      expect(r.body).toMatchObject({ ok: true, status: "alreadyEnded", live: false });
      expect(await liveMemberships(jas)).toBe(0); // his side cut again, stamped now
      expect(await row(contactId)).toMatchObject({ ender_user_id: jas.userId, made_rev: jas.userId < kai.userId ? 1 : 2 }); // only her own bit left
      // Repeat: nothing more changes.
      await call("POST", "/v1/host/people/revoke", { key: kaiMac.sign, body: { userId: jas.userId, mode: "remove", epoch: 1 } });
      if (how === "undo") expect((await undo(jas, contactId, 1)).body.status).toBe("ok");
      else expect((await add(jas, code, { epoch: 1 })).body.epoch).toBe(2);
      expect(await revocations(kai, jas)).toBe(1); // Kai's direction stays revoked ...
      expect(await liveMemberships(jas)).toBe(0); // ... and cut
      expect(await activeGrants(jas)).toBe(0);
      expect(await revocations(jas, kai)).toBe(0); // hers went with her undo or re-add
      expect((await call("GET", "/v1/host/state", { key: kaiMac.sign })).body.revoked).toEqual([jas.userId]);
    }
  });

  it("a remove that read the contact ended, then lost to the ender's undo or re-add, is staleEpoch and writes nothing", async () => {
    const { kai, jas, code, contactId } = await lent();
    await end(jas, contactId, 1);
    const stale = (await row(contactId)) as unknown as ContactRow; // read while ended
    const c = { req: new Request(ORIGIN), env, exec: { waitUntil() {}, passThroughOnException() {} }, url: new URL(ORIGIN), raw: new Uint8Array(), now: Date.now() } as unknown as Ctx;
    expect((await undo(jas, contactId, 1)).body.status).toBe("ok");
    const before = [await row(contactId), await revocations(kai, jas), await liveMemberships(jas), await liveMemberships(kai)];
    expect(await finishAlreadyEnded(c, stale, 1, kai.userId)).toMatchObject({ status: "staleEpoch", epoch: 2, live: true });
    expect([await row(contactId), await revocations(kai, jas), await liveMemberships(jas), await liveMemberships(kai)]).toEqual(before);
    // A fresh re-add moved it too.
    await end(jas, contactId, 2);
    const stale2 = (await row(contactId)) as unknown as ContactRow;
    expect((await add(jas, code, { epoch: 2 })).body.epoch).toBe(3);
    expect(await finishAlreadyEnded(c, stale2, 2, kai.userId)).toMatchObject({ status: "staleEpoch", epoch: 3, live: true });
    // Still ended at its epoch: kept, and answered alreadyEnded.
    await end(jas, contactId, 3);
    const fresh = (await row(contactId)) as unknown as ContactRow;
    expect(await finishAlreadyEnded(c, fresh, 3, kai.userId)).toMatchObject({ status: "alreadyEnded", epoch: 3, live: false });
  });

  it("a remove racing the ender's undo is never answered alreadyEnded without being kept", async () => {
    for (let i = 0; i < 4; i++) {
      const { kai, jas, contactId, kaiMac } = await lent();
      await end(jas, contactId, 1);
      const [r] = await Promise.all([
        call("POST", "/v1/host/people/revoke", { key: kaiMac.sign, body: { userId: jas.userId, mode: "remove", epoch: 1 } }),
        undo(jas, contactId, 1),
      ]);
      if (r.body.status === "alreadyEnded") expect(await revocations(kai, jas)).toBe(1);
      else expect(["ok", "staleEpoch"]).toContain(r.body.status);
      expect(await row(contactId)).toBeTruthy();
    }
  });

  it("two ends at once: one wins, the other is told it already ended", async () => {
    const { kai, jas, contactId } = await lent();
    const rs = await Promise.all([end(kai, contactId, 1), end(jas, contactId, 1)]);
    expect(rs.map((r) => r.body.status).sort()).toEqual(["alreadyEnded", "ok"]);
    expect([await revocations(kai, jas), await revocations(jas, kai)]).toEqual([1, 1]);
    // The loser's own remove is kept (its bit left made_rev), so only the winner's direction is the ender's to undo.
    expect([1, 2]).toContain((await row(contactId))!.made_rev);
  });
});

describe("a lift or resume restores nothing from before the current start (P8)", () => {
  const unrevoke = (host: TestHost, who: User, body: Json = {}) => call("POST", "/v1/host/people/unrevoke", { key: host.sign, body: { userId: who.userId, ...body } });

  it("the lift after a fresh re-add keeps the old membership cut, and the next bound share is accepted", async () => {
    const { kai, jas: ben, contactId, kaiMac } = await lent();
    // Ben ends the contact, Kai's Mac co-removes (its own row, stamped after Ben's end), then Ben re-adds: base moves.
    expect((await end(ben, contactId, 1)).body.status).toBe("ok");
    expect((await call("POST", "/v1/host/people/revoke", { key: kaiMac.sign, body: { userId: ben.userId, mode: "remove", epoch: 1 } })).status).toBe(200);
    expect(await revocations(kai, ben)).toBe(1);
    expect((await add(ben, (await getCode(kai)).body.code, { epoch: 1 })).body).toMatchObject({ epoch: 2, base: 2 });
    expect(await liveMemberships(ben)).toBe(0);
    // Kai's row still stands and Ben is now the inviter, so the lift is the raw path.
    expect((await unrevoke(kaiMac, ben)).status).toBe(200);
    expect(await revocations(kai, ben)).toBe(0);
    expect(await liveMemberships(ben)).toBe(0);
    expect(await activeGrants(ben)).toBe(0);
    // Ben can take Kai's next share for the current start.
    expect((await accept(ben, await makeInvite(kaiMac, { forUser: ben.userId, madeBase: 2 }))).status).toBe(200);
    expect(await liveMemberships(ben)).toBe(1);
    expect((await unrevoke(kaiMac, ben)).status).toBe(200); // a repeat changes nothing
    expect(await liveMemberships(ben)).toBe(1);
  });

  it("resumeContact after a fresh re-add restores nothing from the old start", async () => {
    const { kai, jas, contactId, kaiMac } = await lent();
    // Kai (the inviter of the invite contact) pauses Jas: his row and the cut are stamped.
    expect((await call("POST", "/v1/host/people/revoke", { key: kaiMac.sign, body: { userId: jas.userId } })).status).toBe(200);
    expect(await liveMemberships(jas)).toBe(0);
    await end(jas, contactId, 1);
    // Jas's own remove ended it; Kai re-adds fresh (the end is Jas's, so Jas re-adds).
    expect((await add(jas, (await getCode(kai)).body.code, { epoch: 1 })).body).toMatchObject({ base: 2 });
    await env.DB.prepare("UPDATE contacts SET inviter_user_id = ? WHERE contact_id = ?").bind(kai.userId, contactId).run();
    expect((await unrevoke(kaiMac, jas)).status).toBe(200); // no mode: an old host's resume
    expect(await revocations(kai, jas)).toBe(0);
    expect(await liveMemberships(jas)).toBe(0);
  });

  it("a pause then resume inside one start still restores exactly", async () => {
    const { kai, jas, kaiMac } = await lent();
    expect(await liveMemberships(jas)).toBe(1);
    await call("POST", "/v1/host/people/revoke", { key: kaiMac.sign, body: { userId: jas.userId } });
    expect(await liveMemberships(jas)).toBe(0);
    expect(await activeGrants(jas)).toBe(0);
    expect((await unrevoke(kaiMac, jas)).status).toBe(200);
    expect(await liveMemberships(jas)).toBe(1);
    expect(await activeGrants(jas)).toBe(1);
    expect(await revocations(kai, jas)).toBe(0);
  });

  it("an end then undo inside one start still restores exactly", async () => {
    const { kai, jas, contactId } = await lent();
    await end(kai, contactId, 1);
    expect(await liveMemberships(jas)).toBe(0);
    expect((await undo(kai, contactId, 1)).body.status).toBe("ok");
    expect(await liveMemberships(jas)).toBe(1);
    expect(await activeGrants(jas)).toBe(1);
  });
});

describe("bound invites (P4, B4, B5)", () => {
  it("another account can't use one made for Jasmine; she can, once, in her fresh start", async () => {
    const { kai, jas } = await codePair();
    const host = await mac(kai);
    const eve = await newUser("eve");
    const i = await makeInvite(host, { forUser: jas.userId, madeBase: 1 });
    expect(i.r.status).toBe(200);
    expect(await accept(eve, i)).toMatchObject({ status: 403, body: { error: { code: "inviteBound" } } });
    expect(await count("SELECT COUNT(*) AS n FROM memberships WHERE user_id = ?", eve.userId)).toBe(0);
    expect((await accept(jas, i)).status).toBe(200);
    expect((await accept(jas, i)).status).toBe(200); // her own repeat is the same membership
    expect(await liveMemberships(jas)).toBe(1);
    expect(await pairRows(kai, eve)).toBe(0);
  });

  it("an invite of an older start is stale after a fresh start (B5), and one for a pair with no contact is stale", async () => {
    const { kai, jas, code, contactId } = await codePair();
    const host = await mac(kai);
    const old = await makeInvite(host, { forUser: jas.userId, madeBase: 1 });
    await end(kai, contactId, 1);
    await end(kai, contactId, 1); // a repeat is fine
    // Kai starts afresh: base 2. The bound invite of base 1 can't seat her.
    const jasCode = (await getCode(jas)).body.code as string;
    expect((await add(kai, jasCode, { epoch: 1 })).body.base).toBe(2);
    expect(await accept(jas, old)).toMatchObject({ status: 410, body: { error: { code: "inviteStale" } } });
    expect(await liveMemberships(jas)).toBe(0);
    const fresh = await makeInvite(host, { forUser: jas.userId, madeBase: 2 });
    expect((await accept(jas, fresh)).status).toBe(200);
    // No contact at all: stale as well.
    const lone = await newUser("lone");
    expect(await accept(lone, await makeInvite(host, { forUser: lone.userId, madeBase: 1 }))).toMatchObject({ status: 410, body: { error: { code: "inviteStale" } } });
    expect(code).toBeTruthy();
  });

  it("any invite is refused while the pair's contact is ended, bound or not, and a bound one needs both fields", async () => {
    const { kai, jas, contactId } = await codePair();
    const host = await mac(kai);
    const bound = await makeInvite(host, { forUser: jas.userId, madeBase: 1 });
    const bearer = await makeInvite(host);
    await end(jas, contactId, 1);
    for (const i of [bound, bearer]) expect(await accept(jas, i)).toMatchObject({ status: 409, body: { error: { code: "contactEnded" } } });
    expect(await liveMemberships(jas)).toBe(0);
    expect((await makeInvite(host, { forUser: jas.userId })).r.status).toBe(400);
    expect((await makeInvite(host, { madeBase: 1 })).r.status).toBe(400);
    expect((await makeInvite(host, { forUser: jas.userId, madeBase: 0 })).r.status).toBe(400);
  });

  it("an unbound invite to someone who is already a contact keeps the contact as it is", async () => {
    const { kai, jas, contactId } = await codePair();
    const host = await mac(kai);
    await join(jas, host);
    expect(await row(contactId)).toMatchObject({ live: 1, made_via: "scan", inviter_user_id: kai.userId });
    expect(await pairRows(kai, jas)).toBe(1);
  });

  it("an invite accept still makes an invite contact, via invite, the inviter its owner", async () => {
    const kai = await newUser("kai");
    const jas = await newUser("jas");
    await join(jas, await mac(kai));
    const [c] = await list(jas);
    expect(c).toMatchObject({ via: "invite", role: "invitee", live: true });
    expect(await row(c.contactId)).toMatchObject({ made_via: "invite", inviter_user_id: kai.userId });
  });
});

describe("invite lifetime", () => {
  const day = 86_400_000;
  it("an unbound invite may last 7 days, not more; a bound one 30", async () => {
    const kai = await newUser("kai");
    const host = await mac(kai);
    expect((await makeInvite(host, { ttl: 7 * day - 60_000 })).r.status).toBe(200);
    expect((await makeInvite(host, { ttl: 7 * day + 60_000 })).r.status).toBe(400);
    expect((await makeInvite(host, { ttl: 2 * day })).r.status).toBe(200); // was refused at 48 h
    expect((await makeInvite(host, { ttl: 30 * day - 60_000, forUser: "user_x", madeBase: 1 })).r.status).toBe(200);
    expect((await makeInvite(host, { ttl: 30 * day + 60_000, forUser: "user_x", madeBase: 1 })).r.status).toBe(400);
  });
});

describe("what a contact shows of the other side", () => {
  it("a code contact: the code's owner sees the adder's email, the adder sees a name only", async () => {
    const { kai, jas } = await codePair();
    expect((await list(kai))[0].other).toEqual({ userId: jas.userId, name: "jas", email: `${jas.userId}@example.com` });
    expect((await list(jas))[0].other).toEqual({ userId: kai.userId, name: "kai", email: null });
  });

  it("an invite contact: both see the other's email, as before", async () => {
    const kai = await newUser("kai");
    const jas = await newUser("jas");
    await join(jas, await mac(kai));
    expect((await list(kai))[0].other.email).toBe(`${jas.userId}@example.com`);
    expect((await list(jas))[0].other.email).toBe(`${kai.userId}@example.com`);
  });

  it("a fresh re-live by the other side flips who added, so the rule follows", async () => {
    const { kai, jas, contactId } = await codePair();
    await end(kai, contactId, 1);
    const jasCode = (await getCode(jas)).body.code as string;
    await add(kai, jasCode, { epoch: 1 }); // Kai adds her now
    expect((await list(jas))[0].other.email).toBe(`${kai.userId}@example.com`);
    expect((await list(kai))[0].other.email).toBeNull();
  });

  it("the host state names each membership by the account's name", async () => {
    const kai = await newUser("kai");
    const jas = await newUser("jas");
    const host = await mac(kai);
    await join(jas, host);
    const m = (await call("GET", "/v1/host/state", { key: host.sign })).body.memberships[0];
    expect(m).toMatchObject({ userId: jas.userId, name: "jas" });
  });
});

describe("the code's owner is the inviter, never the scanner", () => {
  it("A's code added by B: A is the inviter, B the invitee; a re-add by the ender keeps it so", async () => {
    const { kai, jas, code, contactId } = await codePair();
    expect((await list(kai))[0]).toMatchObject({ contactId, role: "inviter" });
    expect((await list(jas))[0]).toMatchObject({ contactId, role: "invitee" });
    // Jasmine removes it and scans again at the ended epoch: still Kai's.
    expect((await end(jas, contactId, 1)).body.status).toBe("ok");
    expect((await add(jas, code, { via: "link", epoch: 1 })).body).toMatchObject({ epoch: 2, role: "invitee" });
    expect(await row(contactId)).toMatchObject({ inviter_user_id: kai.userId, made_via: "link" });
    expect((await list(kai))[0]).toMatchObject({ role: "inviter" });
    expect((await list(jas))[0]).toMatchObject({ role: "invitee" });
  });

  it("the inviter's pause cuts the scanner's access to his computers, and the scanner's pause is no owner's pause", async () => {
    const { kai, jas, contactId, kaiMac, jasMac } = await lent();
    expect(await liveMemberships(jas)).toBe(1);
    expect((await call("POST", "/v1/host/people/revoke", { key: kaiMac.sign, body: { userId: jas.userId, mode: "pause", pgen: 0 } })).status).toBe(200);
    expect(await liveMemberships(jas)).toBe(0);
    expect(await activeGrants(jas)).toBe(0);
    expect((await list(kai))[0]).toMatchObject({ role: "inviter", paused: true });
    // Jasmine pausing Kai from her Mac takes the raw path: her row and her own cuts only, no contact pause.
    const before = await row(contactId);
    expect((await call("POST", "/v1/host/people/revoke", { key: jasMac.sign, body: { userId: kai.userId, mode: "pause", pgen: before!.pgen } })).status).toBe(200);
    expect(await row(contactId)).toMatchObject({ pgen: before!.pgen, live: 1 });
    expect((await list(jas))[0]).toMatchObject({ role: "invitee", paused: false });
  });

  it("the code's owner sees the scanner's email, the scanner a name only, after a re-add too", async () => {
    const { kai, jas, code, contactId } = await codePair();
    await end(jas, contactId, 1);
    await add(jas, code, { epoch: 1 });
    expect((await list(kai))[0].other.email).toBe(`${jas.userId}@example.com`);
    expect((await list(jas))[0].other.email).toBeNull();
  });
});

describe("0020_code_contact_inviter.sql on old data", () => {
  it("moves a scanner-inviter row to the code's owner and leaves invite rows and paused live rows alone", async () => {
    const sql = Object.values(inviterMigration)[0]!;
    const statements = sql
      .split("\n")
      .map((l) => l.replace(/--.*$/, ""))
      .join("\n")
      .split(";")
      .map((s) => s.trim())
      .filter(Boolean);
    expect(statements).toHaveLength(2);
    const tag = ref.b64url(ref.random(4));
    const acct = async (n: string) => {
      const x = `m20_${n}_${tag}`;
      await env.DB.prepare("INSERT INTO accounts(user_id, created_at) VALUES (?, 1)").bind(x).run();
      return x;
    };
    const [a, b, c, d, e, f] = [await acct("a"), await acct("b"), await acct("c"), await acct("d"), await acct("e"), await acct("f")];
    const mk = (n: string, x: string, y: string, inviter: string, via: string | null, live = 1) => {
      const [l, h] = x < y ? [x, y] : [y, x];
      return env.DB.prepare(
        `INSERT INTO contacts(contact_id, user_lo, user_hi, inviter_user_id, epoch, base, live, ended_by, ended_at, made_via, created_at, updated_at)
         VALUES (?, ?, ?, ?, 1, 1, ?, ?, ?, ?, 1, 1)`,
      )
        .bind(`ct_${n}_${tag}`, l, h, inviter, live, live ? null : "owner:x", live ? null : 9, via)
        .run();
    };
    await mk("scan", a, b, b, "scan"); // b scanned a's code
    await mk("link", c, d, c, "link"); // c scanned d's code
    await mk("invite", e, f, e, "invite");
    await mk("old", a, c, a, null);
    await mk("ended", a, d, d, "scan", 0); // ended, no ender recorded
    await mk("paused", b, e, b, "scan"); // b scanned e's code, then paused e
    await env.DB.prepare("INSERT INTO revocations(owner_user_id, user_id, revoked_at) VALUES (?, ?, 1)").bind(b, e).run();
    for (const s of statements) await env.DB.prepare(s).run();
    expect(await row(`ct_scan_${tag}`)).toMatchObject({ inviter_user_id: a });
    expect(await row(`ct_link_${tag}`)).toMatchObject({ inviter_user_id: d });
    expect(await row(`ct_invite_${tag}`)).toMatchObject({ inviter_user_id: e });
    expect(await row(`ct_old_${tag}`)).toMatchObject({ inviter_user_id: a });
    expect(await row(`ct_ended_${tag}`)).toMatchObject({ inviter_user_id: a, ender_user_id: d });
    expect(await row(`ct_paused_${tag}`)).toMatchObject({ inviter_user_id: b });
  });
});

describe("0016_contact_codes.sql on old data", () => {
  it("gives ended rows their ender and maps made_rev 1 to the inviter's bit", async () => {
    const sql = Object.values(migration)[0]!;
    const statements = sql
      .split("\n")
      .map((l) => l.replace(/--.*$/, ""))
      .join("\n")
      .split(";")
      .map((s) => s.trim())
      .filter((s) => /^UPDATE contacts/.test(s));
    expect(statements).toHaveLength(2);
    const tag = ref.b64url(ref.random(4));
    const acct = async (n: string) => {
      const x = `bf_${n}_${tag}`;
      await env.DB.prepare("INSERT INTO accounts(user_id, created_at) VALUES (?, 1)").bind(x).run();
      return x;
    };
    const [a, b, p, q, r] = [await acct("a"), await acct("b"), await acct("p"), await acct("q"), await acct("r")];
    const mk = (n: string, x: string, y: string, inviter: string, live: number, endedBy: string | null, madeRev: number) => {
      const [l, h] = x < y ? [x, y] : [y, x];
      return env.DB.prepare(
        `INSERT INTO contacts(contact_id, user_lo, user_hi, inviter_user_id, epoch, base, live, ended_by, ended_at, made_rev, created_at, updated_at)
         VALUES (?, ?, ?, ?, 1, 1, ?, ?, ?, ?, 1, 1)`,
      )
        .bind(`ct_${n}_${tag}`, l, h, inviter, live, endedBy, live ? null : 9, madeRev)
        .run();
    };
    const lo1 = a < b ? a : b;
    const hi2 = p < q ? q : p;
    await mk("lo", a, b, lo1, 0, `owner:${a}`, 1); // ended, the inviter is user_lo
    await mk("hi", p, q, hi2, 0, "backfill", 1); // ended, the inviter is user_hi
    await mk("del", q, r, q, 0, "accountDeleted", 0);
    await mk("live", p, r, p, 1, null, 0);
    for (const s of statements) await env.DB.prepare(s).run();
    expect(await row(`ct_lo_${tag}`)).toMatchObject({ ender_user_id: lo1, made_rev: 1 });
    expect(await row(`ct_hi_${tag}`)).toMatchObject({ ender_user_id: hi2, made_rev: 2 });
    expect(await row(`ct_del_${tag}`)).toMatchObject({ ender_user_id: null, made_rev: 0 });
    expect(await row(`ct_live_${tag}`)).toMatchObject({ ender_user_id: null, made_rev: 0 });
  });
});

describe("GET /p/<code>", () => {
  const get = (path: string, ip = "10.9.9.9") => SELF.fetch(`${ORIGIN}${path}`, { headers: { "CF-Connecting-IP": ip } });

  it("shows the owner's name and an initial, never an email, behind a locked-down CSP", async () => {
    const kai = await newUser("kai<b>");
    const code = (await getCode(kai)).body.code as string;
    const res = await get(`/p/${code}`);
    expect(res.status).toBe(200);
    expect(res.headers.get("content-type")).toBe("text/html; charset=utf-8");
    expect(res.headers.get("cache-control")).toBe("no-store");
    expect(res.headers.get("referrer-policy")).toBe("no-referrer");
    const html = await res.text();
    expect(html).toContain("kai&lt;b&gt;"); // escaped
    expect(html).not.toContain("kai<b>");
    expect(html).not.toContain("@example.com");
    expect(html).toContain(`data-code="${code}"`);
    expect(html).toContain("Get Kith");
    expect(html).toContain("Open in Kith");
    const csp = res.headers.get("content-security-policy")!;
    for (const d of ["default-src 'none'", "base-uri 'none'", "form-action 'none'", "frame-ancestors 'none'"]) expect(csp).toContain(d);
    const inline = /<script>([\s\S]*?)<\/script>/.exec(html)![1];
    expect(inline).toBe(CONTACT_SCRIPT);
    const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(inline)));
    expect(csp).toContain(`script-src 'sha256-${btoa(String.fromCharCode(...digest))}'`);
    // The pasteboard handoff: Get Kith copies this very link before it goes to the store.
    expect(CONTACT_SCRIPT).toContain("navigator.clipboard.writeText(location.href)");
    expect(CONTACT_SCRIPT).toContain('"kith://contact?code="');
  });

  it("is the same 404 page for an unknown and a reset code, and carries no script", async () => {
    const kai = await newUser("kai");
    const old = (await getCode(kai)).body.code as string;
    await reset(kai);
    const [a, b] = [await get(`/p/${old}`), await get(`/p/${"z".repeat(22)}`)];
    expect([a.status, b.status]).toEqual([404, 404]);
    const [ha, hb] = [await a.text(), await b.text()];
    expect(ha).toBe(hb);
    expect(ha).not.toContain("<script");
    expect(ha).not.toContain("kai");
  });
});
