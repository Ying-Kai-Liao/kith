// Clerk webhooks: a deleted user takes their account, devices, grants and computers with them; a banned or locked
// member loses their access; a changed user has their profile read again.

import { Webhook } from "svix";
import type { Env } from "../index";
import { fillProfiles, markProfileDue } from "../profile";
import { deleteAccount } from "./account-end";
import { ApiError, notify, ownsComputers, revokeMemberAccess, type Ctx } from "./common";
import type { Responses } from "../contract.gen";

export async function clerkWebhook(c: Ctx): Promise<Responses["clerkWebhook"]> {
  if (!c.env.CLERK_WEBHOOK_SECRET) throw new ApiError("internal", "Webhook secret not configured");
  const payload = new TextDecoder().decode(c.raw);
  const h = (name: string) => c.req.headers.get(name) ?? "";
  let event: { type?: string; data?: { id?: unknown; banned?: unknown; locked?: unknown } } | null;
  try {
    // Throws unless the signature and timestamp check out; returns nothing.
    new Webhook(c.env.CLERK_WEBHOOK_SECRET).verify(payload, {
      "svix-id": h("svix-id"),
      "svix-timestamp": h("svix-timestamp"),
      "svix-signature": h("svix-signature"),
    });
    event = JSON.parse(payload);
  } catch {
    throw new ApiError("badSignature");
  }
  const seen = await c.env.DB.prepare("SELECT 1 FROM processed_events WHERE provider = 'clerk' AND event_id = ?")
    .bind(h("svix-id"))
    .first();
  if (seen) return {};
  const userId = event?.data?.id;
  if (typeof userId === "string") {
    if (event?.type === "user.deleted") await deleteAccount(c.env, userId, c.now);
    else if (event?.type === "user.updated") {
      if (event.data?.banned === true || event.data?.locked === true)
        await banAccount(c.env, userId, event.data.banned === true ? "accountBanned" : "accountLocked", c.now);
      // The payload's own name is not used: events can arrive out of order, so Clerk is asked what it is now. No
      // notify(): a host takes a new name with its next pull, and `cloud.changed` would hold guests' runs for it.
      await markProfileDue(c.env, userId);
      c.exec.waitUntil(fillProfiles(c.env, c.now, [userId]));
    }
    // session.revoked is ignored on purpose: devices carry their own keys and no Clerk session id, so one signed-out
    // session cannot be tied to a device, and revoking the whole account for it would be wrong.
  }
  await c.env.DB.prepare("INSERT OR IGNORE INTO processed_events(provider, event_id, processed_at) VALUES ('clerk', ?, ?)")
    .bind(h("svix-id"), c.now)
    .run();
  return {};
}

/** A banned or locked member loses all access. An owner (an account with computers) is left as is and logged. */
async function banAccount(env: Env, userId: string, reason: string, now: number): Promise<void> {
  if (await ownsComputers(env, userId)) {
    console.warn("clerk ban of a host owner left untouched", { userId, reason });
    return;
  }
  const { batch, blocks, computers } = await revokeMemberAccess(env, userId, reason, "system", now);
  await env.DB.batch(batch);
  await Promise.all(computers.map((id) => notify(env, id, blocks.get(id))));
}
