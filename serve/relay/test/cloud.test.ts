// The cloud is a second signer: its key (CLOUD_PUSH_PUB) may push tickets registered for "kith-cloud", and only those.
import assert from "node:assert/strict";
import worker, { CLOUD_AUDIENCE, openTicket, pusherOf, refusal, sealTicket } from "../src/index.ts";

const encoder = new TextEncoder();
const b64url = (bytes: Uint8Array) => Buffer.from(bytes).toString("base64url");
const sha = async (bytes: Uint8Array) => new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));

async function signer() {
  const pair = await crypto.subtle.generateKey({ name: "Ed25519" }, true, ["sign", "verify"]) as CryptoKeyPair;
  const pub = new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey));
  async function request(url: string, body: string) {
    const u = new URL(url);
    const ts = Date.now();
    const nonce = b64url(crypto.getRandomValues(new Uint8Array(16)));
    const input = ["kith-sig-v1", "POST", u.host, u.pathname + u.search, String(ts), nonce, b64url(await sha(encoder.encode(body)))].join("\n");
    const sig = new Uint8Array(await crypto.subtle.sign({ name: "Ed25519" }, pair.privateKey, encoder.encode(input)));
    return new Request(url, { method: "POST", body, headers: { "Kith-Sig": `v=1,kid=${b64url(pub)},ts=${ts},nonce=${nonce},sig=${b64url(sig)}` } });
  }
  return { pub: b64url(pub), request };
}
const cloud = await signer();
const mac = await signer();

const key = Buffer.from(crypto.getRandomValues(new Uint8Array(32))).toString("base64");
const env = { TICKET_KEY: key, CLOUD_PUSH_PUB: cloud.pub, LEGACY_TICKETS_UNTIL: "2000-01-01" } as any;
const now = Date.now();
const alertBody = { alert: { title: "Kith", body: "New message" } };
const answer = async (r: Response) => [r.status, (await r.json() as { gone?: boolean }).gone === true];

// Registration takes the cloud audience for an APNs ticket, but nothing else that isn't a computer id.
const register = (body: unknown) => worker.fetch(new Request("https://relay.test/register", { method: "POST", body: JSON.stringify(body) }), env);
const apns = { token: "ab".repeat(32), env: "sandbox", kind: "alert" };
const reg = await register({ ...apns, computerId: CLOUD_AUDIENCE });
assert.equal(reg.status, 200);
const cloudTicket = (await reg.json() as { ticket: string }).ticket;
assert.equal((await openTicket(env, cloudTicket))?.h, CLOUD_AUDIENCE);
assert.equal((await register({ ...apns, computerId: "kith-cloudx" })).status, 400);

// The cloud's signature names it; a computer's still names the computer.
const body = JSON.stringify({ ticket: cloudTicket, ...alertBody });
assert.deepEqual(await pusherOf(await cloud.request("https://relay.test/push", body), encoder.encode(body), now, cloud.pub), { computerId: CLOUD_AUDIENCE });
const macId = await pusherOf(await mac.request("https://relay.test/push", body), encoder.encode(body), now, cloud.pub);
assert.equal(macId?.computerId?.length, 22);
// Without the key configured, the cloud's key is just another computer.
assert.equal((await pusherOf(await cloud.request("https://relay.test/push", body), encoder.encode(body), now))?.computerId?.length, 22);

// Who may use which ticket.
const t = (await openTicket(env, cloudTicket))!;
assert.equal(refusal(t, { computerId: CLOUD_AUDIENCE }, alertBody, env, now), null);
assert.equal(refusal(t, macId!, alertBody, env, now)?.status, 403);
assert.equal(refusal(t, {}, { ...alertBody, data: { computerId: CLOUD_AUDIENCE } }, env, now)?.status, 403);
const macTicket = (await openTicket(env, await sealTicket(env, { t: "ab".repeat(32), e: "sandbox", k: "alert", h: macId!.computerId!, x: now / 1000 + 60 })))!;
assert.equal(refusal(macTicket, macId!, alertBody, env, now), null);
// The cloud can't push a computer's ticket, even one from before tickets named a computer.
assert.equal(refusal(macTicket, { computerId: CLOUD_AUDIENCE }, alertBody, env, now)?.status, 403);
const legacy = { ...env, LEGACY_TICKETS_UNTIL: "2999-01-01" };
assert.equal(refusal({ t: "ab".repeat(32), e: "sandbox", k: "alert" }, { computerId: CLOUD_AUDIENCE }, alertBody, legacy, now)?.status, 403);
assert.equal(refusal(t, {}, alertBody, legacy, now)?.status, 403);

// End to end through /push: a computer's signed push of the cloud's ticket is refused and told to forget it.
assert.deepEqual(await answer(await worker.fetch(await mac.request("https://relay.test/push", body), env)), [403, true]);
console.log("cloud signer tests ok");
