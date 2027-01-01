// Ends everything an account had in the cloud, once its Clerk user is gone. The delete route and the `user.deleted`
// webhook both run it, and running it again is harmless.

import type { Env } from "../index";
import { audit, dropRecipients, notify, revokeGrants, revokeMemberAccess } from "./common";

export async function deleteAccount(env: Env, userId: string, now: number): Promise<void> {
  const member = await revokeMemberAccess(env, userId, "accountDeleted", "", now);
  // The member part covers the account's own devices; this covers other devices' grants on the computers it leaves.
  const { stmts, blocks } = await revokeGrants(
    env,
    "g.computer_id IN (SELECT id FROM computers WHERE owner_user_id = ?1) AND d.owner_user_id != ?1",
    [userId],
    "accountDeleted",
    now,
  );
  for (const [id, list] of member.blocks) blocks.set(id, [...(blocks.get(id) ?? []), ...list]);
  const owned = await env.DB.prepare("SELECT id FROM computers WHERE owner_user_id = ?").bind(userId).all<{ id: string }>();
  // Bot guests hang off the owner like members, so they leave with the computers (as unclaim does).
  const bots = await env.DB.prepare(
    "SELECT bot_device_id, computer_id, sign_pub FROM bot_devices WHERE revoked_at IS NULL AND computer_id IN (SELECT id FROM computers WHERE owner_user_id = ?)",
  )
    .bind(userId)
    .all<{ bot_device_id: string; computer_id: string; sign_pub: string }>();
  for (const b of bots.results)
    blocks.set(b.computer_id, [...(blocks.get(b.computer_id) ?? []), { dk: b.sign_pub, grantId: `bot:${b.bot_device_id}` }]);
  const mine = "computer_id IN (SELECT id FROM computers WHERE owner_user_id = ?2)";
  await env.DB.batch([
    ...member.batch,
    ...stmts,
    env.DB.prepare(
      `INSERT INTO accounts(user_id, status, created_at, deleted_at) VALUES (?1, 'deleted', ?2, ?2)
       ON CONFLICT(user_id) DO UPDATE SET status = 'deleted', deleted_at = ?2, name = NULL, email = NULL`,
    ).bind(userId, now),
    // Everyone's memberships and unused invites on the computers they leave.
    env.DB.prepare(`UPDATE memberships SET revoked_at = ?1 WHERE revoked_at IS NULL AND ${mine}`).bind(now, userId),
    env.DB.prepare(`UPDATE invites SET revoked_at = ?1 WHERE accepted_by IS NULL AND revoked_at IS NULL AND ${mine}`).bind(now, userId),
    env.DB.prepare(`UPDATE bot_invites SET revoked_at = ?1 WHERE accepted_at IS NULL AND revoked_at IS NULL AND ${mine}`).bind(now, userId),
    env.DB.prepare(`UPDATE bot_devices SET revoked_at = ?1 WHERE revoked_at IS NULL AND ${mine}`).bind(now, userId),
    env.DB.prepare(`UPDATE access_requests SET status = 'cancelled', decided_at = ?1 WHERE status = 'pending' AND ${mine}`).bind(now, userId),
    // Mac link pairings between the computers it leaves (each host drops its peers when they stop being listed).
    env.DB.prepare(
      `UPDATE peer_grants SET status = 'revoked', revoked_at = ?1, revoked_reason = 'accountDeleted'
       WHERE status = 'active' AND to_computer_id IN (SELECT id FROM computers WHERE owner_user_id = ?2)`,
    ).bind(now, userId),
    env.DB.prepare("UPDATE computers SET owner_user_id = NULL, claimed_at = NULL, updated_at = ? WHERE owner_user_id = ?").bind(
      now,
      userId,
    ),
    // Its contacts end with it. No revocation row: that is the owner's removal route, and the other side is simply left.
    env.DB.prepare(
      `UPDATE contacts SET live = 0, ended_by = 'accountDeleted', ended_at = ?1, updated_at = ?1
       WHERE live = 1 AND (user_lo = ?2 OR user_hi = ?2)`,
    ).bind(now, userId),
    env.DB.prepare("DELETE FROM contact_mutes WHERE user_id = ?").bind(userId),
    env.DB.prepare("DELETE FROM profile_photos WHERE user_id = ?").bind(userId),
    audit(env, "system", "account.delete", userId, "ok", now),
  ]);
  // Its own queued person chats go; what it sent stays for the other side until collected or 30 days.
  await dropRecipients(env, "recipient_user_id = ?", [userId]);
  const computers = new Set([...blocks.keys(), ...owned.results.map((r) => r.id), ...member.computers]);
  await Promise.all([...computers].map((id) => notify(env, id, blocks.get(id))));
}
