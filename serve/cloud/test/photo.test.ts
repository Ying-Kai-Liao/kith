// Profile photos: read with the name from Clerk (mocked, as its image host is), stored once per account, named in host
// state, and served by hash only to a computer whose owner or active member the account is.

import { applyD1Migrations } from "cloudflare:test";
import { env as rawEnv } from "cloudflare:workers";
import { sha256 } from "@noble/hashes/sha2.js";
import { Webhook } from "svix";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { call, clerkToken, env, newHost, type Json, type TestHost } from "./helpers";
import { join as bytes, jpeg, png, riffChunk, vp8x, webp } from "./photo-files";
import * as ref from "./ref";
import { fillProfiles, markProfileDue, refreshHostProfiles } from "../src/profile";
import { PHOTO_MAX_BYTES } from "../src/photo";

const realFetch = globalThis.fetch;
let seq = 0;
const uid = (n: string) => `user_${n}_${++seq}_${Array.from(ref.random(4), (b) => b.toString(16).padStart(2, "0")).join("")}`;

/** Clerk's user per id, and what its image host answers per path. */
const clerk = new Map<string, Json>();
const images = new Map<string, () => Response | "down">();
let imagesAsked: { url: URL; redirect: string | undefined; signal: AbortSignal | null | undefined }[] = [];
let elsewhere: string[] = [];
/** While set, image answers wait for it: the answer is what it held when asked. */
let gate: Promise<void> | null = null;

beforeEach(() => {
  clerk.clear();
  images.clear();
  imagesAsked = [];
  elsewhere = [];
  gate = null;
  vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
    const url = new URL(typeof input === "string" ? input : input instanceof URL ? input.href : (input as Request).url);
    if (url.host === "api.clerk.com") {
      const a = clerk.get(url.pathname.split("/").pop()!);
      return a ? Response.json(a) : Response.json({ errors: [] }, { status: 404 });
    }
    if (url.host === "cloud.test") return realFetch(input, init);
    if (url.host !== "img.clerk.com") {
      elsewhere.push(url.href);
      return new Response(jpeg());
    }
    imagesAsked.push({ url, redirect: init?.redirect, signal: init?.signal });
    const answer = images.get(url.pathname)?.() ?? new Response("no", { status: 404 });
    if (gate) await gate;
    if (answer === "down") throw new Error("image host unreachable");
    return answer;
  });
});
afterEach(() => vi.restoreAllMocks());

function hold() {
  let open!: () => void;
  gate = new Promise<void>((resolve) => (open = resolve));
  return () => {
    gate = null;
    open();
  };
}

const user = (over: Json = {}) => ({ first_name: "Sam", last_name: null, username: null, email_addresses: [], ...over });

/** Clerk has this file as the account's photo. */
function uploaded(userId: string, file: Uint8Array | (() => Response | "down"), path = `/${userId}`) {
  clerk.set(userId, user({ has_image: true, image_url: `https://img.clerk.com${path}` }));
  images.set(path, typeof file === "function" ? file : () => new Response(file));
}

async function account(name: string) {
  const id = uid(name);
  await env.DB.prepare("INSERT INTO accounts(user_id, name, created_at) VALUES (?, 'N', 1)").bind(id).run();
  return id;
}

/** Reads the account from Clerk now, as if something had changed. */
async function read(userId: string) {
  await markProfileDue(env, userId);
  await fillProfiles(env, Date.now(), [userId]);
}

const row = (userId: string) =>
  env.DB.prepare("SELECT hash, type, bytes, fetched_at FROM profile_photos WHERE user_id = ?").bind(userId).first<Json>();
const hashOf = (b: Uint8Array) => Array.from(sha256(b), (x) => x.toString(16).padStart(2, "0")).join("");

async function join(host: TestHost, userId: string) {
  const invite = `inv_${ref.b64url(ref.random(8))}`;
  const membership = `mem_${ref.b64url(ref.random(8))}`;
  await env.DB.batch([
    env.DB.prepare("INSERT INTO invites(invite_id, computer_id, token_hash, expires_at, created_at) VALUES (?, ?, 'h', 1, 1)").bind(invite, host.cid),
    env.DB.prepare("INSERT INTO memberships(membership_id, computer_id, user_id, invite_id, created_at) VALUES (?, ?, ?, ?, 1)")
      .bind(membership, host.cid, userId, invite),
  ]);
  return membership;
}

/** A computer claimed by a new account. */
async function owned() {
  const host = await newHost();
  const owner = await account("owner");
  await env.DB.prepare("UPDATE computers SET owner_user_id = ? WHERE id = ?").bind(owner, host.cid).run();
  return { host, owner };
}

const state = async (host: TestHost) => (await call("GET", "/v1/host/state", { key: host.sign })).body;
const photoAt = (host: TestHost, hash: string) => call("GET", `/v1/host/photos/${hash}`, { key: host.sign });

describe("a photo's life", () => {
  it("is stored at the next read, named in host state for the member and the owner, and asked for small", async () => {
    const { host, owner } = await owned();
    const member = await account("member");
    await join(host, member);
    uploaded(owner, jpeg(undefined, [9]));
    uploaded(member, png());
    // The pull itself starts the read of both.
    await state(host);
    await vi.waitFor(async () => {
      const s = await state(host);
      expect(s.owner.photo).toBe(hashOf(jpeg(undefined, [9])));
      expect(s.memberships[0].photo).toBe(hashOf(png()));
    });
    expect(await row(member)).toMatchObject({ type: "image/png" });
    const asked = imagesAsked[0]!;
    expect(Object.fromEntries(asked.url.searchParams)).toEqual({ width: "160", height: "160", fit: "crop" });
    expect(asked.redirect).toBe("manual");
    expect(asked.signal).toBeInstanceOf(AbortSignal);
  });

  it("is null for someone without one, Clerk's generated picture included", async () => {
    const { host, owner } = await owned();
    const member = await account("member");
    await join(host, member);
    clerk.set(member, user({ has_image: false, image_url: "https://img.clerk.com/generated" }));
    await read(member);
    await read(owner);
    const s = await state(host);
    expect(s.owner.photo).toBeNull();
    expect(s.memberships[0].photo).toBeNull();
    expect(imagesAsked).toEqual([]);
  });

  it("is replaced when it changes, and not written when it doesn't", async () => {
    const id = await account("changes");
    uploaded(id, jpeg());
    await read(id);
    await env.DB.prepare("UPDATE profile_photos SET fetched_at = 1 WHERE user_id = ?").bind(id).run();
    await read(id);
    expect((await row(id))!.fetched_at).toBe(1);
    uploaded(id, jpeg(undefined, [7, 7]));
    await read(id);
    const { results } = await env.DB.prepare("SELECT hash, bytes FROM profile_photos WHERE user_id = ?").bind(id).all<Json>();
    expect(results).toHaveLength(1);
    expect(results[0].hash).toBe(hashOf(jpeg(undefined, [7, 7])));
    expect(new Uint8Array(results[0].bytes)).toEqual(jpeg(undefined, [7, 7]));
  });

  it("is deleted when removed in Clerk, or when Clerk no longer has the user", async () => {
    const id = await account("removes");
    uploaded(id, jpeg());
    await read(id);
    clerk.set(id, user({ has_image: false }));
    await read(id);
    expect(await row(id)).toBeNull();
    uploaded(id, jpeg());
    await read(id);
    clerk.delete(id);
    await read(id);
    expect(await row(id)).toBeNull();
  });

  it("is kept when the image can't be fetched, and fetched at a later read", async () => {
    const id = await account("flaky");
    uploaded(id, jpeg());
    await read(id);
    const failures: (() => Response | "down")[] = [
      () => "down",
      () => new Response("busy", { status: 503 }),
      () => new Response(null, { status: 302, headers: { Location: "https://elsewhere.test/a.jpg" } }),
      () => new Response(new ReadableStream({ start: (c) => c.error(new Error("cut off")) })),
    ];
    for (const failure of failures) {
      uploaded(id, failure);
      clerk.set(id, { ...clerk.get(id), first_name: "Renamed" });
      await read(id);
      expect((await row(id))!.hash).toBe(hashOf(jpeg()));
      // The name of the same read is stored all the same.
      expect(await env.DB.prepare("SELECT name FROM accounts WHERE user_id = ?").bind(id).first("name")).toBe("Renamed");
    }
    expect(elsewhere).toEqual([]);
    uploaded(id, jpeg(undefined, [5]));
    await fillProfiles(env, Date.now() + 86_400_000 + 1000, [id]);
    expect((await row(id))!.hash).toBe(hashOf(jpeg(undefined, [5])));
  });

  it("is none, not the old one, when Clerk has one we refuse", async () => {
    const big = new Uint8Array(PHOTO_MAX_BYTES + 1);
    big.set(jpeg());
    let cancelled = false;
    const endless = () =>
      new Response(
        new ReadableStream({
          pull: (c) => c.enqueue(new Uint8Array(16 * 1024)),
          cancel: () => {
            cancelled = true;
          },
        }),
      );
    const refused: Record<string, () => Response> = {
      "too big, no length": () => new Response(new ReadableStream({ start: (c) => (c.enqueue(big), c.close()) })),
      "too big, a small length claimed": () => new Response(new ReadableStream({ start: (c) => (c.enqueue(big), c.close()) }), { headers: { "Content-Length": "10" } }),
      "a large length claimed": () => new Response(jpeg(), { headers: { "Content-Length": String(PHOTO_MAX_BYTES + 1) } }),
      "without end": endless,
      "a GIF called a JPEG": () => new Response(bytes("GIF89a;"), { headers: { "Content-Type": "image/jpeg" } }),
      "HTML called a JPEG": () => new Response("<!doctype html>", { headers: { "Content-Type": "image/jpeg" } }),
      "an animated WebP": () => new Response(webp(vp8x(2), riffChunk("ANIM", "123456"), riffChunk("ANMF", "f"))),
      "a truncated JPEG": () => new Response(jpeg().subarray(0, 20)),
    };
    const id = await account("refused");
    for (const [what, answer] of Object.entries(refused)) {
      uploaded(id, jpeg());
      await read(id);
      expect(await row(id), what).not.toBeNull();
      uploaded(id, answer);
      await read(id);
      expect(await row(id), what).toBeNull();
    }
    expect(cancelled).toBe(true);
  });

  it("is only ever fetched from Clerk's image host over https", async () => {
    const id = await account("urls");
    for (const url of [
      "http://img.clerk.com/a",
      "https://img.clerk.com.elsewhere.test/a",
      "https://elsewhere.test/a",
      "https://user:pass@img.clerk.com/a",
      "https://img.clerk.com:8443/a",
      "not a url",
      null,
    ]) {
      uploaded(id, jpeg());
      await read(id);
      imagesAsked = [];
      clerk.set(id, user({ has_image: true, image_url: url }));
      await read(id);
      expect(await row(id), String(url)).toBeNull();
      expect(imagesAsked).toEqual([]);
    }
    expect(elsewhere).toEqual([]);
  });
});

describe("a slow image", () => {
  it("holds up neither accepting an invite nor host state", async () => {
    const { host } = await owned();
    const inviteId = `inv_${ref.b64url(ref.random(8))}`;
    const secret = ref.b64url(ref.random(32));
    const hex = Array.from(sha256(ref.enc.encode(secret)), (x) => x.toString(16).padStart(2, "0")).join("");
    await env.DB.prepare("INSERT INTO invites(invite_id, computer_id, token_hash, expires_at, created_at) VALUES (?, ?, ?, ?, 1)")
      .bind(inviteId, host.cid, hex, Date.now() + 3_600_000)
      .run();
    const me = uid("joins");
    uploaded(me, jpeg());
    const release = hold();
    const token = await clerkToken(me, { email: undefined });
    expect((await call("POST", `/v1/invites/${inviteId}/accept`, { token, body: { token: secret } })).status).toBe(200);
    expect((await state(host)).memberships[0]).toMatchObject({ name: "Sam", photo: null });
    release();
    await vi.waitFor(async () => expect((await state(host)).memberships[0].photo).toBe(hashOf(jpeg())));
  });

  it("can't bring back the photo of an account deleted meanwhile", async () => {
    const id = await account("deleted");
    const other = await account("same_picture");
    uploaded(id, jpeg(), "/same");
    uploaded(other, jpeg(), "/same");
    await read(id);
    await read(other);
    await markProfileDue(env, id);
    const release = hold();
    imagesAsked = [];
    const late = fillProfiles(env, Date.now(), [id]);
    await vi.waitFor(() => expect(imagesAsked).toHaveLength(1));
    const payload = JSON.stringify({ type: "user.deleted", data: { id } });
    const at = new Date();
    const msg = `msg_${ref.b64url(ref.random(8))}`;
    const signed = {
      "svix-id": msg,
      "svix-timestamp": String(Math.floor(at.getTime() / 1000)),
      "svix-signature": new Webhook(env.CLERK_WEBHOOK_SECRET!).sign(msg, at, payload),
    };
    expect((await call("POST", "/v1/webhooks/clerk", { body: JSON.parse(payload), headers: signed })).status).toBe(200);
    expect(await row(id)).toBeNull();
    release();
    await late;
    expect(await row(id)).toBeNull();
    // Somebody else's copy of the same picture stays.
    expect((await row(other))!.hash).toBe(hashOf(jpeg()));
  });

  it("can't overwrite what a read after a newer user.updated found", async () => {
    const id = await account("stale");
    uploaded(id, jpeg(), "/old");
    const release = hold();
    const early = fillProfiles(env, Date.now(), [id]);
    await vi.waitFor(() => expect(imagesAsked).toHaveLength(1));
    gate = null;
    uploaded(id, jpeg(undefined, [8]), "/new");
    await read(id);
    release();
    await early;
    expect((await row(id))!.hash).toBe(hashOf(jpeg(undefined, [8])));
  });
});

describe("the owner's account", () => {
  it("is refreshed by their computer's pull", async () => {
    const { host, owner } = await owned();
    uploaded(owner, jpeg());
    await refreshHostProfiles(env, Date.now(), host.cid, owner);
    expect(await row(owner)).not.toBeNull();
  });
});

describe("GET /v1/host/photos/{hash}", () => {
  const notFound = async (r: Promise<{ status: number; body: Json }>) => {
    const got = await r;
    expect([got.status, got.body.error]).toEqual([404, { code: "notFound", message: "notFound" }]);
  };
  /** An account with a photo of its own. */
  async function pictured(n: number) {
    const id = await account(`p${n}`);
    const file = jpeg(undefined, [n, seq & 255, ...ref.random(4).map((x) => x & 127)]);
    uploaded(id, file);
    await read(id);
    return { id, file, hash: hashOf(file) };
  }

  it("answers the owner's computer and one with the account as an active member", async () => {
    const { host, owner } = await owned();
    uploaded(owner, jpeg(undefined, [11]));
    await read(owner);
    const member = await pictured(1);
    await join(host, member.id);
    for (const [hash, file] of [[hashOf(jpeg(undefined, [11])), jpeg(undefined, [11])], [member.hash, member.file]] as const) {
      const r = await photoAt(host, hash);
      expect([r.status, r.body]).toEqual([200, { type: "image/jpeg", data: ref.b64url(file) }]);
    }
  });

  it("is the same not-found for an unknown hash, a stranger, a revoked member and one who left", async () => {
    const { host } = await owned();
    const stranger = await pictured(2);
    await notFound(photoAt(host, stranger.hash));
    await notFound(photoAt(host, "0".repeat(64)));
    await notFound(photoAt(host, "nonsense"));
    const revoked = await pictured(3);
    const membership = await join(host, revoked.id);
    expect((await photoAt(host, revoked.hash)).status).toBe(200);
    expect((await call("POST", `/v1/host/memberships/${membership}/revoke`, { key: host.sign })).status).toBe(200);
    await notFound(photoAt(host, revoked.hash));
    const leaver = await pictured(4);
    await join(host, leaver.id);
    await env.DB.prepare("UPDATE memberships SET revoked_at = 2, left_at = 2 WHERE user_id = ?").bind(leaver.id).run();
    await notFound(photoAt(host, leaver.hash));
    // Another computer's member is nothing to this one.
    const other = await owned();
    const theirs = await pictured(5);
    await join(other.host, theirs.id);
    await notFound(photoAt(host, theirs.hash));
    expect((await photoAt(other.host, theirs.hash)).status).toBe(200);
  });

  it("judges two accounts with one picture each by itself", async () => {
    const { host } = await owned();
    const a = await account("twin_a");
    const b = await account("twin_b");
    const file = jpeg(undefined, [42, 42]);
    uploaded(a, file);
    uploaded(b, file);
    await read(a);
    await read(b);
    await notFound(photoAt(host, hashOf(file)));
    await join(host, b);
    expect((await photoAt(host, hashOf(file))).status).toBe(200);
  });

  it("answers no unsigned call, device, unclaimed computer or blocked computer", async () => {
    const { host } = await owned();
    const member = await pictured(6);
    await join(host, member.id);
    const path = `/v1/host/photos/${member.hash}`;
    expect((await call("GET", path)).status).toBe(401);
    const token = await clerkToken(member.id);
    const key = ref.signKey();
    expect((await call("POST", "/v1/devices", { token, key, body: { name: "phone", platform: "ios" } })).status).toBe(200);
    for (const as of [{ key }, { key, token }]) {
      const r = await call("GET", path, as);
      expect([r.status, r.body.error.code]).toEqual([404, "unknownComputer"]);
    }
    await env.DB.prepare("UPDATE computers SET owner_user_id = NULL WHERE id = ?").bind(host.cid).run();
    await notFound(photoAt(host, member.hash));
    await env.DB.prepare("UPDATE computers SET status = 'blocked' WHERE id = ?").bind(host.cid).run();
    expect((await photoAt(host, member.hash)).status).toBe(403);
  });
});

describe("migration 0021", () => {
  it("makes checked accounts due again, keeping names, emails and the ones Clerk doesn't know", async () => {
    const db = (rawEnv as unknown as { ANDROID_MIGRATION_DB: D1Database }).ANDROID_MIGRATION_DB;
    const at = env.TEST_MIGRATIONS.findIndex((m) => m.name === "0021_profile_photos.sql");
    await applyD1Migrations(db, env.TEST_MIGRATIONS.slice(0, at));
    await db.prepare(
      `INSERT INTO accounts(user_id, name, email, status, created_at, profile_checked_at) VALUES
        ('checked', 'N', 'n@example.com', 'active', 1, 5), ('deleted', NULL, NULL, 'deleted', 1, 5),
        ('never', NULL, NULL, 'active', 1, NULL), ('unknown', NULL, NULL, 'active', 1, ${Number.MAX_SAFE_INTEGER})`,
    ).run();
    await applyD1Migrations(db, env.TEST_MIGRATIONS.slice(at));
    const { results } = await db.prepare("SELECT user_id, name, email, profile_checked_at AS checked FROM accounts ORDER BY user_id").all();
    expect(results).toEqual([
      { user_id: "checked", name: "N", email: "n@example.com", checked: 0 },
      { user_id: "deleted", name: null, email: null, checked: 5 },
      { user_id: "never", name: null, email: null, checked: null },
      { user_id: "unknown", name: null, email: null, checked: Number.MAX_SAFE_INTEGER },
    ]);
  });
});
