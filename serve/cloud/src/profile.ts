// Fills accounts.name / accounts.email from Clerk's Backend API when the session token didn't carry them (Clerk's
// default token has neither). Server-side only, at most once per account (profile_checked_at), capped per request.
// Nothing here logs a name or an email, and nothing here throws: no secret key or a Clerk error leaves the names null.

import type { Env } from "./index";

/** Clerk dev allows 100 Backend API requests per 10 s and web devices share that budget: keep each list small. */
export const PROFILE_FETCH_CAP = 5;

export interface Profile {
  name: string | null;
  email: string | null;
}

interface ClerkUserBody {
  first_name?: unknown;
  last_name?: unknown;
  username?: unknown;
  primary_email_address_id?: unknown;
  email_addresses?: unknown;
}

const text = (v: unknown, max: number): string | null => (typeof v === "string" && v.trim() && v.trim().length <= max ? v.trim() : null);

function profileOf(b: ClerkUserBody): Profile {
  const full = [text(b.first_name, 100), text(b.last_name, 100)].filter(Boolean).join(" ");
  const emails = Array.isArray(b.email_addresses) ? (b.email_addresses as { id?: unknown; email_address?: unknown }[]) : [];
  const primary = emails.find((e) => e && e.id === b.primary_email_address_id);
  return { name: text(full, 100) ?? text(b.username, 100), email: text(primary?.email_address, 320) };
}

/** A profile, "none" (Clerk has no such user: final), or null (couldn't ask: try again another time). */
async function fetchProfile(env: Env, userId: string): Promise<Profile | "none" | null> {
  if (!env.CLERK_SECRET_KEY || !/^[A-Za-z0-9_]{1,128}$/.test(userId)) return null;
  try {
    const res = await fetch(`https://api.clerk.com/v1/users/${userId}`, {
      headers: { Authorization: `Bearer ${env.CLERK_SECRET_KEY}` },
      signal: AbortSignal.timeout(5000),
    });
    if (res.status === 404) return "none";
    if (!res.ok) return null;
    return profileOf((await res.json()) as ClerkUserBody);
  } catch {
    return null;
  }
}

/**
 * The addresses Clerk itself marks verified on this account (each address's verification.status), or null when Clerk
 * couldn't be asked. Never taken from the client; the primary address alone isn't enough, any verified one counts.
 */
export async function verifiedEmails(env: Env, userId: string): Promise<string[] | null> {
  if (!env.CLERK_SECRET_KEY || !/^[A-Za-z0-9_]{1,128}$/.test(userId)) return null;
  try {
    const res = await fetch(`https://api.clerk.com/v1/users/${userId}`, {
      headers: { Authorization: `Bearer ${env.CLERK_SECRET_KEY}` },
      signal: AbortSignal.timeout(5000),
    });
    if (res.status === 404) return [];
    if (!res.ok) return null;
    const b = (await res.json()) as ClerkUserBody;
    const emails = Array.isArray(b.email_addresses) ? (b.email_addresses as { email_address?: unknown; verification?: { status?: unknown } | null }[]) : [];
    return emails.flatMap((e) => (e?.verification?.status === "verified" && text(e.email_address, 320) ? [text(e.email_address, 320)!] : []));
  } catch {
    return null;
  }
}

/**
 * Asks Clerk for up to PROFILE_FETCH_CAP of these accounts (active, never checked, name or email missing), stores what it
 * says without overwriting a non-null value, and marks them checked. Returns what each answered account now has.
 */
export async function fillProfiles(env: Env, now: number, userIds: string[]): Promise<Map<string, Profile>> {
  const out = new Map<string, Profile>();
  if (!env.CLERK_SECRET_KEY) return out;
  try {
    let asked = 0;
    for (const id of new Set(userIds)) {
      if (asked >= PROFILE_FETCH_CAP) break;
      const due = await env.DB.prepare(
        "SELECT 1 AS due FROM accounts WHERE user_id = ? AND status = 'active' AND profile_checked_at IS NULL AND (name IS NULL OR email IS NULL)",
      )
        .bind(id)
        .first();
      if (!due) continue;
      asked++;
      const p = await fetchProfile(env, id);
      if (!p) continue;
      const got = p === "none" ? { name: null, email: null } : p;
      const row = await env.DB.prepare(
        `UPDATE accounts SET name = COALESCE(name, ?2), email = COALESCE(email, ?3), profile_checked_at = ?4
         WHERE user_id = ?1 AND status = 'active' RETURNING name, email`,
      )
        .bind(id, got.name, got.email, now)
        .first<Profile>();
      if (row) out.set(id, row);
    }
  } catch {
    // A database hiccup must not fail the request that only wanted names.
  }
  return out;
}
