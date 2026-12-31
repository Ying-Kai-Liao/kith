// Keeps the copy of each account's own Clerk photo (profile_photos), after the same read as its name (profile.ts).
// Clerk's generated picture is not a photo. Only Clerk's image host is asked, no redirect is followed, at most 100 KB is
// read, and the bytes are checked and stripped (image.ts). A fetch that fails keeps what is stored, to be tried at the
// next read; a photo Clerk has that we refuse leaves none. Nothing here logs a photo or its address, and nothing here
// throws.

import { safeImage, type SafeImage } from "./image";
import type { Env } from "./index";

export const PHOTO_MAX_BYTES = 100 * 1024;
const PHOTO_PX = "160";

/** The address to ask for a small copy of Clerk's `image_url`, or null when it is not one we fetch. */
function photoUrl(v: string): URL | null {
  let url: URL;
  try {
    url = new URL(v);
  } catch {
    return null;
  }
  if (url.protocol !== "https:" || url.hostname !== "img.clerk.com" || url.port || url.username || url.password) return null;
  url.searchParams.set("width", PHOTO_PX);
  url.searchParams.set("height", PHOTO_PX);
  url.searchParams.set("fit", "crop");
  return url;
}

/** The body, or null as soon as it is past the limit: a Content-Length may be missing or wrong. */
async function readCapped(res: Response): Promise<Uint8Array | null> {
  if (Number(res.headers.get("Content-Length") ?? 0) > PHOTO_MAX_BYTES) {
    await res.body?.cancel();
    return null;
  }
  const out = new Uint8Array(PHOTO_MAX_BYTES);
  let size = 0;
  const reader = res.body?.getReader();
  if (!reader) return out.subarray(0, 0);
  for (;;) {
    const { done, value } = await reader.read();
    if (done) return out.subarray(0, size);
    if (size + value.length > PHOTO_MAX_BYTES) {
      await reader.cancel();
      return null;
    }
    out.set(value, size);
    size += value.length;
  }
}

/** The photo at `address`, "refused" (there is one, and we don't take it), or "failed" (couldn't get it). */
async function fetchPhoto(address: string): Promise<SafeImage | "refused" | "failed"> {
  const url = photoUrl(address);
  if (!url) return "refused";
  try {
    const res = await fetch(url.href, {
      headers: { Accept: "image/jpeg,image/png,image/webp" },
      redirect: "manual",
      signal: AbortSignal.timeout(5000),
    });
    if (res.status !== 200) {
      await res.body?.cancel();
      return "failed";
    }
    const bytes = await readCapped(res);
    return (bytes && safeImage(bytes)) || "refused";
  } catch {
    return "failed";
  }
}

/**
 * Makes the stored photo match what a profile read found: `address` is Clerk's image_url, null for no photo. `gen` and
 * `checkedAt` are the read's own: nothing is written when the account was since deleted, changed in Clerk
 * (profile_gen) or read again, so a slow fetch can't bring an older photo back.
 */
export async function syncPhoto(env: Env, userId: string, address: string | null, read: { gen: number; checkedAt: number }, now: number): Promise<void> {
  try {
    const got = address === null ? "refused" : await fetchPhoto(address);
    if (got === "failed") return;
    const still = "status = 'active' AND profile_gen = ?2 AND profile_checked_at = ?3";
    if (got === "refused") {
      await env.DB.prepare(`DELETE FROM profile_photos WHERE user_id = ?1 AND EXISTS (SELECT 1 FROM accounts WHERE user_id = ?1 AND ${still})`)
        .bind(userId, read.gen, read.checkedAt)
        .run();
      return;
    }
    const digest = await crypto.subtle.digest("SHA-256", got.bytes);
    const hash = Array.from(new Uint8Array(digest), (x) => x.toString(16).padStart(2, "0")).join("");
    // The same photo writes nothing.
    await env.DB.prepare(
      `INSERT INTO profile_photos(user_id, hash, type, bytes, fetched_at)
       SELECT ?1, ?4, ?5, ?6, ?7 FROM accounts WHERE user_id = ?1 AND ${still}
       ON CONFLICT(user_id) DO UPDATE SET hash = excluded.hash, type = excluded.type, bytes = excluded.bytes, fetched_at = excluded.fetched_at
       WHERE profile_photos.hash != excluded.hash`,
    )
      .bind(userId, read.gen, read.checkedAt, hash, got.type, got.bytes, now)
      .run();
  } catch {
    // A photo is never worth an error.
  }
}
