// Deleting an account from the apps (POST /v1/me/delete). The Clerk user goes first and our rows second, so an error that
// says nothing was deleted is always true. Once the login is gone the access must go too: this route ends it, and the
// `user.deleted` webhook does the same work if the route dies or fails part-way.

import type { Env } from "../index";
import { clerkSessionActive, verifyClerk, webOrigins } from "../auth";
import type { Responses } from "../contract.gen";
import { deleteAccount } from "./account-end";
import { appleRevoke, appleToken } from "./apple";
import { ApiError, body, optStr, str, user, type Ctx } from "./common";

type Deleted = Responses["deleteMe"];

/** The names the question shows. An app shows Delete account once this answers, so a cloud that can't delete doesn't have it. */
export async function deletePreview(c: Ctx): Promise<Responses["deletePreview"]> {
  const { env } = c;
  const who = await verifyClerk(c.req, env);
  if (who?.azp && webOrigins(env).includes(who.azp)) throw new ApiError("forbidden", "Delete your account in the Kith app");
  const { userId } = await user(c);
  if (!env.CLERK_SECRET_KEY) throw new ApiError("notFound");
  const all = <T>(sql: string) => env.DB.prepare(sql).bind(userId).all<T>();
  type Person = { userId: string; name: string | null };
  const [macs, sharers, people, bots] = await Promise.all([
    all<{ name: string }>("SELECT name FROM computers WHERE owner_user_id = ? ORDER BY claimed_at"),
    all<Person>(
      `SELECT a.user_id AS userId, a.name FROM memberships m JOIN computers c ON c.id = m.computer_id
       JOIN accounts a ON a.user_id = c.owner_user_id
       WHERE m.user_id = ? AND m.revoked_at IS NULL GROUP BY a.user_id ORDER BY MIN(m.created_at)`,
    ),
    all<Person>(
      `SELECT a.user_id AS userId, a.name FROM memberships m JOIN computers c ON c.id = m.computer_id
       JOIN accounts a ON a.user_id = m.user_id
       WHERE c.owner_user_id = ? AND m.revoked_at IS NULL GROUP BY a.user_id ORDER BY MIN(m.created_at)`,
    ),
    all<{ name: string }>(
      `SELECT b.name FROM bot_devices b JOIN computers c ON c.id = b.computer_id
       WHERE c.owner_user_id = ? AND b.revoked_at IS NULL ORDER BY b.created_at`,
    ),
  ]);
  return { macs: macs.results.map((r) => r.name), sharers: sharers.results, people: people.results, bots: bots.results.map((r) => r.name) };
}

export async function deleteMe(c: Ctx): Promise<Deleted> {
  // Not `user()`: it refuses a deleted account, and asking again after a lost answer must read as deleted.
  const who = await verifyClerk(c.req, c.env);
  if (!who) throw new ApiError("unauthenticated");
  // The apps only: a page on a web origin never gets to end an account.
  if (who.azp && webOrigins(c.env).includes(who.azp)) throw new ApiError("forbidden", "Delete your account in the Kith app");
  const b = body(c);
  // The account the question was about, so a switch of account in between deletes nothing.
  if (str(b, "userId", 128) !== who.userId) throw new ApiError("forbidden", "This session is for another account");
  const work = run(c, who.userId, who.sid, optStr(b, "appleCode", 2048));
  // An app that hangs up must not stop it half-way.
  c.exec.waitUntil(work.catch(() => {}));
  return work;
}

async function run(c: Ctx, userId: string, sid: string, appleCode: string | null): Promise<Deleted> {
  const { env } = c;
  const row = await env.DB.prepare("SELECT status FROM accounts WHERE user_id = ?").bind(userId).first<{ status: string }>();
  if (row?.status === "deleted") return { deleted: true, appleLeft: null };

  const [live, before] = await Promise.all([clerkSessionActive(sid, env), clerkUser(env, userId)]);
  // The login went in an earlier try that never got to the rows.
  if (before === "gone") {
    await endAccess(c, userId);
    return { deleted: true, appleLeft: null };
  }
  if (before === null) throw new ApiError("internal", "The account couldn't be read, so nothing was deleted");
  if (!live) throw new ApiError("unauthenticated", "Sign in again to delete your account");

  // Apple's code works once and for minutes, so it is used before the login goes; the token stays in memory.
  const token = appleCode ? await appleToken(env, appleCode) : null;
  const res = await clerkCall(env, "DELETE", userId);
  if (!res?.ok && res?.status !== 404) {
    const after = await clerkUser(env, userId);
    if (after !== "gone") {
      // No answer to the delete, or none to what became of it: it may yet land, so it is never called a failure.
      if (res === null || after === null) throw new ApiError("deleteUnsure", "The account may already be deleted");
      console.error("clerk refused to delete a user", { userId, status: res.status });
      throw new ApiError("internal", "Nothing was deleted");
    }
  }
  await endAccess(c, userId);
  const revoked = token !== null && (await appleRevoke(env, token));
  return { deleted: true, appleLeft: before.apple && !revoked };
}

/** Our half. The login is gone by now, so a failure is no "failed" to the person: the webhook does the same work again. */
async function endAccess(c: Ctx, userId: string): Promise<void> {
  for (let tries = 0; tries < 2; tries++) {
    try {
      return await deleteAccount(c.env, userId, c.now);
    } catch (error) {
      console.error("a deleted account's access isn't ended yet", { userId, error: String(error) });
    }
  }
}

/** One call on a Clerk user; null when no answer came. */
async function clerkCall(env: Env, method: "GET" | "DELETE", userId: string): Promise<Response | null> {
  if (!env.CLERK_SECRET_KEY || !/^[A-Za-z0-9_]{1,128}$/.test(userId)) throw new ApiError("internal", "Accounts can't be deleted here");
  try {
    return await fetch(`https://api.clerk.com/v1/users/${userId}`, {
      method,
      headers: { Authorization: `Bearer ${env.CLERK_SECRET_KEY}` },
      signal: AbortSignal.timeout(10_000),
    });
  } catch {
    return null;
  }
}

/** Whether the user signs in with Apple; "gone" when Clerk has no such user; null when it didn't say. */
async function clerkUser(env: Env, userId: string): Promise<{ apple: boolean } | "gone" | null> {
  const res = await clerkCall(env, "GET", userId);
  if (res?.status === 404) return "gone";
  if (!res?.ok) return null;
  try {
    const { external_accounts: linked } = (await res.json()) as { external_accounts?: unknown };
    return { apple: Array.isArray(linked) && linked.some((a) => a?.provider === "oauth_apple" || a?.provider === "apple") };
  } catch {
    return null;
  }
}
