// Contact codes (design 2026-12-06-people-share 2.2). A code is how one account adds another as a contact: a person's
// link and QR carry it. A contact grants nothing (rule C0): nothing here makes a membership, an invite or a grant.
//
// Removal sticks: once either side ended a pair, the other side's add and lookup of it answer the same 404 as a bad
// code, so the answer is no oracle and an ended pair can't be re-lived by the one who was removed. Only the ender
// brings it back, by an add that names the ended epoch it saw (a fresh start, nothing restored).

import { b64url, randomId } from "../auth";
import { ApiError, body, device, notify, oneOf, str, user, type Ctx } from "./common";
import { contactBetween, contactViews, ownerComputerIds, prepared } from "./contacts";
import { ContactAddViaValues, type Responses } from "../contract.gen";

/** 16 random bytes, base64url. */
const CODE = /^[A-Za-z0-9_-]{22}$/;
const CODE_ATTEMPTS = 3;
export const codeLink = (code: string) => `https://kithbot.app/p/${code}`;

/** The same answer for every reason a code can't be used, so none of them can be told apart. */
const noSuchCode = () => new ApiError("notFound");

/** A code lookup or add is limited per account (HOOK_LIMITER's budget, its own key). */
async function limit(c: Ctx, what: string, userId: string): Promise<void> {
  if (c.env.HOOK_LIMITER && !(await c.env.HOOK_LIMITER.limit({ key: `${what}|${userId}` })).success) throw new ApiError("rateLimited");
}

/** The active account whose CURRENT code this is. */
async function ownerOf(c: Ctx, code: string): Promise<{ user_id: string; name: string | null } | null> {
  if (!CODE.test(code)) return null;
  return c.env.DB.prepare(
    "SELECT a.user_id, a.name FROM contact_codes cc JOIN accounts a ON a.user_id = cc.user_id WHERE cc.code = ? AND a.status = 'active'",
  )
    .bind(code)
    .first<{ user_id: string; name: string | null }>();
}

const freshCode = () => b64url(crypto.getRandomValues(new Uint8Array(16)));

export async function getMyCode(c: Ctx): Promise<Responses["getMyCode"]> {
  const u = await user(c);
  await device(c, u.userId);
  for (let i = 0; i < CODE_ATTEMPTS; i++) {
    // Made on first read; a second read (or a racing one) finds the first's.
    await c.env.DB.prepare("INSERT OR IGNORE INTO contact_codes(user_id, code, created_at) VALUES (?, ?, ?)").bind(u.userId, freshCode(), c.now).run();
    const row = await c.env.DB.prepare("SELECT code FROM contact_codes WHERE user_id = ?").bind(u.userId).first<{ code: string }>();
    // No row: the code collided with someone else's (the UNIQUE ignored the insert); draw again.
    if (row) return { code: row.code, link: codeLink(row.code) };
  }
  throw new ApiError("internal", "Couldn't make a code, try again");
}

export async function resetMyCode(c: Ctx): Promise<Responses["resetMyCode"]> {
  const u = await user(c);
  await device(c, u.userId);
  for (let i = 0; i < CODE_ATTEMPTS; i++) {
    const code = freshCode();
    // One statement: the old code matches nothing from the moment it lands, so an add racing it either sees the old one
    // (and is refused inside its own WHERE) or lands before and made a contact, which a reset leaves alone.
    try {
      await c.env.DB.prepare(
        `INSERT INTO contact_codes(user_id, code, created_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(user_id) DO UPDATE SET code = excluded.code, created_at = excluded.created_at`,
      )
        .bind(u.userId, code, c.now)
        .run();
      return { code, link: codeLink(code) };
    } catch (e) {
      // Only a collision with another account's code is worth another draw.
      if (!String(e).includes("UNIQUE")) throw e;
    }
  }
  throw new ApiError("internal", "Couldn't make a code, try again");
}

export async function lookupCode(c: Ctx, [code]: string[]): Promise<Responses["lookupCode"]> {
  const u = await user(c);
  await device(c, u.userId);
  await limit(c, "code-lookup", u.userId);
  const owner = await ownerOf(c, code!);
  if (!owner || owner.user_id === u.userId) throw noSuchCode();
  // A pair somebody else ended stays ended: its code doesn't even say whose it is. One the caller ended can be re-added.
  const pair = await contactBetween(c.env, u.userId, owner.user_id);
  if (pair && !pair.live && pair.ender_user_id !== u.userId) throw noSuchCode();
  return { userId: owner.user_id, name: owner.name };
}

export async function addContact(c: Ctx): Promise<Responses["addContact"]> {
  const u = await user(c);
  await device(c, u.userId);
  await limit(c, "contact-add", u.userId);
  const b = body(c);
  const code = str(b, "code", 64);
  const via = oneOf(b, "via", ContactAddViaValues);
  if (b.epoch !== undefined && b.epoch !== null && (!Number.isSafeInteger(b.epoch) || (b.epoch as number) < 1)) throw new ApiError("badRequest", "Invalid epoch");
  const epoch = (b.epoch as number | undefined | null) ?? null;
  const owner = await ownerOf(c, code);
  if (!owner || owner.user_id === u.userId) throw noSuchCode();

  // The inviter of a code contact is the code's owner (cc.user_id), never the caller: the inviter owns the pair (pause,
  // resume, share, the email), and the person who scanned a code was not granted that.
  // One batch, one op token. Every condition sits in the WHERE of the statement that acts: the code is its owner's
  // CURRENT one (a reset since the read above makes it match nothing), the caller isn't the owner, and the pair is
  // either none (insert) or ended by the caller at the epoch the body names (a fresh re-live). The two are exclusive:
  // the insert yields to an existing row, the update needs an ended one. Nothing here touches a membership, an invite
  // or a grant (C0); a re-live leaves what the end cut cut.
  const op = randomId("op_");
  const P = [randomId("ct_"), u.userId, via, c.now, code, epoch, op];
  const run = prepared(c, P);
  const codeIsCurrent = `EXISTS (SELECT 1 FROM contact_codes cc JOIN accounts o ON o.user_id = cc.user_id
       WHERE cc.code = ?5 AND cc.user_id != ?2 AND o.status = 'active'`;
  const [inserted, relived] = await c.env.DB.batch([
    run(
      `INSERT INTO contacts(contact_id, user_lo, user_hi, inviter_user_id, epoch, base, live, made_via, created_at, updated_at)
       SELECT ?1, min(cc.user_id, ?2), max(cc.user_id, ?2), cc.user_id, 1, 1, 1, ?3, ?4, ?4
       FROM contact_codes cc JOIN accounts o ON o.user_id = cc.user_id
       WHERE cc.code = ?5 AND cc.user_id != ?2 AND o.status = 'active'
       ON CONFLICT(user_lo, user_hi) DO NOTHING`,
    ),
    // The code's owner is the inviter again on a fresh start, as on the first add: the one who showed the code decides on
    // access, the one who scanned it never becomes the owner (the other side of the pair is the code's, the guard below
    // makes the caller one side of it).
    run(
      `UPDATE contacts SET live = 1, epoch = epoch + 1, base = epoch + 1, base_at = ?4, ended_by = NULL, ender_user_id = NULL, ended_at = NULL,
         inviter_user_id = CASE WHEN user_lo = ?2 THEN user_hi ELSE user_lo END, made_via = ?3, updated_at = ?4, op = ?7, pgen = pgen + 1
       WHERE live = 0 AND ender_user_id = ?2 AND epoch = ?6 AND COALESCE(ended_by, '') != 'accountDeleted'
         AND ${codeIsCurrent} AND contacts.user_lo = min(cc.user_id, ?2) AND contacts.user_hi = max(cc.user_id, ?2))`,
    ),
    // The rows its end made (the bits) go; the cuts stay. Then the bits are spent.
    run(
      `DELETE FROM revocations WHERE EXISTS (SELECT 1 FROM contacts k WHERE k.op = ?7 AND k.made_rev & 1 != 0
         AND k.user_lo = revocations.owner_user_id AND k.user_hi = revocations.user_id)`,
    ),
    run(
      `DELETE FROM revocations WHERE EXISTS (SELECT 1 FROM contacts k WHERE k.op = ?7 AND k.made_rev & 2 != 0
         AND k.user_hi = revocations.owner_user_id AND k.user_lo = revocations.user_id)`,
    ),
    run("UPDATE contacts SET made_rev = 0 WHERE op = ?7"),
  ]);
  const k = await contactBetween(c.env, u.userId, owner.user_id);
  const changed = inserted!.meta.changes === 1 || relived!.meta.changes === 1;
  // Not made, not re-lived and not live: a reset code, a pair somebody else ended, or an add that named no (or an older)
  // ended epoch. One answer for all.
  if (!k || (!changed && !k.live)) throw noSuchCode();
  if (changed) {
    const computers = [...(await ownerComputerIds(c.env, u.userId)), ...(await ownerComputerIds(c.env, owner.user_id))];
    await Promise.all(computers.map((id) => notify(c.env, id)));
  }
  const [contact] = await contactViews(c, u.userId, k.contact_id);
  return contact!;
}
