// POST /v1/me/delete against a faked Clerk and Apple: "failed" always means the account works whole, a lost answer is never
// "failed", and once the login is gone the access is too.

import { Webhook } from "svix";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { call, clerkToken, env, newHost, type Json, type TestHost } from "./helpers";
import * as ref from "./ref";

const realFetch = globalThis.fetch.bind(globalThis);
/** What Clerk does with a DELETE: does it, refuses, does it and loses the answer, or never gets it. */
let onDelete: "ok" | "refuse" | "done-lost" | "lost" = "ok";
let clerkDown = false;
let apple = false;
let appleStatus = 200;
let users = new Set<string>();
let ended = new Set<string>();
let asked: string[] = [];
let appleAsked: { path: string; fields: URLSearchParams }[] = [];

beforeEach(() => {
  [onDelete, clerkDown, apple, appleStatus] = ["ok", false, false, 200];
  [users, ended, asked, appleAsked] = [new Set(), new Set(), [], []];
  vi.spyOn(console, "error").mockImplementation(() => {});
  vi.spyOn(console, "warn").mockImplementation(() => {});
  vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
    const url = new URL(typeof input === "string" ? input : input instanceof URL ? input.href : (input as Request).url);
    if (url.host === "appleid.apple.com") {
      appleAsked.push({ path: url.pathname, fields: new URLSearchParams(String(init?.body)) });
      return Response.json(url.pathname === "/auth/token" ? { refresh_token: "r_1" } : {}, { status: appleStatus });
    }
    if (url.host !== "api.clerk.com") return realFetch(input, init);
    const [, , kind, id] = url.pathname.split("/") as [string, string, string, string];
    if (kind === "sessions") {
      const live = users.has(id.replace(/^sess_/, "")) && !ended.has(id);
      return Response.json({ id, status: live ? "active" : "ended" }, { status: live ? 200 : 404 });
    }
    if (init?.method === "DELETE") {
      asked.push(id);
      if (onDelete === "refuse") return Response.json({}, { status: 500 });
      if (onDelete === "lost") throw new Error("lost");
      users.delete(id);
      if (onDelete === "done-lost") throw new Error("lost");
      return Response.json({ deleted: true });
    }
    if (clerkDown) throw new Error("down");
    if (!users.has(id)) return Response.json({}, { status: 404 });
    return Response.json({ id, external_accounts: apple ? [{ provider: "oauth_apple" }] : [] });
  });
});
afterEach(() => vi.restoreAllMocks());

let seq = 0;
async function newUser() {
  const userId = `user_del_${++seq}_${ref.b64url(ref.random(6)).replace(/[-_]/g, "x")}`;
  users.add(userId);
  const token = await clerkToken(userId);
  const key = ref.signKey();
  expect((await call("POST", "/v1/devices", { token, key, body: { name: "iPhone", platform: "ios" } })).status).toBe(200);
  return { userId, token, key };
}
type User = Awaited<ReturnType<typeof newUser>>;

/** An owner with a computer. */
async function owner(): Promise<User & { host: TestHost }> {
  const u = await newUser();
  const host = await newHost();
  await env.DB.prepare("UPDATE computers SET owner_user_id = ?, claimed_at = 1 WHERE id = ?").bind(u.userId, host.cid).run();
  return { ...u, host };
}

const del = (u: User, body: Json = {}, token = u.token) => call("POST", "/v1/me/delete", { token, body: { userId: u.userId, ...body } });
const account = (u: User) =>
  env.DB.prepare("SELECT status, name, email FROM accounts WHERE user_id = ?").bind(u.userId).first<{ status: string; name: string | null; email: string | null }>();

async function works(u: User & { host: TestHost }) {
  expect((await call("GET", "/v1/me", { token: u.token })).body.userId).toBe(u.userId);
  expect((await call("GET", "/v1/host/state", { key: u.host.sign })).body.owner.userId).toBe(u.userId);
}
async function gone(u: User & { host: TestHost }) {
  expect(await account(u)).toEqual({ status: "deleted", name: null, email: null });
  expect((await call("GET", "/v1/me", { token: u.token })).body.error.code).toBe("accountDeleted");
  expect((await call("GET", "/v1/host/state", { key: u.host.sign })).body.owner).toBeNull();
}

describe("deleting your account", () => {
  it("ends the login, the name, email and photo, and the access; asking again says deleted", async () => {
    const u = await owner();
    await env.DB.prepare("INSERT INTO profile_photos(user_id, hash, type, bytes, fetched_at) VALUES (?, 'h', 'image/png', x'00', 1)").bind(u.userId).run();
    const r = await del(u);
    expect(r).toEqual({ status: 200, body: { deleted: true, appleLeft: false } });
    await gone(u);
    expect(await env.DB.prepare("SELECT 1 FROM profile_photos WHERE user_id = ?").bind(u.userId).first()).toBeNull();
    expect((await del(u)).body).toEqual({ deleted: true, appleLeft: null });
    expect(asked).toEqual([u.userId]);
  });

  it("names what the question needs: my computers, who shares with me, who I let in", async () => {
    const [u, sharer, guest, paused] = [await owner(), await owner(), await newUser(), await newUser()];
    await env.DB.prepare("UPDATE accounts SET name = 'Rowan Pike' WHERE user_id = ?").bind(sharer.userId).run();
    await env.DB.prepare("UPDATE accounts SET name = 'Ines Duarte' WHERE user_id = ?").bind(guest.userId).run();
    const member = async (computer: string, userId: string, revoked: number | null) => {
      const id = `${computer}_${userId}`;
      await env.DB.prepare("INSERT INTO invites(invite_id, computer_id, token_hash, expires_at, created_at) VALUES (?, ?, 'h', 1, 1)").bind(id, computer).run();
      await env.DB.prepare("INSERT INTO memberships(membership_id, computer_id, user_id, invite_id, created_at, revoked_at) VALUES (?, ?, ?, ?, 1, ?)")
        .bind(id, computer, userId, id, revoked)
        .run();
    };
    await member(sharer.host.cid, u.userId, null);
    await member(u.host.cid, guest.userId, null);
    await member(u.host.cid, paused.userId, 2); // cut already, so loses nothing
    const name = (await env.DB.prepare("SELECT name FROM computers WHERE id = ?").bind(u.host.cid).first<{ name: string }>())!.name;

    const r = await call("GET", "/v1/me/delete", { token: u.token });
    expect(r.body).toEqual({ macs: [name], sharers: [{ userId: sharer.userId, name: "Rowan Pike" }], people: [{ userId: guest.userId, name: "Ines Duarte" }], bots: [] });
    expect((await call("GET", "/v1/me/delete", { token: await clerkToken(u.userId, { azp: "https://web.test" }) })).status).toBe(403);
    expect((await call("GET", "/v1/me/delete", {})).status).toBe(401);
  });

  it("deletes only the caller's own account, from an app, with a live session", async () => {
    const [u, other] = [await owner(), await owner()];
    expect((await del(u, { userId: other.userId })).status).toBe(403);
    expect((await call("POST", "/v1/me/delete", { token: u.token })).status).toBe(400);
    expect((await call("POST", "/v1/me/delete", { body: { userId: u.userId } })).status).toBe(401);
    expect((await del(u, {}, await clerkToken(u.userId, { azp: "https://web.test" }))).status).toBe(403);
    ended.add(`sess_${u.userId}`);
    expect((await del(u)).status).toBe(401);
    expect(asked).toEqual([]);
    await works(u);
    await works(other);
  });

  it("says failed only when the account still works whole", async () => {
    const u = await owner();
    onDelete = "refuse";
    expect((await del(u)).body.error.code).toBe("internal");
    await works(u);
    clerkDown = true;
    expect((await del(u)).body.error.code).toBe("internal");
    expect(asked).toHaveLength(1); // not even asked while Clerk can't be read
    clerkDown = false;
    await works(u);
  });

  it("a lost answer: deleted when the login is gone, unsure when it can't tell, and the next try settles it", async () => {
    const u = await owner();
    onDelete = "done-lost";
    expect((await del(u)).body.deleted).toBe(true);
    await gone(u);

    const v = await owner();
    onDelete = "lost";
    const r = await del(v);
    expect([r.status, r.body.error.code]).toEqual([504, "deleteUnsure"]);
    await works(v);
    // It landed after all: the next try finds no login and ends the access.
    users.delete(v.userId);
    expect((await del(v)).body).toEqual({ deleted: true, appleLeft: null });
    await gone(v);
  });

  it("when our half fails after the login went, the webhook finishes it", async () => {
    const u = await owner();
    await env.DB.prepare("CREATE TRIGGER no_delete BEFORE INSERT ON audit_events WHEN NEW.action = 'account.delete' BEGIN SELECT RAISE(ABORT, 'no'); END").run();
    try {
      expect((await del(u)).body.deleted).toBe(true);
      expect((await account(u))?.status).toBe("active");
    } finally {
      await env.DB.prepare("DROP TRIGGER no_delete").run();
    }
    const payload = { type: "user.deleted", data: { id: u.userId } };
    const [id, now] = [`msg_${u.userId}`, new Date()];
    const headers = { "svix-id": id, "svix-timestamp": String(Math.floor(now.getTime() / 1000)), "svix-signature": new Webhook(env.CLERK_WEBHOOK_SECRET!).sign(id, now, JSON.stringify(payload)) };
    expect((await call("POST", "/v1/webhooks/clerk", { body: payload, headers })).status).toBe(200);
    await gone(u);
  });

  it("ends Sign in with Apple after the delete, and says when it couldn't", async () => {
    apple = true;
    const u = await owner();
    expect((await del(u, { appleCode: "c_1" })).body).toEqual({ deleted: true, appleLeft: false });
    expect(appleAsked.map((a) => a.path)).toEqual(["/auth/token", "/auth/revoke"]);
    expect(appleAsked[0]!.fields.get("code")).toBe("c_1");
    expect(appleAsked[1]!.fields.get("token")).toBe("r_1");
    const [head, claims, sig] = appleAsked[0]!.fields.get("client_secret")!.split(".") as [string, string, string];
    const json = (p: string) => JSON.parse(atob(p.replace(/-/g, "+").replace(/_/g, "/")));
    expect(json(head)).toEqual({ alg: "ES256", kid: env.APPLE_KEY_ID });
    expect(json(claims)).toMatchObject({ iss: env.APPLE_TEAM_ID, sub: env.APPLE_CLIENT_ID, aud: "https://appleid.apple.com" });
    expect(sig).toHaveLength(86); // r and s, 64 bytes, as a JWT wants them

    appleStatus = 400;
    const v = await owner();
    expect((await del(v, { appleCode: "c_2" })).body).toEqual({ deleted: true, appleLeft: true });
    await gone(v);
    // From the Mac there is no code to give.
    const w = await owner();
    expect((await del(w)).body.appleLeft).toBe(true);
  });
});
