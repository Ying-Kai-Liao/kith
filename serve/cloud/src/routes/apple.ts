// Ends Sign in with Apple for a deleted account. Deleting the Clerk user leaves the link on Apple's side, and Apple wants
// the app to end it. Without the key (APPLE_*) or after any failure the account is still deleted, and the app is told so
// it can say how to remove Kith in the iPhone's Settings.

import type { Env } from "../index";
import { b64url, utf8 } from "../auth";

const APPLE = "https://appleid.apple.com";

/** The client secret Apple takes: a short JWT signed with the key. Null when the key isn't set. */
async function clientSecret(env: Env): Promise<string | null> {
  const { APPLE_TEAM_ID: team, APPLE_KEY_ID: kid, APPLE_PRIVATE_KEY: pem, APPLE_CLIENT_ID: client } = env;
  if (!team || !kid || !pem || !client) return null;
  const der = Uint8Array.from(atob(pem.replace(/-----[^-]+-----|\s/g, "")), (ch) => ch.charCodeAt(0));
  const key = await crypto.subtle.importKey("pkcs8", der, { name: "ECDSA", namedCurve: "P-256" }, false, ["sign"]);
  const now = Math.floor(Date.now() / 1000);
  const part = (v: unknown) => b64url(utf8(JSON.stringify(v)));
  const head = `${part({ alg: "ES256", kid })}.${part({ iss: team, iat: now, exp: now + 300, aud: APPLE, sub: client })}`;
  const sig = await crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, key, utf8(head));
  return `${head}.${b64url(new Uint8Array(sig))}`;
}

async function appleCall(env: Env, path: string, fields: Record<string, string>): Promise<Response | null> {
  try {
    const secret = await clientSecret(env);
    if (!secret) return null;
    const res = await fetch(APPLE + path, {
      method: "POST",
      body: new URLSearchParams({ client_id: env.APPLE_CLIENT_ID!, client_secret: secret, ...fields }),
      signal: AbortSignal.timeout(5000),
    });
    if (!res.ok) console.warn("apple refused", { path, status: res.status });
    return res.ok ? res : null;
  } catch (error) {
    console.warn("apple couldn't be asked", { path, error: String(error) });
    return null;
  }
}

/** The refresh token behind a fresh authorization code. */
export async function appleToken(env: Env, code: string): Promise<string | null> {
  const res = await appleCall(env, "/auth/token", { grant_type: "authorization_code", code });
  const answer = (await res?.json().catch(() => null)) as { refresh_token?: unknown } | null | undefined;
  return typeof answer?.refresh_token === "string" && answer.refresh_token ? answer.refresh_token : null;
}

export async function appleRevoke(env: Env, token: string): Promise<boolean> {
  return (await appleCall(env, "/auth/revoke", { token, token_type_hint: "refresh_token" })) !== null;
}
