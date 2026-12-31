// Sig(host) routes: a computer registers, reads its account state and decides access requests.

import { b64url, computerIdFor, fromB64url, randomId, sha256 } from "../auth";
import { cleanName, refreshHostProfiles } from "../profile";
import { activeBotDevices } from "./botguests";
import { directoryOf } from "./contacts";
import { revokedOf } from "./invites";
import { peerState } from "./peers";
import {
  ApiError,
  audit,
  body,
  effectiveStatus,
  host,
  key,
  oneOf,
  optStr,
  revokeGrants,
  signed,
  str,
  unclaim,
  type Ctx,
  type RequestRow,
} from "./common";
import { DecisionValues, HostPlatformValues, type Responses } from "../contract.gen";

const SCOPES = '["control","screen"]';

export async function hostRegister(c: Ctx): Promise<Responses["hostRegister"]> {
  const s = await signed(c);
  const b = body(c);
  const boxKey = key(b, "boxKey", 32);
  const name = str(b, "name");
  const platform = oneOf(b, "platform", HostPlatformValues);
  const device = optStr(b, "device", 32);
  const version = str(b, "version", 32);
  const id = await computerIdFor(fromB64url(s.kid, 32)!);
  const existing = await c.env.DB.prepare("SELECT status, owner_user_id FROM computers WHERE id = ?")
    .bind(id)
    .first<{ status: string; owner_user_id: string | null }>();
  if (existing && existing.status !== "active") throw new ApiError("forbidden");
  if (!existing && c.env.REGISTER_LIMITER) {
    const ip = c.req.headers.get("CF-Connecting-IP") ?? "unknown";
    if (!(await c.env.REGISTER_LIMITER.limit({ key: ip })).success) throw new ApiError("rateLimited");
  }
  // A claimed computer keeps the name its owner gave it (renameComputer); the host's name
  // applies only until someone claims it, since nobody else can rename an unclaimed computer.
  await c.env.DB.prepare(
    `INSERT INTO computers(id, sign_pub, box_pub, name, platform, device, version, created_at, updated_at)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)
     ON CONFLICT(id) DO UPDATE SET
       name = CASE WHEN computers.owner_user_id IS NULL THEN excluded.name ELSE computers.name END,
       device = excluded.device, version = excluded.version,
       box_pub = excluded.box_pub, updated_at = excluded.updated_at`,
  )
    .bind(id, s.kid, boxKey, name, platform, device, version, c.now)
    .run();
  return { computerId: id, owned: !!existing?.owner_user_id };
}

/** The host attests that this device passed its local screen authorization (including QR pairing).
 * Requiring a claimed, active account prevents anonymous host registration from issuing paid TURN.
 */
export async function hostScreenIce(c: Ctx): Promise<Response> {
  const comp = await host(c);
  const dk = key(body(c), "deviceKey", 32);
  const owner = comp.owner_user_id && await c.env.DB.prepare(
    "SELECT user_id FROM accounts WHERE user_id = ? AND status = 'active'",
  ).bind(comp.owner_user_id).first();
  if (!owner) throw new ApiError("forbidden", "Sign in on the computer to use remote screen relay.");
  if (!c.env.TURN_KEY_ID || !c.env.TURN_KEY_API_TOKEN || !c.env.TURN_LIMITER) {
    throw new ApiError("screenRelayUnavailable", "Remote screen relay is not configured on this cloud.");
  }
  const limit = await c.env.TURN_LIMITER.limit({ key: comp.owner_user_id! });
  if (!limit.success) throw new ApiError("rateLimited", "Too many screen connections. Try again in a minute.");
  const ttl = 3600;
  // Cloudflare limits customIdentifier to 64 characters. Keep the computer ID
  // and a stable 128-bit device fingerprint (45 characters total).
  const deviceFingerprint = b64url((await sha256(fromB64url(dk, 32)!)).subarray(0, 16));
  try {
    const res = await fetch(
      `https://rtc.live.cloudflare.com/v1/turn/keys/${encodeURIComponent(c.env.TURN_KEY_ID)}/credentials/generate-ice-servers`,
      {
        method: "POST",
        headers: { Authorization: `Bearer ${c.env.TURN_KEY_API_TOKEN}`, "Content-Type": "application/json" },
        body: JSON.stringify({ ttl, customIdentifier: `${comp.id}:${deviceFingerprint}` }),
        signal: AbortSignal.timeout(8000),
      },
    );
    if (!res.ok) throw new Error("TURN provider refused");
    const data = await res.json() as { iceServers?: unknown };
    if (!Array.isArray(data.iceServers) || !data.iceServers.length || data.iceServers.length > 8) throw new Error("Invalid TURN response");
    const iceServers = data.iceServers.map((entry: { urls?: unknown; username?: unknown; credential?: unknown }) => {
      if (!entry || !Array.isArray(entry.urls) || !entry.urls.length || !entry.urls.every(
        (url: unknown) => typeof url === "string" && /^(stun:stun|turns?:turn)\.cloudflare\.com:\d+(\?transport=(udp|tcp))?$/.test(url),
      )) throw new Error("Invalid TURN servers");
      const turn = entry.urls.some((url: string) => url.startsWith("turn"));
      if (turn && (typeof entry.username !== "string" || !entry.username || typeof entry.credential !== "string" || !entry.credential)) {
        throw new Error("Invalid TURN credentials");
      }
      return { urls: entry.urls, ...(turn ? { username: entry.username, credential: entry.credential } : {}) };
    });
    if (!iceServers.some((s) => s.urls.some((u: string) => u.startsWith("turn")))) throw new Error("Missing TURN server");
    return Response.json({ iceServers, expiresAt: c.now + ttl * 1000 }, { headers: { "Cache-Control": "no-store" } });
  } catch {
    // Provider bodies and credential-bearing errors must never reach logs or clients.
    throw new ApiError("screenRelayUnavailable", "Remote screen relay is temporarily unavailable. Try again shortly.");
  }
}

export async function hostState(c: Ctx): Promise<Responses["hostState"]> {
  const comp = await host(c);
  const owner = comp.owner_user_id
    ? await c.env.DB.prepare(
        "SELECT a.user_id, a.email, p.hash AS photo FROM accounts a LEFT JOIN profile_photos p ON p.user_id = a.user_id WHERE a.user_id = ? AND a.status = 'active'",
      )
        .bind(comp.owner_user_id)
        .first<{ user_id: string; email: string | null; photo: string | null }>()
    : null;
  const grants = await c.env.DB.prepare(
    `SELECT g.id, d.sign_pub, d.name, d.platform, g.scopes, d.owner_user_id FROM grants g
     JOIN devices d ON d.id = g.device_id JOIN computers c ON c.id = g.computer_id
     WHERE g.computer_id = ? AND g.status = 'active' AND d.revoked_at IS NULL
       AND (d.owner_user_id = c.owner_user_id OR EXISTS(SELECT 1 FROM memberships m WHERE m.computer_id = g.computer_id AND m.user_id = d.owner_user_id AND m.revoked_at IS NULL))
     ORDER BY g.created_at`,
  )
    .bind(comp.id)
    .all<{ id: string; sign_pub: string; name: string; platform: string; scopes: string; owner_user_id: string }>();
  const requests = await c.env.DB.prepare(
    `SELECT r.id, r.user_id, d.sign_pub, d.name, d.platform, a.email, r.commit_hash, r.host_nonce, r.device_nonce, r.created_at, r.expires_at
     FROM access_requests r JOIN devices d ON d.id = r.device_id JOIN accounts a ON a.user_id = r.user_id
     JOIN computers c ON c.id = r.computer_id
     WHERE r.computer_id = ? AND r.status = 'pending' AND r.expires_at > ? AND d.revoked_at IS NULL
       AND (r.user_id = c.owner_user_id OR EXISTS(SELECT 1 FROM memberships m WHERE m.computer_id = r.computer_id AND m.user_id = r.user_id AND m.revoked_at IS NULL))
     ORDER BY r.created_at`,
  )
    .bind(comp.id, c.now)
    .all<{
      id: string;
      user_id: string;
      sign_pub: string;
      name: string;
      platform: string;
      email: string | null;
      commit_hash: string;
      host_nonce: string | null;
      device_nonce: string | null;
      created_at: number;
      expires_at: number;
    }>();
  const members = await c.env.DB.prepare(
    `SELECT m.membership_id, m.user_id, m.invite_id, a.email, a.name, p.hash AS photo FROM memberships m JOIN accounts a ON a.user_id = m.user_id
     LEFT JOIN profile_photos p ON p.user_id = m.user_id
     WHERE m.computer_id = ? AND m.revoked_at IS NULL AND a.status = 'active' ORDER BY m.created_at`,
  )
    .bind(comp.id)
    .all<{ membership_id: string; user_id: string; invite_id: string; email: string | null; name: string | null; photo: string | null }>();
  const left = await c.env.DB.prepare(
    `SELECT membership_id, user_id, invite_id, left_at FROM memberships
     WHERE computer_id = ? AND left_at IS NOT NULL AND left_acked_at IS NULL ORDER BY left_at, membership_id`,
  )
    .bind(comp.id)
    .all<{ membership_id: string; user_id: string; invite_id: string; left_at: number }>();
  // Day-old names are read from Clerk again without making this pull wait; the next pull carries them.
  c.exec.waitUntil(refreshHostProfiles(c.env, c.now, comp.id, comp.owner_user_id));
  return {
    owner: owner ? { userId: owner.user_id, email: owner.email, photo: owner.photo } : null,
    grants: grants.results.map((g) => ({
      grantId: g.id,
      deviceKey: g.sign_pub,
      deviceName: g.name,
      platform: g.platform,
      scopes: JSON.parse(g.scopes) as string[],
      userId: g.owner_user_id,
    })),
    requests: requests.results.map((r) => ({
      requestId: r.id,
      userId: r.user_id,
      deviceKey: r.sign_pub,
      deviceName: r.name,
      platform: r.platform,
      email: r.email,
      commit: r.commit_hash,
      ...(r.host_nonce ? { hostNonce: r.host_nonce } : {}),
      ...(r.device_nonce ? { deviceNonce: r.device_nonce } : {}),
      createdAt: r.created_at,
      expiresAt: r.expires_at,
    })),
    // name: the account's display name, for a person made without one (a "Someone new" link). photo: the hash that
    // hostPhoto answers, null for none.
    memberships: members.results.map((m) => ({ membershipId: m.membership_id, userId: m.user_id, inviteId: m.invite_id, email: m.email, name: cleanName(m.name), photo: m.photo })),
    // Older hosts ignore it. The host honours only bots whose invite it made and still has open.
    botDevices: await activeBotDevices(c, comp.id),
    // Accounts this computer's owner revoked, on any of their computers (R6). Older hosts ignore it.
    revoked: await revokedOf(c, comp.owner_user_id),
    // Mac link pairings (designs/2026-10-29-mac-link), apart from grants so an older host never reads one as a device.
    ...(await peerState(c, comp)),
    // The owner's contacts with other accounts (person chats); an older host ignores it.
    contacts: await hostContacts(c, comp.owner_user_id),
    // Rule for the Mac: a row whose person still holds
    // another live membership here is never listed (the cloud acks it at once), so every listed row is a person to forget whole.
    // Members who left this computer and whose Mac has not acked it yet (no time window); absent when none, as older cloud.
    ...(left.results.length
      ? { left: left.results.map((m) => ({ membershipId: m.membership_id, userId: m.user_id, inviteId: m.invite_id, leftAt: m.left_at })) }
      : {}),
  };
}

/**
 * A profile photo's bytes, for a computer whose owner or active member it is now. Anything else, an unknown hash
 * included, is the same notFound. Two accounts may hold the same picture: each is judged by itself.
 */
export async function hostPhoto(c: Ctx, [hash]: string[]): Promise<Responses["hostPhoto"]> {
  const comp = await host(c);
  const photo = await c.env.DB.prepare(
    `SELECT p.type, p.bytes FROM profile_photos p JOIN accounts a ON a.user_id = p.user_id AND a.status = 'active'
     WHERE p.hash = ?1 AND ?3 IS NOT NULL AND (p.user_id = ?3 OR EXISTS(
       SELECT 1 FROM memberships m WHERE m.computer_id = ?2 AND m.user_id = p.user_id AND m.revoked_at IS NULL))
     LIMIT 1`,
  )
    .bind(hash, comp.id, comp.owner_user_id)
    .first<{ type: string; bytes: number[] }>();
  if (!photo) throw new ApiError("notFound");
  return { type: photo.type, data: b64url(new Uint8Array(photo.bytes)) };
}

/** The Mac has forgotten these people (it names membership ids; only this computer's own rows count). Idempotent. */
export async function hostLeftAck(c: Ctx): Promise<Responses["hostLeftAck"]> {
  const comp = await host(c);
  const ids = body(c).membershipIds;
  if (!Array.isArray(ids) || ids.length > 500 || !ids.every((i) => typeof i === "string" && i.length > 0 && i.length <= 64)) {
    throw new ApiError("badRequest", "Give the membership ids");
  }
  if (ids.length) {
    await c.env.DB.prepare(
      `UPDATE memberships SET left_acked_at = ? WHERE computer_id = ? AND left_at IS NOT NULL AND left_acked_at IS NULL
       AND membership_id IN (${ids.map(() => "?").join(",")})`,
    )
      .bind(c.now, comp.id, ...ids)
      .run();
  }
  return { ok: true };
}

async function hostContacts(c: Ctx, ownerUserId: string | null): Promise<Responses["hostState"]["contacts"]> {
  if (!ownerUserId) return [];
  const { results } = await c.env.DB.prepare(
    `SELECT *, CASE WHEN user_lo = ?1 THEN user_hi ELSE user_lo END AS other
     FROM contacts WHERE user_lo = ?1 OR user_hi = ?1 ORDER BY created_at, contact_id`,
  )
    .bind(ownerUserId)
    .all<Parameters<typeof directoryOf>[1] & { contact_id: string; other: string; epoch: number; base: number; live: number; ended_by: string | null; ender_user_id: string | null; pgen: number; inviter_user_id: string }>();
  return Promise.all(
    results.map(async (k) => ({
      userId: k.other,
      contactId: k.contact_id,
      epoch: k.epoch,
      base: k.base,
      live: k.live === 1,
      pgen: k.pgen,
      endedBy: k.live ? null : k.ended_by,
      // Who ended it, as this owner sees it: undo is the owner's only when the owner did.
      ender: k.live ? null : k.ended_by === "accountDeleted" ? "system" : (k.ender_user_id ?? k.inviter_user_id) === ownerUserId ? "owner" : "other",
      // Kept for hosts that read it. A connection is mutual, so the owner's pause and remove of the person are the
      // owner's own whichever side added: true for every contact.
      mine: true,
      // The Mac seals to it and checks a sender against it; there is no host route to read it by.
      directory: k.live ? await directoryOf(c.env, k) : null,
    })),
  );
}

async function hostRequest(c: Ctx, computerId: string, id: string): Promise<RequestRow> {
  const r = await c.env.DB.prepare("SELECT * FROM access_requests WHERE id = ? AND computer_id = ?")
    .bind(id, computerId)
    .first<RequestRow>();
  if (!r) throw new ApiError("notFound");
  return r;
}

export async function hostNonce(c: Ctx, [id]: string[]): Promise<Responses["hostNonce"]> {
  const comp = await host(c);
  const nonce = key(body(c), "nonce", 32);
  const r = await c.env.DB.prepare(
    `UPDATE access_requests SET host_nonce = ?
     WHERE id = ? AND computer_id = ? AND status = 'pending' AND expires_at > ? AND host_nonce IS NULL`,
  )
    .bind(nonce, id, comp.id, c.now)
    .run();
  if (r.meta.changes === 0) {
    const row = await hostRequest(c, comp.id, id!);
    if (effectiveStatus(row, c.now) === "expired") throw new ApiError("requestExpired");
    throw new ApiError("conflict");
  }
  return {};
}

export async function hostDecision(c: Ctx, [id]: string[]): Promise<Responses["hostDecision"]> {
  const comp = await host(c);
  const decision = oneOf(body(c), "decision", DecisionValues);
  const row = await hostRequest(c, comp.id, id!);
  if (effectiveStatus(row, c.now) === "expired") throw new ApiError("requestExpired");
  if (decision === "deny") {
    const r = await c.env.DB.prepare(
      "UPDATE access_requests SET status = 'denied', decided_at = ? WHERE id = ? AND status = 'pending'",
    )
      .bind(c.now, id)
      .run();
    if (r.meta.changes === 0 && row.status !== "denied") throw new ApiError("conflict");
    await audit(c.env, `computer:${comp.id}`, "access.deny", id!, "ok", c.now).run();
    return { status: "denied" };
  }
  const g = randomId("grt_");
  // The device must still be live and belong to the computer's owner or an active member at the moment of approval.
  const [approved, inserted] = await c.env.DB.batch([
    c.env.DB.prepare(
      `UPDATE access_requests SET status = 'approved', decided_at = ?1, grant_id = ?2
       WHERE id = ?3 AND computer_id = ?4 AND status = 'pending' AND expires_at > ?1 AND device_nonce IS NOT NULL
         AND EXISTS(SELECT 1 FROM devices d JOIN computers c ON c.id = ?4
                    WHERE d.id = access_requests.device_id AND d.revoked_at IS NULL
                      AND (d.owner_user_id = c.owner_user_id OR EXISTS(SELECT 1 FROM memberships m WHERE m.computer_id = ?4 AND m.user_id = d.owner_user_id AND m.revoked_at IS NULL)))`,
    ).bind(c.now, g, id, comp.id),
    c.env.DB.prepare(
      `INSERT INTO grants(id, computer_id, device_id, scopes, status, created_at)
       SELECT ?1, computer_id, device_id, ?2, 'active', ?3 FROM access_requests WHERE id = ?4 AND grant_id = ?1
       ON CONFLICT DO NOTHING`,
    ).bind(g, SCOPES, c.now, id),
  ]);
  if (approved!.meta.changes === 0) {
    const latest = await hostRequest(c, comp.id, id!);
    // A double-click: the first approval already stands.
    if (latest.status === "approved") return { status: "approved", grantId: latest.grant_id };
    if (effectiveStatus(latest, c.now) === "expired") throw new ApiError("requestExpired");
    throw new ApiError("conflict", latest.device_nonce ? "The request can't be approved" : "The device hasn't revealed its code yet");
  }
  let grantId = g;
  if (inserted!.meta.changes === 0) {
    // grants_active: this device already holds an active grant on this computer; hand that one back.
    const existing = await c.env.DB.prepare(
      "SELECT id FROM grants WHERE computer_id = ? AND device_id = ? AND status = 'active'",
    )
      .bind(comp.id, row.device_id)
      .first<{ id: string }>();
    grantId = existing!.id;
    await c.env.DB.prepare("UPDATE access_requests SET grant_id = ? WHERE id = ?").bind(grantId, id).run();
  }
  await audit(c.env, `computer:${comp.id}`, "access.approve", id!, grantId, c.now).run();
  return { status: "approved", grantId };
}

export async function hostRevokeGrant(c: Ctx, [grantId]: string[]): Promise<Responses["hostRevokeGrant"]> {
  const comp = await host(c);
  const exists = await c.env.DB.prepare("SELECT 1 FROM grants WHERE id = ? AND computer_id = ?").bind(grantId, comp.id).first();
  if (!exists) throw new ApiError("notFound");
  const { stmts } = await revokeGrants(c.env, "g.id = ? AND g.computer_id = ?", [grantId, comp.id], "owner", c.now);
  if (stmts.length) await c.env.DB.batch([...stmts, audit(c.env, `computer:${comp.id}`, "grant.revoke", grantId!, "ok", c.now)]);
  return {};
}

export async function hostUnclaim(c: Ctx): Promise<Responses["hostUnclaim"]> {
  const comp = await host(c);
  if (comp.owner_user_id) await unclaim(c.env, comp.id, `computer:${comp.id}`, c.now);
  return {};
}
