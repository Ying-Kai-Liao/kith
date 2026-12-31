// The iPhone link on invite pages: only a live invite's own TestFlight address, never on /download or /p/.

import { describe, expect, it } from "vitest";
import { sha256 } from "@noble/hashes/sha2.js";
import { call, clerkToken, env, newHost, type TestHost } from "./helpers";
import * as ref from "./ref";
import { downloadPage } from "../src/routes/download";
import { contactPage, invitePage } from "../src/routes/pages";
import type { Ctx } from "../src/routes/common";

const TF = "https://testflight.apple.com/join/abcd1234";
const STORE = "https://apps.apple.com/app/id1";

let seq = 0;
async function newUser(name: string) {
  const userId = `user_${name}_${++seq}_${ref.b64url(ref.random(4))}`;
  const token = await clerkToken(userId);
  const key = ref.signKey();
  const r = await call("POST", "/v1/devices", { token, key, body: { name: "iPhone", platform: "ios" } });
  expect(r.status).toBe(200);
  return { userId, token, key };
}

const hex = (b: Uint8Array) => Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");

/** An owner with a claimed host, so the host can post invites. */
async function claimedHost(): Promise<{ host: TestHost }> {
  const owner = await newUser("owner");
  const host = await newHost();
  const c = await call("POST", "/v1/claims", { token: owner.token });
  const boxKey = ref.b64url(host.box.pub);
  const sig = ref.b64url(ref.sign(host.sign, ref.enc.encode(ref.claimCanonical(c.body.claimId, c.body.nonce, owner.userId, host.cid, boxKey))));
  const r = await call("POST", `/v1/claims/${c.body.claimId}/complete`, {
    token: owner.token,
    body: { computerId: host.cid, signKey: ref.b64url(host.sign.pub), boxKey, name: "Studio", platform: "macos", device: "mac", version: "0.1.0", sig },
  });
  expect(r.status).toBe(200);
  return { host };
}

async function postInvite(host: TestHost, ttl = 24 * 3600_000) {
  const inviteId = `inv_${ref.b64url(ref.random(8))}`;
  const token = ref.b64url(ref.random(32));
  const tokenHash = hex(sha256(ref.enc.encode(token)));
  const r = await call("POST", "/v1/host/invites", { key: host.sign, body: { inviteId, tokenHash, expiresAt: Date.now() + ttl } });
  expect(r).toEqual({ status: 200, body: { ok: true } });
  return { inviteId, token };
}

/** The /i/ page for an invite on `host`, with the given variables and database. */
const invitePageFor = async (host: TestHost, inviteId: string, vars: Record<string, string> = {}, db?: unknown) => {
  const e = { ...env, ...vars, ...(db ? { DB: db } : {}) };
  const url = new URL(`https://cloud.test/i/${host.cid}/${inviteId}`);
  const res = await invitePage({ env: e, url } as unknown as Ctx, [host.cid, inviteId]);
  expect(res.status).toBe(200);
  return res.text();
};

describe("the invite page's iPhone link", () => {
  it("is the invite's own TestFlight address while the invite is live", async () => {
    const { host } = await claimedHost();
    const { inviteId } = await postInvite(host);
    const html = await invitePageFor(host, inviteId, { KITH_IOS_INVITE_URL: TF });
    expect(html).toContain(`data-ios="${TF}"`);
  });

  it("is not in the page of a made-up, expired, used or cancelled invite", async () => {
    const { host } = await claimedHost();
    const vars = { KITH_IOS_INVITE_URL: TF };
    const made = await invitePageFor(host, "inv_made_up_1", vars);
    expect(made).not.toContain("testflight");
    expect(made).not.toContain(TF);

    const expired = await postInvite(host);
    await env.DB.prepare("UPDATE invites SET expires_at = 1 WHERE invite_id = ?").bind(expired.inviteId).run();

    const used = await postInvite(host);
    const friend = await newUser("friend");
    const accepted = await call("POST", `/v1/invites/${used.inviteId}/accept`, { token: friend.token, body: { token: used.token } });
    expect(accepted.status).toBe(200);

    const cancelled = await postInvite(host);
    const revoked = await call("POST", `/v1/host/invites/${cancelled.inviteId}/revoke`, { key: host.sign });
    expect(revoked.status).toBe(200);

    for (const id of [expired.inviteId, used.inviteId, cancelled.inviteId]) {
      const html = await invitePageFor(host, id, vars);
      expect(html, id).not.toContain("testflight");
      expect(html, id).not.toContain(TF);
    }
  });

  it("is ignored when the value is not an Apple store address", async () => {
    const { host } = await claimedHost();
    const { inviteId } = await postInvite(host);
    const html = await invitePageFor(host, inviteId, { KITH_IOS_INVITE_URL: "https://evil.test/join/x" });
    expect(html).not.toContain("evil.test");
    expect(html).not.toContain("data-ios");
  });

  it("falls back to KITH_IOS_URL when it is set and the invite is not live, and prefers the invite's link when it is", async () => {
    const { host } = await claimedHost();
    const live = await postInvite(host);
    const expired = await postInvite(host);
    await env.DB.prepare("UPDATE invites SET expires_at = 1 WHERE invite_id = ?").bind(expired.inviteId).run();
    const both = { KITH_IOS_INVITE_URL: TF, KITH_IOS_URL: STORE };
    expect(await invitePageFor(host, live.inviteId, both)).toContain(`data-ios="${TF}"`);
    const gone = await invitePageFor(host, expired.inviteId, both);
    expect(gone).toContain(`data-ios="${STORE}"`);
    expect(gone).not.toContain("testflight");
  });

  it("still loads without the invite's link when the lookup fails", async () => {
    const { host } = await claimedHost();
    const { inviteId } = await postInvite(host);
    const broken = { prepare: () => { throw new Error("database unavailable"); } };
    const html = await invitePageFor(host, inviteId, { KITH_IOS_INVITE_URL: TF }, broken);
    expect(html).not.toContain("testflight");
    expect(html).toContain('<button id="get" type="button">Get Kith</button>');
    expect(await invitePageFor(host, inviteId, { KITH_IOS_INVITE_URL: TF, KITH_IOS_URL: STORE }, broken)).toContain(`data-ios="${STORE}"`);
  });

  it("titles a contact page of an account without a name, never as someone", async () => {
    const kai = await newUser("kai");
    const code = (await call("GET", "/v1/me/code", { token: kai.token, key: kai.key })).body.code as string;
    await env.DB.prepare("UPDATE accounts SET name = NULL").run();
    const req = new Request(`https://cloud.test/p/${code}`, { headers: { "CF-Connecting-IP": "10.7.7.8" } });
    const html = await (await contactPage({ env: { ...env }, req } as unknown as Ctx, [code])).text();
    expect(html).toContain("<h1>A Kith user</h1>\n<p>wants to be your contact on Kith.");
    expect(html).not.toContain("Someone");
  });

  it("never reaches /download or /p/", async () => {
    const vars = { KITH_IOS_INVITE_URL: TF };
    const download = await (await downloadPage({ env: { ...env, ...vars } } as unknown as Ctx)).text();
    expect(download).not.toContain(TF);
    const kai = await newUser("kai");
    const code = (await call("GET", "/v1/me/code", { token: kai.token, key: kai.key })).body.code as string;
    const req = new Request(`https://cloud.test/p/${code}`, { headers: { "CF-Connecting-IP": "10.7.7.7" } });
    const contact = await (await contactPage({ env: { ...env, ...vars }, req } as unknown as Ctx, [code])).text();
    expect(contact).toContain("wants to be your contact");
    expect(contact).not.toContain(TF);
  });
});
