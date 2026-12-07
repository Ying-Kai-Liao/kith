// The open-in-Kith page: security headers, a CSP hash that matches the inline script, no secrets, no external loads.

import { SELF } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { DECRYPT_SRC, GET_KITH_URL, INVITE_SCRIPT, LIFE_SRC } from "../src/routes/pages";
import { env, ORIGIN } from "./helpers";

const get = (path: string) => SELF.fetch(`${ORIGIN}${path}`);

describe("GET /i/:cid/:iid", () => {
  it("serves a locked-down page", async () => {
    const res = await get("/i/cmp_abc-1/inv_XYZ_2");
    expect(res.status).toBe(200);
    expect(res.headers.get("content-type")).toBe("text/html; charset=utf-8");
    expect(res.headers.get("cache-control")).toBe("no-store");
    expect(res.headers.get("referrer-policy")).toBe("no-referrer");
    expect(res.headers.get("x-content-type-options")).toBe("nosniff");
    const csp = res.headers.get("content-security-policy")!;
    for (const d of ["default-src 'none'", "base-uri 'none'", "form-action 'none'", "frame-ancestors 'none'"]) expect(csp).toContain(d);
    const html = await res.text();
    expect(html).not.toMatch(/<script[^>]*\ssrc/i);
    // The store link is the only address on the page, and it is data, not a load.
    expect(html.replaceAll(GET_KITH_URL, "")).not.toMatch(/https?:\/\//);
    // The CSP hash is the sha256 of exactly the inline script's text.
    const inline = /<script>([\s\S]*?)<\/script>/.exec(html)![1];
    expect(inline).toBe(INVITE_SCRIPT);
    const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(inline)));
    expect(csp).toContain(`script-src 'sha256-${btoa(String.fromCharCode(...digest))}'`);
  });

  it("builds the kith:// link from the ids and the fragment token", async () => {
    const html = await (await get("/i/cmp_abc-1/inv_XYZ_2")).text();
    expect(html).toContain('data-c="cmp_abc-1"');
    expect(html).toContain('data-i="inv_XYZ_2"');
    expect(INVITE_SCRIPT).toContain('"kith://invite?c="');
    expect(INVITE_SCRIPT).toContain("location.hash");
    expect(INVITE_SCRIPT).toContain("encodeURIComponent(t)");
    expect(html).toContain("This invite link is incomplete. Ask for a new one.");
    expect(html).toContain("Get Kith");
    expect(html).toContain("Then tap the link in Messages again");
    expect(html).toContain(`data-store="${GET_KITH_URL}"`);
  });

  it("wears the site's look from its own files only, and adds no link out", async () => {
    const res = await get("/i/cmp_abc-1/inv_XYZ_2");
    // Exactly the old policy plus the site's own images and fonts, and its own origin for the preview fetch.
    expect(res.headers.get("content-security-policy")).toMatch(
      /^default-src 'none'; script-src 'sha256-[A-Za-z0-9+/=]+'; style-src 'unsafe-inline'; img-src 'self'; font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'$/,
    );
    const html = await res.text();
    expect(html).toContain('<meta name="robots" content="noindex">');
    expect(html).toContain('<h1 id="title">You\'re invited to Kith</h1>');
    expect(html).toContain('src="/img/mark.png"');
    expect(html).toContain("/fonts/nunito-800-latin.woff2");
    expect(html).toContain("prefers-color-scheme:dark");
    expect(html).toContain("[hidden]{display:none!important}");
    // The only anchor is the open button, which has no href until the script sets it.
    expect([...html.matchAll(/<a\b[^>]*>/g)].map((m) => m[0])).toEqual(['<a id="open" class="alt">']);
    expect(html).not.toContain("<nav");
    expect(html).not.toMatch(/[\u2013\u2014]/);
    expect(html).not.toMatch(/\bAI\b|\bplatform\b|\bbot\b/i);
  });

  it("never leaves for kith:// by itself, and copies the whole link before the store", () => {
    // Only the Open in Kith tap (an href) may reach kith://; no script statement navigates there.
    expect(INVITE_SCRIPT).not.toMatch(/location\.(assign|replace)|window\.open|location\.href\s*=\s*u\b/);
    expect(INVITE_SCRIPT).toContain('$("open").href="kith://invite?c="');
    expect(INVITE_SCRIPT).toContain("navigator.clipboard.writeText(location.href)");
    // A failed copy still opens the store.
    expect(INVITE_SCRIPT).toContain(".then(go,go)");
    expect(INVITE_SCRIPT).toContain("location.href=d.store");
    // The token is read from the fragment only; nothing sends it anywhere.
    expect(INVITE_SCRIPT).not.toMatch(/XMLHttpRequest|sendBeacon|cookie|location\.search/);
  });

  it("fetches the preview with the two ids only, never the token", () => {
    const calls = INVITE_SCRIPT.match(/fetch\([^\n]*/g)!;
    expect(calls).toHaveLength(1);
    const call = calls[0]!;
    expect(call).toContain('"/v1/invites/"+encodeURIComponent(d.c)+"/"+encodeURIComponent(d.i)+"/preview"');
    // Nothing but the ids and fixed strings in the URL; no headers, body or query that could carry t.
    expect(call).not.toMatch(/[^A-Za-z.]t[^A-Za-z.]|headers|body|\?/);
    expect(call).toContain('credentials:"omit"');
    // The token only goes to the local key derivation.
    expect(INVITE_SCRIPT).toContain("decrypt(t,d.c,d.i,a.preview)");
  });

  it("states the invite's real lifetime from its own expiresAt, and none without one", () => {
    const life = new Function(`${LIFE_SRC}; return life;`)() as (x: unknown, now: number) => string;
    const now = 1_800_000_000_000;
    const H = 3_600_000;
    expect(life(now + 7 * 24 * H, now)).toBe("The link works once, for 7 days, and for one person. Keep it to yourself until you have used it.");
    expect(life(now + 30 * 24 * H, now)).toContain("for 30 days,");
    expect(life(now + 47 * H, now)).toContain("for 47 hours,");
    expect(life(now + 20 * 60_000, now)).toContain("for 1 hour,");
    for (const x of [0, undefined, null, "9", NaN, now - H]) {
      expect(life(x, now)).toBe("The link works once and for one person. Keep it to yourself until you have used it.");
    }
    expect(INVITE_SCRIPT).toContain("life(v.expiresAt,Date.now())");
  });

  it("names no duration in the static page", async () => {
    const html = await (await get("/i/cmp_abc-1/inv_XYZ_2")).text();
    expect(html).toContain("The link works once and for one person.");
    expect(html).not.toMatch(/\d+ (hours?|days?)/);
  });

  it("puts the owner's words on the page as text, never as markup", () => {
    expect(INVITE_SCRIPT).toContain("n.textContent=text");
    expect(INVITE_SCRIPT).not.toMatch(/innerHTML|outerHTML|insertAdjacentHTML|document\.write|createContextualFragment|eval\(|new Function/);
  });

  it("says one clear line for a spent invite and keeps the incomplete line for a 404 or a failed decrypt", () => {
    expect(INVITE_SCRIPT).toContain("This invite has expired. Ask for a new one.");
    expect(INVITE_SCRIPT).toContain("This invite was already used. Ask for a new one.");
    expect(INVITE_SCRIPT).toContain("This invite was cancelled. Ask for a new one.");
    expect(INVITE_SCRIPT).toContain('r.status===404){stop("bad")');
    expect(INVITE_SCRIPT).toContain('function(){stop("bad");}');
    // A network error leaves the generic page working.
    expect(INVITE_SCRIPT).toContain(".catch(function(){});");
  });

  it("decrypts a sealed preview the way the contract says (known answer)", async () => {
    const decrypt = new Function(`${DECRYPT_SRC}; return decrypt;`)() as (
      t: string,
      c: string,
      i: string,
      p: { nonce: string; ct: string },
    ) => Promise<unknown>;
    const [token, c, i] = ["tok_ABCDEFGH12345678", "cmp_abc-1", "inv_XYZ_2"];
    const plain = { v: 1, ownerName: "Ben", computerName: "Mac", expiresAt: 1, items: [{ kind: "agent", name: "Scout", level: "ask", line: "Finds things" }] };
    const e = new TextEncoder();
    const ikm = await crypto.subtle.importKey("raw", e.encode(token), "HKDF", false, ["deriveKey"]);
    const key = await crypto.subtle.deriveKey(
      { name: "HKDF", hash: "SHA-256", salt: e.encode(i), info: e.encode("kith invite preview v1") },
      ikm,
      { name: "AES-GCM", length: 256 },
      false,
      ["encrypt"],
    );
    const iv = new Uint8Array(12).fill(7);
    const ct = new Uint8Array(await crypto.subtle.encrypt({ name: "AES-GCM", iv, additionalData: e.encode(`${c}/${i}`) }, key, e.encode(JSON.stringify(plain))));
    const b64 = (u: Uint8Array) => btoa(String.fromCharCode(...u));
    const sealed = { nonce: b64(iv), ct: b64(ct) };
    expect(await decrypt(token, c, i, sealed)).toEqual(plain);
    // Another token, another invite or another computer cannot open it.
    await expect(decrypt("tok_ABCDEFGH1234567X", c, i, sealed)).rejects.toThrow();
    await expect(decrypt(token, c, "inv_other", sealed)).rejects.toThrow();
    await expect(decrypt(token, "cmp_other", i, sealed)).rejects.toThrow();
  });

  it("never sees a token: the fragment is not sent, and a query token is not echoed", async () => {
    const html = await (await get("/i/cmp_1/inv_1?t=SECRETSECRET")).text();
    expect(html).not.toContain("SECRETSECRET");
  });

  it("refuses odd ids and unknown paths", async () => {
    for (const p of ["/i/cmp<1/inv_1", "/i/cmp_1/inv%22x", `/i/${"a".repeat(65)}/inv_1`, "/i/cmp_1", "/i/cmp_1/inv_1/extra", "/i"]) {
      expect((await get(p)).status, p).toBeGreaterThanOrEqual(400);
    }
    expect((await get("/nope")).status).toBe(404);
  });

  it("answers a cut-off link with the HTML page, never the JSON error", async () => {
    for (const p of ["/i/zq8x7r2kw9", "/i/cmp_1/", "/i/cmp_1/inv_1/extra", "/i/cmp<1/inv_1"]) {
      const res = await get(p);
      expect(res.status, p).toBe(404);
      expect(res.headers.get("content-type"), p).toBe("text/html; charset=utf-8");
      expect(res.headers.get("content-security-policy"), p).toContain("frame-ancestors 'none'");
      expect(await res.text(), p).toContain("This invite link is incomplete. Ask for a new one.");
    }
  });
});

describe("GET /p/:code for an unknown code", () => {
  it("says to ask for a new one, with no pronoun", async () => {
    const res = await get("/p/zz");
    expect(res.status).toBe(404);
    const html = await res.text();
    expect(html).toContain("It may have been reset. Ask for a new one.");
    expect(html).not.toMatch(/\b(them|they|their|he|she|his|her)\b/i);
  });
});

describe("apple-app-site-association", () => {
  it("is JSON at the well-known path with no redirect, covering /i/* and /p/* for prod and dev", async () => {
    const res = await env.ASSETS.fetch(`${ORIGIN}/.well-known/apple-app-site-association`, { redirect: "manual" });
    expect(res.status).toBe(200);
    expect(res.headers.get("content-type")).toContain("application/json");
    const j = (await res.json()) as { applinks: { details: { appIDs: string[]; components: { "/": string }[] }[] } };
    const d = j.applinks.details[0]!;
    expect(d.appIDs).toEqual(["T6DWQUSF55.com.yingkailiao.kith.ios", "T6DWQUSF55.com.yingkailiao.kith.ios.dev"]);
    expect(d.components.map((c) => c["/"])).toEqual(["/i/*", "/p/*"]);
  });
});
