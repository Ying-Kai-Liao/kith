// The open-in-Kith page: security headers, a CSP hash that matches the inline script, no secrets, no external loads.

import { SELF } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { GET_KITH_URL, INVITE_SCRIPT } from "../src/routes/pages";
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
    // Exactly the old policy plus the site's own images and fonts.
    expect(res.headers.get("content-security-policy")).toMatch(
      /^default-src 'none'; script-src 'sha256-[A-Za-z0-9+/=]+'; style-src 'unsafe-inline'; img-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'$/,
    );
    const html = await res.text();
    expect(html).toContain('<meta name="robots" content="noindex">');
    expect(html).toContain("<h1>You're invited to Kith</h1>");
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
    expect(INVITE_SCRIPT).toContain('getElementById("open").href="kith://invite?c="');
    expect(INVITE_SCRIPT).toContain("navigator.clipboard.writeText(location.href)");
    // A failed copy still opens the store.
    expect(INVITE_SCRIPT).toContain(".then(go,go)");
    expect(INVITE_SCRIPT).toContain("location.href=d.store");
    // The token is read from the fragment only; nothing sends it anywhere.
    expect(INVITE_SCRIPT).not.toMatch(/fetch|XMLHttpRequest|sendBeacon|cookie|location\.search/);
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
});

describe("apple-app-site-association", () => {
  it("is JSON at the well-known path with no redirect, covering /i/* for prod and dev", async () => {
    const res = await env.ASSETS.fetch(`${ORIGIN}/.well-known/apple-app-site-association`, { redirect: "manual" });
    expect(res.status).toBe(200);
    expect(res.headers.get("content-type")).toContain("application/json");
    const j = (await res.json()) as { applinks: { details: { appIDs: string[]; components: { "/": string }[] }[] } };
    const d = j.applinks.details[0]!;
    expect(d.appIDs).toEqual(["T6DWQUSF55.com.yingkailiao.kith.ios", "T6DWQUSF55.com.yingkailiao.kith.ios.dev"]);
    expect(d.components.map((c) => c["/"])).toEqual(["/i/*"]);
  });
});
