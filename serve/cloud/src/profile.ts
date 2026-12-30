// Keeps accounts.name / accounts.email (and, through photo.ts, the account's photo) filled from Clerk's Backend API,
// since Clerk's default session token has neither. Server-side only, capped per request. An account is read when it has never been, when its last answer is a day
// old (a minute for a nameless account's own requests, common.ts), or when a user.updated webhook says it changed.
// Clerk's newest non-empty name replaces the stored one (a blank one never erases it); an email is only ever filled in.
// accounts.profile_checked_at: NULL never answered (only then may a token's name replace the stored one, common.ts),
// 0 due again, NO_USER Clerk has no such user (not asked again unless a webhook names it).
// Each read also settles the photo (photo.ts), after the name and email are stored, so no caller has to wait for it.
// Nothing here logs a name or an email, and nothing here throws: no secret key or a Clerk error changes nothing.

import type { Env } from "./index";
import { syncPhoto } from "./photo";

/** Clerk dev allows 100 Backend API requests per 10 s and web devices share that budget: keep each list small. */
export const PROFILE_FETCH_CAP = 5;
export const PROFILE_TTL_MS = 86_400_000;
/** A nameless person may have just set their name in the app: their own requests ask again this soon. */
export const PROFILE_NAMELESS_TTL_MS = 60_000;
/**
 * How long a read in flight keeps others off the account, well over the fetch's timeout. A failed read leaves its claim,
 * so Clerk is not asked about one account more than once a minute while it fails.
 */
const CLAIM_MS = 60_000;
const NO_USER = Number.MAX_SAFE_INTEGER;
const NAME_MAX = 100;

export const profileDue = (checkedAt: number | null, now: number, maxAge = PROFILE_TTL_MS): boolean =>
  checkedAt === null || checkedAt <= now - maxAge;

/**
 * A name as others may see it: one line, trimmed, at most 100 characters, no control or text-direction characters.
 * Null when nothing visible is left, or when it holds an "@": an email address is never used as a name.
 */
export function cleanName(v: unknown): string | null {
  if (typeof v !== "string") return null;
  const line = v.replace(/\s+/g, " ").replace(/[\p{Cc}\p{Cs}\p{Bidi_Control}]/gu, "").trim();
  if (/[@\uFE6B\uFF20]/.test(line)) return null;
  const cut = Array.from(line).slice(0, NAME_MAX).join("").trim();
  return /[^\s\p{Default_Ignorable_Code_Point}]/u.test(cut) ? cut : null;
}

export interface Profile {
  name: string | null;
  email: string | null;
}

interface ClerkUserBody {
  first_name?: unknown;
  last_name?: unknown;
  username?: unknown;
  has_image?: unknown;
  image_url?: unknown;
  primary_email_address_id?: unknown;
  email_addresses?: unknown;
}

const text = (v: unknown, max: number): string | null => (typeof v === "string" && v.trim() && v.trim().length <= max ? v.trim() : null);

/** What a read finds. `photo` is Clerk's image_url, null when the person has none. */
interface Found extends Profile {
  photo: string | null;
}

function profileOf(b: ClerkUserBody): Found {
  const full = [b.first_name, b.last_name].filter((p) => typeof p === "string").join(" ");
  const emails = Array.isArray(b.email_addresses) ? (b.email_addresses as { id?: unknown; email_address?: unknown }[]) : [];
  const primary = emails.find((e) => e && e.id === b.primary_email_address_id);
  // Without has_image the picture at image_url is one Clerk drew. An address we can't use is photo.ts's to refuse.
  const photo = b.has_image === true ? String(b.image_url ?? "") : null;
  return { name: cleanName(full) ?? cleanName(b.username), email: text(primary?.email_address, 320), photo };
}

/** A profile, "none" (Clerk has no such user: final), or null (couldn't ask: try again another time). */
async function fetchProfile(env: Env, userId: string): Promise<Found | "none" | null> {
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
 * Asks Clerk for up to PROFILE_FETCH_CAP of these accounts (active and due, with no read in flight) and stores what it
 * says. Returns what each answered account now has. Due means the last answer is `maxAge` old. `now: true` asks even when
 * the account isn't due or another read is in flight: for a caller that waits for the answer. Such a caller passes
 * `later` to finish the photos after its answer; without it they are done before this returns.
 */
export async function fillProfiles(
  env: Env,
  now: number,
  userIds: string[],
  opts: { now?: boolean; maxAge?: number; later?: (photos: Promise<unknown>) => void } = {},
): Promise<Map<string, Profile>> {
  const out = new Map<string, Profile>();
  if (!env.CLERK_SECRET_KEY) return out;
  const photos: Promise<void>[] = [];
  try {
    let asked = 0;
    for (const id of new Set(userIds)) {
      if (asked >= PROFILE_FETCH_CAP) break;
      // Claimed in one statement, so two requests at once don't both ask.
      const claim = await env.DB.prepare(
        `UPDATE accounts SET profile_claimed_at = ?2 WHERE user_id = ?1 AND status = 'active'
           AND (?3 OR ((profile_checked_at IS NULL OR profile_checked_at <= ?4) AND (profile_claimed_at IS NULL OR profile_claimed_at <= ?5)))
         RETURNING profile_gen AS gen`,
      )
        .bind(id, now, opts.now ? 1 : 0, now - (opts.maxAge ?? PROFILE_TTL_MS), now - CLAIM_MS)
        .first<{ gen: number }>();
      if (!claim) continue;
      asked++;
      const p = await fetchProfile(env, id);
      if (!p) continue;
      const got = p === "none" ? { name: null, email: null, photo: null } : p;
      const checkedAt = p === "none" ? NO_USER : now;
      // Not for an account deleted or changed (profile_gen) while Clerk was answering.
      const row = await env.DB.prepare(
        `UPDATE accounts SET name = COALESCE(?2, name), email = COALESCE(email, ?3), profile_checked_at = ?4, profile_claimed_at = NULL
         WHERE user_id = ?1 AND status = 'active' AND profile_gen = ?5 RETURNING name, email`,
      )
        .bind(id, got.name, got.email, checkedAt, claim.gen)
        .first<Profile>();
      if (!row) continue;
      out.set(id, row);
      photos.push(syncPhoto(env, id, got.photo, { gen: claim.gen, checkedAt }, now));
    }
  } catch {
    // A database hiccup must not fail the request that only wanted names.
  }
  if (opts.later) opts.later(Promise.all(photos));
  else await Promise.all(photos);
  return out;
}

/** Clerk says this user changed: due again, and a read already in flight may hold the old answer. */
export async function markProfileDue(env: Env, userId: string): Promise<void> {
  await env.DB.prepare(
    "UPDATE accounts SET profile_checked_at = 0, profile_claimed_at = NULL, profile_gen = profile_gen + 1 WHERE user_id = ? AND status = 'active'",
  )
    .bind(userId)
    .run();
}

/** The people a computer's host state names (its owner, its members, the owner's contacts) who are due, longest unread first. */
export async function refreshHostProfiles(env: Env, now: number, computerId: string, ownerUserId: string | null): Promise<void> {
  if (!env.CLERK_SECRET_KEY) return;
  try {
    const { results } = await env.DB.prepare(
      `SELECT user_id FROM accounts WHERE status = 'active' AND (profile_checked_at IS NULL OR profile_checked_at <= ?3)
         AND (profile_claimed_at IS NULL OR profile_claimed_at <= ?4)
         AND user_id IN (
           SELECT ?2
           UNION SELECT user_id FROM memberships WHERE computer_id = ?1 AND revoked_at IS NULL
           UNION SELECT CASE WHEN user_lo = ?2 THEN user_hi ELSE user_lo END FROM contacts WHERE live = 1 AND (user_lo = ?2 OR user_hi = ?2))
       ORDER BY profile_checked_at LIMIT ?5`,
    )
      .bind(computerId, ownerUserId, now - PROFILE_TTL_MS, now - CLAIM_MS, PROFILE_FETCH_CAP)
      .all<{ user_id: string }>();
    await fillProfiles(env, now, results.map((r) => r.user_id));
  } catch {
    // As above: names are never worth an error.
  }
}
