// Invites and memberships. The Mac (Sig(host)) posts an invite it made, an account accepts it, and the cloud
// records "account X is a member of computer Y". The host decides what that means; the cloud can only remove access.

import type { Env } from "../index";
import { COMPUTER_ID, randomId, sha256, utf8 } from "../auth";
import { ApiError, audit, body, host, notify, optStr, revokeMembership, str, user, type Ctx } from "./common";
import type { Responses } from "../contract.gen";
import { contactBetween, restorable, endContact, pauseContact, resumeContact, undoContact, type ContactOutcome } from "./contacts";

/** The host makes 7-day invites (an /i/ link); a longer ask is a bug or a hostile host, not clock skew. */
const MAX_INVITE_TTL_MS = 7 * 86_400_000;
/** An invite bound to one account (a share to a contact) lives as long as the share can wait for its person to open it. */
const MAX_BOUND_INVITE_TTL_MS = 30 * 86_400_000;
const HEX64 = /^[0-9a-f]{64}$/;
const INVITE_ID = /^[A-Za-z0-9_-]{1,64}$/;

interface InviteRow {
  invite_id: string;
  computer_id: string;
  token_hash: string;
  expires_at: number;
  accepted_by: string | null;
  revoked_at: number | null;
  preview_nonce: string | null;
  preview_ct: string | null;
  addr_hash: string | null;
  for_user: string | null;
  made_base: number | null;
}

interface MembershipRow {
  membership_id: string;
  computer_id: string;
  user_id: string;
  revoked_at: number | null;
}

/** A sealed preview's ciphertext (with its tag) may be this long decoded; the contract's InviteSealed says so. */
const MAX_PREVIEW_BYTES = 4096;
const B64 = /^[A-Za-z0-9+/]*={0,2}$/;

/** Decoded length of a padded standard base64 string, or null when it isn't one. */
function b64Len(v: unknown): number | null {
  if (typeof v !== "string" || v.length % 4 !== 0 || !B64.test(v)) return null;
  return (v.length / 4) * 3 - (v.endsWith("==") ? 2 : v.endsWith("=") ? 1 : 0);
}

/** The optional sealed preview of a create: both parts base64, a 12-byte nonce, a ciphertext of 16..4096 bytes. */
function sealedOf(b: Record<string, unknown>): { nonce: string; ct: string } | null {
  if (b.preview === undefined || b.preview === null) return null;
  const p = b.preview as Record<string, unknown>;
  if (typeof p !== "object" || Array.isArray(p)) throw new ApiError("badRequest", "Invalid preview");
  const ctLen = b64Len(p.ct);
  if (ctLen !== null && ctLen > MAX_PREVIEW_BYTES) throw new ApiError("tooLarge", "The preview is limited to 4 KB");
  if (b64Len(p.nonce) !== 12 || ctLen === null || ctLen < 16) throw new ApiError("badRequest", "Invalid preview");
  return { nonce: p.nonce as string, ct: p.ct as string };
}

const hex = (bytes: Uint8Array) => Array.from(bytes, (x) => x.toString(16).padStart(2, "0")).join("");

export async function hostCreateInvite(c: Ctx): Promise<Responses["hostCreateInvite"]> {
  const comp = await host(c);
  const b = body(c);
  const inviteId = str(b, "inviteId", 64);
  const tokenHash = str(b, "tokenHash", 64);
  const expiresAt = b.expiresAt;
  if (!INVITE_ID.test(inviteId)) throw new ApiError("badRequest", "Invalid inviteId");
  if (!HEX64.test(tokenHash)) throw new ApiError("badRequest", "Invalid tokenHash");
  // A bound invite names the account and the pair's fresh start it was made for; one without the other could not be checked.
  const forUser = b.forUser ?? null;
  const madeBase = b.madeBase ?? null;
  if (forUser !== null && (typeof forUser !== "string" || !forUser || forUser.length > 64)) throw new ApiError("badRequest", "Invalid forUser");
  if (madeBase !== null && (!Number.isSafeInteger(madeBase) || (madeBase as number) < 1)) throw new ApiError("badRequest", "Invalid madeBase");
  if ((forUser === null) !== (madeBase === null)) throw new ApiError("badRequest", "forUser and madeBase go together");
  const cap = forUser === null ? MAX_INVITE_TTL_MS : MAX_BOUND_INVITE_TTL_MS;
  if (!Number.isSafeInteger(expiresAt) || (expiresAt as number) <= c.now || (expiresAt as number) > c.now + cap) {
    throw new ApiError("badRequest", "Invalid expiresAt");
  }
  const sealed = sealedOf(b);
  // An old host may still send the hash of an address; it is checked and dropped (nothing reads addr_hash any more).
  const addrHash = b.addrHash ?? null;
  if (addrHash !== null && (typeof addrHash !== "string" || !HEX64.test(addrHash))) throw new ApiError("badRequest", "Invalid addrHash");
  // Invitees join an account's computer; an unclaimed one has no account to invite them into.
  if (!comp.owner_user_id) throw new ApiError("forbidden", "Sign in on the computer to invite people");
  const inserted = await c.env.DB.prepare(
    "INSERT OR IGNORE INTO invites(invite_id, computer_id, token_hash, expires_at, created_at, preview_nonce, preview_ct, addr_hash, for_user, made_base) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
  )
    .bind(inviteId, comp.id, tokenHash, expiresAt, c.now, sealed?.nonce ?? null, sealed?.ct ?? null, null, forUser, madeBase)
    .run();
  if (inserted.meta.changes === 0) {
    // Re-posting the same invite is a no-op, its preview too (the first write wins); the same id with another hash or computer is a clash.
    const row = await c.env.DB.prepare("SELECT * FROM invites WHERE invite_id = ?").bind(inviteId).first<InviteRow>();
    if (!row || row.computer_id !== comp.id || row.token_hash !== tokenHash) throw new ApiError("conflict", "inviteId is taken");
    return { ok: true };
  }
  await audit(c.env, `computer:${comp.id}`, "invite.create", inviteId, "ok", c.now).run();
  return { ok: true };
}

/**
 * The state an invite is in at `now`, with its sealed preview: the one rule the preview route and the /i/ page (which
 * shows the invite's iPhone link only while it is live) both read. Null when no such invite belongs to that computer.
 */
export async function inviteStateOf(env: Env, computerId: string, inviteId: string, now: number): Promise<Responses["invitePreview"] | null> {
  const row = await env.DB.prepare(
    "SELECT expires_at, accepted_by, revoked_at, preview_nonce, preview_ct FROM invites WHERE invite_id = ? AND computer_id = ?",
  )
    .bind(inviteId, computerId)
    .first<InviteRow>();
  if (!row) return null;
  const state = row.accepted_by ? "used" : row.revoked_at ? "cancelled" : row.expires_at <= now ? "expired" : "live";
  const preview = row.preview_nonce && row.preview_ct ? { nonce: row.preview_nonce, ct: row.preview_ct } : null;
  return { state, preview };
}

/**
 * `GET /v1/invites/:computerId/:inviteId/preview`: what the /i/ page and the app show before sign-in. Unauthenticated, so
 * it answers the state and the sealed preview and nothing else (no person, hash or email); only the token's holder can
 * open the preview. Limited per IP like the other public routes (HOOK_LIMITER's budget, its own key).
 */
export async function invitePreview(c: Ctx, [computerId, inviteId]: string[]): Promise<Responses["invitePreview"]> {
  if (c.env.HOOK_LIMITER) {
    const ip = c.req.headers.get("CF-Connecting-IP") ?? "unknown";
    if (!(await c.env.HOOK_LIMITER.limit({ key: `invite-preview|${ip}` })).success) throw new ApiError("rateLimited");
  }
  if (!COMPUTER_ID.test(computerId!) || !INVITE_ID.test(inviteId!)) throw new ApiError("notFound");
  const found = await inviteStateOf(c.env, computerId!, inviteId!, c.now);
  if (!found) throw new ApiError("notFound");
  return found;
}

export async function hostRevokeInvite(c: Ctx, [inviteId]: string[]): Promise<Responses["hostRevokeInvite"]> {
  const comp = await host(c);
  const row = await c.env.DB.prepare("SELECT * FROM invites WHERE invite_id = ? AND computer_id = ?")
    .bind(inviteId, comp.id)
    .first<InviteRow>();
  if (!row) throw new ApiError("notFound");
  if (row.accepted_by) throw new ApiError("conflict", "The invite was accepted; revoke the membership instead");
  if (row.revoked_at) return { ok: true };
  await c.env.DB.batch([
    c.env.DB.prepare("UPDATE invites SET revoked_at = ? WHERE invite_id = ? AND accepted_by IS NULL AND revoked_at IS NULL").bind(
      c.now,
      inviteId,
    ),
    audit(c.env, `computer:${comp.id}`, "invite.revoke", inviteId!, "ok", c.now),
  ]);
  return { ok: true };
}

export async function hostRevokeMembership(c: Ctx, [membershipId]: string[]): Promise<Responses["hostRevokeMembership"]> {
  const comp = await host(c);
  const m = await c.env.DB.prepare("SELECT * FROM memberships WHERE membership_id = ? AND computer_id = ?")
    .bind(membershipId, comp.id)
    .first<MembershipRow>();
  if (!m) throw new ApiError("notFound");
  if (m.revoked_at) return { ok: true };
  await revokeMembership(c.env, comp.id, m.user_id, `computer:${comp.id}`, membershipId!, c.now);
  return { ok: true };
}

/** Every computer the account `ownerUserId` owns, for a change that holds on all of them. */
async function ownerComputers(c: Ctx, ownerUserId: string): Promise<string[]> {
  const rows = await c.env.DB.prepare("SELECT id FROM computers WHERE owner_user_id = ?").bind(ownerUserId).all<{ id: string }>();
  return rows.results.map((r) => r.id);
}

/** The account a host names in a person revoke or undo: one that exists and isn't the computer's owner. */
async function revokeTarget(c: Ctx): Promise<{ owner: string; userId: string; computerId: string; epoch: number | null; pgen: number | null; mode: "pause" | "remove" | null }> {
  const comp = await host(c);
  const b = body(c);
  const userId = str(b, "userId", 64);
  // The contact epoch and pause generation the Mac last pulled; a host from before contacts sends neither.
  if (b.epoch !== undefined && b.epoch !== null && (!Number.isSafeInteger(b.epoch) || (b.epoch as number) < 1)) {
    throw new ApiError("badRequest", "Invalid epoch");
  }
  if (b.pgen !== undefined && b.pgen !== null && (!Number.isSafeInteger(b.pgen) || (b.pgen as number) < 0)) {
    throw new ApiError("badRequest", "Invalid pgen");
  }
  // A request that says what it does must carry the generation it saw (§2.4): a remove its epoch, a pause its pgen. An
  // unknown word is a pause, the least change (W3). Only a request with no mode (a host from before 4a) may omit them.
  const mode = b.mode === undefined || b.mode === null ? null : b.mode === "remove" ? "remove" : "pause";
  if (mode === "remove" && (b.epoch === undefined || b.epoch === null)) throw new ApiError("badRequest", "A remove names the contact epoch");
  if (mode === "pause" && (b.pgen === undefined || b.pgen === null)) throw new ApiError("badRequest", "A pause names the pause generation");
  if (!comp.owner_user_id) throw new ApiError("forbidden", "Sign in on the computer to revoke people");
  if (userId === comp.owner_user_id) throw new ApiError("badRequest", "The owner can't be revoked");
  const known = await c.env.DB.prepare("SELECT 1 FROM accounts WHERE user_id = ?").bind(userId).first();
  if (!known) throw new ApiError("notFound", "No such account");
  return { owner: comp.owner_user_id, userId, computerId: comp.id, epoch: (b.epoch as number | undefined | null) ?? null,
    pgen: (b.pgen as number | undefined | null) ?? null,
    mode,
  };
}

const personRevoked = (o: ContactOutcome | null): Responses["hostRevokePerson"] =>
  o
    ? { ok: !["staleEpoch", "stalePause", "removed"].includes(o.status), status: o.status, epoch: o.epoch, live: o.live, pgen: o.pgen }
    : { ok: true, status: null, epoch: null, live: null, pgen: null };

/**
 * The owner revoked a person (R6, R7): the account loses its memberships on every computer the owner has (the relay
 * blocks its devices there), may not join one again until undone, and every one of those Macs is told to pull, where
 * `GET /v1/host/state` lists it under `revoked` and the Mac sets the person's revoked state in its own kith-auth.
 * Revoking again is a no-op that still tells the Macs.
 *
 * When the owner has a contact with this account (whoever added whom: a connection is mutual), the revoke is a pause by default: one batch
 * does the revocation row and every cut and the contact stays live, so a host from before contacts can never end a chat.
 * Only `mode: "remove"` ends it, naming the epoch the host saw (§2.4, §2.6). A stale epoch or pause generation changes
 * nothing and says so.
 */
export async function hostRevokePerson(c: Ctx): Promise<Responses["hostRevokePerson"]> {
  const { owner, userId, computerId, epoch, pgen, mode } = await revokeTarget(c);
  const contact = await contactBetween(c.env, owner, userId);
  // A remove ends the pair's contact whichever side made it (the owner's own end: the other side's Mac is told too).
  if (contact && mode === "remove") return personRevoked(await endContact(c, contact, epoch!, `computer:${computerId}`, owner));
  // A connection is mutual: a pause on either side of a contact is that owner's own (their row, cutting only their
  // computers), whoever added whom. A host from before codes sends no mode: it never ends one.
  // No mode (a host from before 4a) is a pause that ignores the generation; it can never end a contact.
  if (contact) return personRevoked(await pauseContact(c, contact, mode === null ? null : pgen, `computer:${computerId}`, owner));
  // The row first: an accept that races this either lands before (and its membership is cut below) or sees the row.
  await c.env.DB.batch([
    c.env.DB.prepare("INSERT OR IGNORE INTO revocations(owner_user_id, user_id, revoked_at) VALUES (?, ?, ?)").bind(owner, userId, c.now),
    audit(c.env, `owner:${owner}`, "person.revoke", userId, "ok", c.now),
  ]);
  for (const computerId of await ownerComputers(c, owner)) {
    const active = await c.env.DB.prepare("SELECT 1 FROM memberships WHERE computer_id = ? AND user_id = ? AND revoked_at IS NULL")
      .bind(computerId, userId)
      .first();
    if (active) await revokeMembership(c.env, computerId, userId, `owner:${owner}`, userId, c.now);
    else await notify(c.env, computerId);
  }
  return personRevoked(null);
}

/** Undo of a person revoke: the row goes and every Mac of the owner is told; each clears the state in kith-auth. */
export async function hostUnrevokePerson(c: Ctx): Promise<Responses["hostUnrevokePerson"]> {
  const { owner, userId, computerId, epoch, pgen, mode } = await revokeTarget(c);
  const contact = await contactBetween(c.env, owner, userId);
  const actor = `computer:${computerId}`;
  // An ended contact comes back only for the account that ended it: the other side's Mac may not undo it, and its
  // revocation rows (both directions, C-R) are never deleted by the raw path below.
  if (contact && !contact.live && contact.ender_user_id !== null && contact.ender_user_id !== owner) throw new ApiError("forbidden", "Only the person who removed this contact can bring it back");
  if (contact && mode === "remove") return personRevoked(await undoContact(c, contact, epoch!, actor, owner));
  if (contact) {
    // What is being undone is said by the request, never guessed from the contact's state or from which fields are there:
    // a second copy of an undo that finds the contact live must not run as a resume (§2.4).
    if (mode === "pause") return personRevoked(await resumeContact(c, contact, pgen!, actor, owner));
    // A host from before 4a: the epoch ended now, or when live an ungated resume. It reads only the HTTP status, so a
    // refusal is an error, never a 200 with ok:false (it would run its local undo anyway).
    const out = contact.live ? await resumeContact(c, contact, null, actor, owner) : await undoContact(c, contact, contact.epoch, actor, owner);
    if (out.status === "staleEpoch" || out.status === "stalePause" || out.status === "removed") throw new ApiError(out.status);
    return personRevoked(out);
  }
  const revoked = await c.env.DB.prepare("SELECT revoked_at FROM revocations WHERE owner_user_id = ? AND user_id = ?")
    .bind(owner, userId)
    .first<{ revoked_at: number }>();
  // A cut from before the contact's current start began stays cut; only the row goes (P8).
  const stamp = restorable(contact, revoked?.revoked_at);
  await c.env.DB.batch([
    // The memberships this revoke cut (stamped with its own time) are active again, so the Macs that kept them for the undo
    // find them listed. A membership ended before, by the owner on its own, or by its person leaving, keeps its end.
    ...(revoked && stamp
      ? [
          c.env.DB.prepare(
            `UPDATE memberships SET revoked_at = NULL WHERE user_id = ? AND revoked_at = ? AND left_at IS NULL
             AND computer_id IN (SELECT id FROM computers WHERE owner_user_id = ?)`,
          ).bind(userId, stamp, owner),
          // Their devices' grants the same revoke cut are granted again, under new ids: the relay lifts its block on a
          // device only when the ACL lists it under another grant than the revoked one (§7.3).
          c.env.DB.prepare(
            `INSERT INTO grants(id, computer_id, device_id, scopes, status, created_at)
             SELECT 'grt_' || lower(hex(randomblob(16))), g.computer_id, g.device_id, g.scopes, 'active', ?1
             FROM grants g JOIN devices d ON d.id = g.device_id
             WHERE g.status = 'revoked' AND g.revoked_reason = 'membershipRevoked' AND g.revoked_at = ?2
               AND d.owner_user_id = ?3 AND d.revoked_at IS NULL
               AND g.computer_id IN (SELECT id FROM computers WHERE owner_user_id = ?4)
               AND NOT EXISTS(SELECT 1 FROM grants a WHERE a.computer_id = g.computer_id AND a.device_id = g.device_id AND a.status = 'active')
             GROUP BY g.computer_id, g.device_id`,
          ).bind(c.now, stamp, userId, owner),
        ]
      : []),
    c.env.DB.prepare("DELETE FROM revocations WHERE owner_user_id = ? AND user_id = ?").bind(owner, userId),
    audit(c.env, `owner:${owner}`, "person.unrevoke", userId, "ok", c.now),
  ]);
  for (const computerId of await ownerComputers(c, owner)) await notify(c.env, computerId);
  return personRevoked(null);
}

/** The accounts the owner of `computerId` revoked, for its host state. */
export async function revokedOf(c: Ctx, ownerUserId: string | null): Promise<string[]> {
  if (!ownerUserId) return [];
  const rows = await c.env.DB.prepare("SELECT user_id FROM revocations WHERE owner_user_id = ? ORDER BY user_id")
    .bind(ownerUserId)
    .all<{ user_id: string }>();
  return rows.results.map((r) => r.user_id);
}

/**
 * The account joins the computer whose Mac made this invite. Single use; the same account may repeat it. The proof is
 * the link's token.
 */
export async function acceptInvite(c: Ctx, [inviteId]: string[]): Promise<Responses["acceptInvite"]> {
  // A member who joins nameless shows as nobody to the group, so this one request waits for Clerk. Before the checks
  // below, so they see the state after the wait; with Clerk down the accept goes on without a name.
  const u = await user(c, { waitForName: true });
  const b = body(c);
  const token = optStr(b, "token", 200);
  if (token === null) throw new ApiError("badRequest", "Give the invite token");
  const inv = await c.env.DB.prepare("SELECT * FROM invites WHERE invite_id = ?").bind(inviteId).first<InviteRow>();
  if (!inv) throw new ApiError("notFound", "This invite doesn't exist");
  if (hex(await sha256(utf8(token))) !== inv.token_hash) throw new ApiError("forbidden", "This invite link isn't valid");
  const comp = await c.env.DB.prepare("SELECT owner_user_id FROM computers WHERE id = ?")
    .bind(inv.computer_id)
    .first<{ owner_user_id: string | null }>();
  if (!comp?.owner_user_id) throw new ApiError("inviteRevoked", "This invite is no longer valid");
  if (comp.owner_user_id === u.userId) throw new ApiError("forbidden", "This is your own computer");
  // A bound invite is for one account (a forwarded card or a stolen token seats nobody else), in one fresh start of the pair.
  if (inv.for_user && inv.for_user !== u.userId) throw new ApiError("inviteBound", "This invite was made for someone else");
  const pair = await contactBetween(c.env, comp.owner_user_id, u.userId);
  // Any invite is refused while the pair's contact is ended, whoever ended it: removal sticks (undo, or a fresh add by the ender).
  if (pair && !pair.live) throw new ApiError("contactEnded", "This contact was removed");
  if (inv.for_user && (!pair || pair.base !== inv.made_base)) throw new ApiError("inviteStale", "This invite is out of date, ask for a new one");
  const revoked = await c.env.DB.prepare("SELECT 1 FROM revocations WHERE owner_user_id = ? AND user_id = ?")
    .bind(comp.owner_user_id, u.userId)
    .first();
  // The owner removed this account's access: no invite of theirs brings it back until they undo it.
  if (revoked) throw new ApiError("inviteRevoked", "Your access to this computer was removed");

  const mine = () =>
    c.env.DB.prepare("SELECT membership_id, revoked_at FROM memberships WHERE invite_id = ? AND user_id = ?")
      .bind(inviteId, u.userId)
      .first<{ membership_id: string; revoked_at: number | null }>();

  if (inv.accepted_by === u.userId) {
    const m = await mine();
    // Access ended after joining: a used invite doesn't bring it back, the owner invites again.
    if (!m || m.revoked_at) throw new ApiError("inviteRevoked", "Your access to this computer was removed");
    return { computerId: inv.computer_id, membershipId: m.membership_id };
  }
  if (inv.revoked_at) throw new ApiError("inviteRevoked", "This invite was cancelled");
  if (inv.accepted_by) throw new ApiError("conflict", "This invite was already used");
  if (inv.expires_at <= c.now) throw new ApiError("inviteExpired", "This invite has expired");
  const already = await c.env.DB.prepare("SELECT 1 FROM memberships WHERE computer_id = ? AND user_id = ? AND revoked_at IS NULL")
    .bind(inv.computer_id, u.userId)
    .first();
  if (already) throw new ApiError("conflict", "You're already a member of this computer");

  const membershipId = randomId("mem_");
  // One winner when two accounts race: only the UPDATE that still sees accepted_by NULL goes on to insert.
  const [won] = await c.env.DB.batch([
    c.env.DB.prepare(
      `UPDATE invites SET accepted_by = ?1, accepted_at = ?2
       WHERE invite_id = ?3 AND accepted_by IS NULL AND revoked_at IS NULL AND expires_at > ?2
         AND NOT EXISTS(SELECT 1 FROM revocations r JOIN computers c ON c.owner_user_id = r.owner_user_id
                        WHERE c.id = invites.computer_id AND r.user_id = ?1)
         AND NOT EXISTS(SELECT 1 FROM contacts k JOIN computers c ON c.id = invites.computer_id
                        WHERE k.user_lo = min(c.owner_user_id, ?1) AND k.user_hi = max(c.owner_user_id, ?1) AND k.live = 0)
         AND (for_user IS NULL OR (for_user = ?1 AND EXISTS(SELECT 1 FROM contacts k JOIN computers c ON c.id = invites.computer_id
                        WHERE k.user_lo = min(c.owner_user_id, ?1) AND k.user_hi = max(c.owner_user_id, ?1) AND k.live = 1 AND k.base = invites.made_base)))`,
    ).bind(u.userId, c.now, inviteId),
    c.env.DB.prepare(
      `INSERT INTO memberships(membership_id, computer_id, user_id, invite_id, created_at)
       SELECT ?1, computer_id, ?2, invite_id, ?3 FROM invites WHERE invite_id = ?4 AND accepted_by = ?2 AND accepted_at = ?3
       ON CONFLICT DO NOTHING`,
    ).bind(membershipId, u.userId, c.now, inviteId),
    // The pair's contact (person chats): made on the first accept, left as it is on any later one. An ended one can't
    // reach here: its revocation row stops the accept above (invariant C-R).
    c.env.DB.prepare(
      `INSERT INTO contacts(contact_id, user_lo, user_hi, inviter_user_id, epoch, base, live, made_via, created_at, updated_at)
       SELECT ?1, min(c.owner_user_id, i.accepted_by), max(c.owner_user_id, i.accepted_by), c.owner_user_id, 1, 1, 1, 'invite', ?2, ?2
       FROM invites i JOIN computers c ON c.id = i.computer_id
       WHERE i.invite_id = ?3 AND i.accepted_by = ?4 AND i.accepted_at = ?2 AND c.owner_user_id IS NOT NULL
       ON CONFLICT(user_lo, user_hi) DO NOTHING`,
    ).bind(randomId("ct_"), c.now, inviteId, u.userId),
  ]);
  if (won!.meta.changes === 0) {
    const latest = await c.env.DB.prepare("SELECT * FROM invites WHERE invite_id = ?").bind(inviteId).first<InviteRow>();
    if (latest?.revoked_at) throw new ApiError("inviteRevoked", "This invite was cancelled");
    // The pair moved since the checks above: ended, or (for a bound invite) a fresh start.
    const now = await contactBetween(c.env, comp.owner_user_id, u.userId);
    if (now && !now.live) throw new ApiError("contactEnded", "This contact was removed");
    if (latest?.for_user && (!now || now.base !== latest.made_base)) throw new ApiError("inviteStale", "This invite is out of date, ask for a new one");
    const cut = await c.env.DB.prepare("SELECT 1 FROM revocations WHERE owner_user_id = ? AND user_id = ?")
      .bind(comp.owner_user_id, u.userId)
      .first();
    if (cut) throw new ApiError("inviteRevoked", "Your access to this computer was removed");
    if (latest?.accepted_by === u.userId) {
      // Our own double click landed first.
      const m = await mine();
      if (m && !m.revoked_at) return { computerId: inv.computer_id, membershipId: m.membership_id };
    }
    if (latest?.accepted_by) throw new ApiError("conflict", "This invite was already used");
    throw new ApiError("inviteExpired", "This invite has expired");
  }
  const saved = await mine();
  await audit(c.env, u.userId, "invite.accept", inviteId!, "ok", c.now).run();
  await notify(c.env, inv.computer_id);
  return { computerId: inv.computer_id, membershipId: saved?.membership_id ?? membershipId };
}

/**
 * A member leaves one computer's owner (the person's own end of their membership, never anyone else's): one batch
 * opened by a token on the membership row, every later statement guarded on it, so two leaves racing, or a copy that
 * lost to an owner's end, write nothing twice. The membership is marked `left_at` and its grants relabelled `left`, so
 * no owner undo or resume (which restore by `revoked_at` stamp and reason `membershipRevoked`) can bring it back. Only
 * narrows: auth is the account alone, like revokeGrant. The contact, its base and epoch, the revocations and the person
 * chat are not touched. The Mac learns of it from host state's `left`, forgets the person, then acks.
 */
export async function leaveComputer(c: Ctx, [computerId]: string[]): Promise<Responses["leaveComputer"]> {
  const u = await user(c);
  const membershipId = str(body(c), "membershipId", 64);
  // Only the caller's own membership of this very computer, and never the owner's: anything else is not found.
  const m = await c.env.DB.prepare(
    `SELECT m.left_at FROM memberships m JOIN computers k ON k.id = m.computer_id
     WHERE m.membership_id = ? AND m.computer_id = ? AND m.user_id = ? AND k.owner_user_id IS NOT ?3`,
  )
    .bind(membershipId, computerId, u.userId)
    .first<{ left_at: number | null }>();
  if (!m) throw new ApiError("notFound");
  if (m.left_at !== null) return { ok: true };
  // The caller's devices that hold an active grant here, for the relay to block once the batch is in.
  const held = await c.env.DB.prepare(
    `SELECT g.id, d.sign_pub FROM grants g JOIN devices d ON d.id = g.device_id
     WHERE g.computer_id = ? AND g.status = 'active' AND d.owner_user_id = ?`,
  )
    .bind(computerId, u.userId)
    .all<{ id: string; sign_pub: string }>();
  const op = randomId("op_");
  const P = [membershipId, computerId, u.userId, c.now, op];
  const run = (sql: string) => c.env.DB.prepare(sql).bind(...P);
  const guard = "EXISTS (SELECT 1 FROM memberships WHERE membership_id = ?1 AND left_op = ?5)";
  // A late copy naming an older membership of a person who was re-shared since must not end the new one: the rest only
  // runs when the caller holds no newer membership here they have not left. Cut or not: a pause cuts the newer one too,
  // and the owner's resume must find its grants still labelled `membershipRevoked`. An older one an owner cut is no
  // reason to stop: leaving the newest is the person's own end.
  const alone = `NOT EXISTS (SELECT 1 FROM memberships o WHERE o.computer_id = ?2 AND o.user_id = ?3 AND o.left_at IS NULL
    AND o.membership_id != ?1 AND (o.created_at, o.rowid) > (SELECT created_at, rowid FROM memberships WHERE membership_id = ?1))`;
  const mine = "(SELECT id FROM devices WHERE owner_user_id = ?3)";
  const [left] = await c.env.DB.batch([
    run(
      `UPDATE memberships SET left_at = ?4, revoked_at = COALESCE(revoked_at, ?4), left_op = ?5
       WHERE membership_id = ?1 AND computer_id = ?2 AND user_id = ?3 AND left_at IS NULL`,
    ),
    // Active, or cut earlier by an owner's end or pause: either way it ends as `left`, which no undo matches.
    run(
      `UPDATE grants SET status = 'revoked', revoked_reason = 'left', revoked_at = COALESCE(revoked_at, ?4)
       WHERE computer_id = ?2 AND device_id IN ${mine} AND (status = 'active' OR (status = 'revoked' AND revoked_reason = 'membershipRevoked'))
         AND ${alone} AND ${guard}`,
    ),
    run(
      `UPDATE access_requests SET status = 'cancelled', decided_at = ?4
       WHERE computer_id = ?2 AND user_id = ?3 AND status = 'pending' AND ${alone} AND ${guard}`,
    ),
    run(
      `UPDATE invites SET revoked_at = ?4
       WHERE computer_id = ?2 AND for_user = ?3 AND accepted_by IS NULL AND revoked_at IS NULL AND ${alone} AND ${guard}`,
    ),
    // A leave that named an older membership while a newer one exists (live or paused) was only marking the old row for
    // the restore guards: nothing for the Mac to forget (that person is still a member), so it is acked at once.
    run(`UPDATE memberships SET left_acked_at = ?4 WHERE membership_id = ?1 AND NOT ${alone} AND ${guard}`),
    run(`INSERT INTO audit_events(actor, action, target, result, created_at) SELECT ?3, 'membership.leave', ?1, 'ok', ?4 WHERE ${guard}`),
  ]);
  // Lost to another leave: it did the same work, so this one is answered as done.
  if (left!.meta.changes === 0) {
    const now = await c.env.DB.prepare("SELECT left_at FROM memberships WHERE membership_id = ?").bind(membershipId).first<{ left_at: number | null }>();
    if (now?.left_at == null) throw new ApiError("conflict");
    return { ok: true };
  }
  // Block only the grants this batch ended: in the late-copy case the live membership's devices keep theirs.
  const ended = await c.env.DB.prepare(
    `SELECT id FROM grants WHERE computer_id = ? AND revoked_reason = 'left' AND revoked_at = ? AND id IN (${held.results.map(() => "?").join(",") || "NULL"})`,
  )
    .bind(computerId, c.now, ...held.results.map((g) => g.id))
    .all<{ id: string }>();
  const gone = new Set(ended.results.map((g) => g.id));
  await notify(c.env, computerId!, held.results.filter((g) => gone.has(g.id)).map((g) => ({ dk: g.sign_pub, grantId: g.id })));
  return { ok: true };
}
