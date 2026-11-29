// Person-chat pushes (phase4a-build.md §2.5). The push relay (serve/relay) takes pushes signed by a computer, or by this
// Worker for tickets registered with the audience "kith-cloud". A phone hands us such a ticket (PUT v1/devices/push-ticket);
// on an accepted message we tell each recipient phone, through the relay, with the generic line and, when it fits, that
// phone's own sealed row, so its Notification Service Extension can open the text locally. We never hold a message key.

import { b64url, sha256, utf8 } from "./auth";
import type { Env } from "./index";

const DEFAULT_RELAY = "https://kith-relay.lykevin890919.workers.dev";
/** What the sealed row may weigh in the payload (APNs allows 4 KiB in all). Over it the alert stays generic. */
export const MAX_PC_BYTES = 3072;
const TIMEOUT_MS = 5000;

/** What a phone needs to open one message with no network: its own inbox row. */
export interface PushRow {
  msgId: string;
  contactId: string;
  epoch: number;
  senderUserId: string;
  senderKey: string;
  epk: string;
  wrap: string;
  recipientsHash: string;
  sig: string;
  createdAt: number;
  ct: string;
}

export interface PushTarget {
  signKey: string;
  ticket: string;
  row: PushRow;
}

let cached: { seed: string; key: CryptoKey; pub: string } | null = null;

// A raw Ed25519 seed has no WebCrypto import; this is its PKCS#8 wrapper.
const PKCS8_PREFIX = Uint8Array.from([0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20]);

async function signer(seed: string): Promise<{ key: CryptoKey; pub: string }> {
  if (cached?.seed === seed) return cached;
  const raw = Uint8Array.from(atob(seed.replace(/-/g, "+").replace(/_/g, "/")), (ch) => ch.charCodeAt(0));
  if (raw.length !== 32) throw new Error("PUSH_SIGN_KEY must be 32 bytes");
  const der = new Uint8Array(PKCS8_PREFIX.length + 32);
  der.set(PKCS8_PREFIX);
  der.set(raw, PKCS8_PREFIX.length);
  const key = await crypto.subtle.importKey("pkcs8", der, { name: "Ed25519" }, true, ["sign"]);
  const pub = ((await crypto.subtle.exportKey("jwk", key)) as JsonWebKey).x;
  if (!pub) throw new Error("no public key");
  cached = { seed, key, pub };
  return cached;
}

/** The relay's `Kith-Sig` (serve/relay/src/index.ts pusherOf): one request, one body. */
async function signature(env: Env, url: URL, body: string, now: number): Promise<string> {
  const { key, pub } = await signer(env.PUSH_SIGN_KEY!);
  const nonce = b64url(crypto.getRandomValues(new Uint8Array(16)));
  const input = ["kith-sig-v1", "POST", url.host.toLowerCase(), url.pathname + url.search, String(now), nonce, b64url(await sha256(utf8(body)))].join("\n");
  const sig = new Uint8Array(await crypto.subtle.sign({ name: "Ed25519" }, key, utf8(input)));
  return `v=1,kid=${pub},ts=${now},nonce=${nonce},sig=${b64url(sig)}`;
}

/** The push body for one phone: the generic alert always, the sealed row when it fits. */
export function pushBody(t: PushTarget): Record<string, unknown> {
  const pc = t.row;
  const data: Record<string, unknown> = { contactId: pc.contactId };
  if (utf8(JSON.stringify(pc)).length <= MAX_PC_BYTES) data.pc = pc;
  return {
    ticket: t.ticket,
    alert: { title: "Kith", body: "New message" },
    threadId: pc.contactId,
    mutableContent: true,
    data,
  };
}

/**
 * Pushes each phone; never throws. A ticket the relay says is dead is dropped so the next message doesn't try it.
 * Does nothing when the signing key isn't set (a deploy before the secret).
 */
export async function pushPersonChat(env: Env, targets: PushTarget[], now = Date.now()): Promise<void> {
  if (!env.PUSH_SIGN_KEY || !targets.length) return;
  const url = new URL("/push", env.PUSH_RELAY_URL || DEFAULT_RELAY);
  await Promise.all(
    targets.map(async (t) => {
      try {
        const body = JSON.stringify(pushBody(t));
        const res = await fetch(url, {
          method: "POST",
          headers: { "Content-Type": "application/json", "Kith-Sig": await signature(env, url, body, now) },
          body,
          signal: AbortSignal.timeout(TIMEOUT_MS),
        });
        if (res.ok) return;
        const gone = ((await res.json().catch(() => null)) as { gone?: boolean } | null)?.gone === true;
        console.error("person chat push refused", { status: res.status, gone });
        if (gone) await env.DB.prepare("UPDATE devices SET push_ticket = NULL WHERE sign_pub = ?1 AND push_ticket = ?2").bind(t.signKey, t.ticket).run();
      } catch (e) {
        console.error("person chat push failed", { error: String(e) });
      }
    }),
  );
}
