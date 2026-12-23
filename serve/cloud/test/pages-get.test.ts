// What the link pages' own scripts do per device: "Get Kith", the iPhone rule and "Continue in browser". The script
// runs here against a fake document.

import { SELF } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { downloadPage, DOWNLOAD_SCRIPT } from "../src/routes/download";
import { CONTACT_SCRIPT, GET_KITH_URL, INVITE_SCRIPT, IOS_INVITE_ONLY, invitePage, iosUrl } from "../src/routes/pages";
import type { Ctx } from "../src/routes/common";
import { env, ORIGIN } from "./helpers";

const WEB = "https://web.test";
const TF = "https://testflight.apple.com/join/abcd1234";
const DEVICES = {
  iphone: { userAgent: "Mozilla/5.0 (iPhone; CPU iPhone OS 26_0 like Mac OS X)", maxTouchPoints: 5 },
  ipad: { userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)", maxTouchPoints: 5 },
  mac: { userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)", maxTouchPoints: 0 },
  windows: { userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64)", maxTouchPoints: 0 },
  android: { userAgent: "Mozilla/5.0 (Linux; Android 16; Pixel)", maxTouchPoints: 5 },
};

interface El {
  hidden: boolean;
  textContent: string;
  href?: string;
  onclick?: () => void;
}

/** Runs a page's script on the elements and data attributes of its own HTML; the preview answers `state`. */
async function run(script: string, html: string, device: keyof typeof DEVICES, hash = "", state = "live") {
  const els = new Map<string, El>();
  for (const [tag, id] of html.matchAll(/<\w+[^>]*?\sid="([^"]+)"[^>]*>/g)) els.set(id!, { hidden: /\shidden[\s>]/.test(tag), textContent: "" });
  const body = /<body([^>]*)>/.exec(html)?.[1] ?? "";
  const dataset = Object.fromEntries([...body.matchAll(/data-([a-z]+)="([^"]*)"/g)].map((m) => [m[1], m[2]]));
  const copied: string[] = [];
  const location = { href: `${WEB}/i/cmp_1/inv_1${hash}`, hash };
  const navigator = { ...DEVICES[device], clipboard: { writeText: async (s: string) => void copied.push(s) } };
  const fetch = async () => ({ status: 200, ok: true, json: async () => ({ state }) });
  const document = { body: { dataset }, getElementById: (id: string) => els.get(id) ?? null };
  new Function("document", "location", "navigator", "fetch", script)(document, location, navigator, fetch);
  await new Promise((r) => setTimeout(r, 0));
  const el = (id: string) => els.get(id)!;
  /** Where a tap on "Get Kith" ends up; null when there is nothing to tap. */
  const tap = async () => {
    const get = el("get");
    if (!get.onclick || get.hidden) return null;
    get.onclick();
    await new Promise((r) => setTimeout(r, 0));
    return location.href;
  };
  return { el, copied, tap };
}

const invite = async (vars: Record<string, string> = {}, origin = WEB) => {
  const url = new URL(`${origin}/i/cmp_1/inv_1`);
  return (await invitePage({ env: { ...env, ...vars }, url } as unknown as Ctx, ["cmp_1", "inv_1"])).text();
};
const TOKEN = "#t=tok_ABCD-1234";

describe("Continue in browser", () => {
  it("is the web join with the ids and the token in the fragment, built on the page only", async () => {
    const html = await invite();
    expect(html).toContain('<a id="web" class="alt" hidden>Continue in browser</a>');
    expect(html).not.toContain("tok_ABCD");
    const p = await run(INVITE_SCRIPT, html, "iphone", TOKEN);
    expect(p.el("web").href).toBe("/join#c=cmp_1&i=inv_1&t=tok_ABCD-1234");
    expect([p.el("web").hidden, p.el("ok").hidden]).toEqual([false, false]);
  });

  it("is hidden for an expired, used, cancelled or incomplete invite", async () => {
    const html = await invite();
    // The link sits inside #ok, which every bad state hides.
    expect(html).toMatch(/<div id="ok" hidden>(?:(?!<\/div>)[\s\S])*id="web"/);
    for (const state of ["expired", "used", "cancelled"]) {
      expect((await run(INVITE_SCRIPT, html, "iphone", TOKEN, state)).el("ok").hidden, state).toBe(true);
    }
    const bad = await run(INVITE_SCRIPT, html, "iphone", "#t=x");
    expect([bad.el("ok").hidden, bad.el("web").hidden]).toEqual([true, true]);
  });

  it("is absent on a cloud that serves no web client", async () => {
    const html = await invite({}, "https://api.other.test");
    expect(html).not.toContain("Continue in browser");
    // The script copes with the missing link.
    expect((await run(INVITE_SCRIPT, html, "mac", TOKEN)).el("ok").hidden).toBe(false);
  });
});

describe("Get Kith", () => {
  it("takes only Apple's two stores as the iPhone address", () => {
    const of = (v?: string) => iosUrl({ ...env, KITH_IOS_URL: v });
    expect(of(` ${TF} `)).toBe(TF);
    expect(of("https://apps.apple.com/app/id1")).toBe("https://apps.apple.com/app/id1");
    for (const v of [undefined, "", "http://testflight.apple.com/x", "https://testflight.apple.com.evil.test/x", "https://kith.app/", "javascript:alert(1)"]) {
      expect(of(v), String(v)).toBeNull();
    }
  });

  it("gives an iPhone or iPad the set address, or words and no button", async () => {
    for (const device of ["iphone", "ipad"] as const) {
      const none = await run(INVITE_SCRIPT, await invite(), device, TOKEN);
      expect([none.el("get").hidden, none.el("again").hidden, none.el("invited").hidden]).toEqual([true, true, false]);
      expect(await none.tap()).toBeNull();
      const some = await run(INVITE_SCRIPT, await invite({ KITH_IOS_URL: TF }), device, TOKEN);
      expect(some.el("invited").hidden).toBe(true);
      expect(await some.tap()).toBe(TF);
      expect(some.copied).toEqual([`${WEB}/i/cmp_1/inv_1${TOKEN}`]);
    }
  });

  it("gives a Mac the disk image and other systems the download page", async () => {
    const html = await invite({ KITH_IOS_URL: TF });
    expect(await (await run(INVITE_SCRIPT, html, "mac", TOKEN)).tap()).toBe(GET_KITH_URL);
    for (const device of ["windows", "android"] as const) {
      expect(await (await run(INVITE_SCRIPT, html, device, TOKEN)).tap(), device).toBe("/download");
    }
  });

  it("follows the same rule on /p/", async () => {
    const html = `<body data-store="${GET_KITH_URL}" data-code="abc"><a id="open"></a><button id="get"></button><p id="again"></p><p id="invited" hidden></p>`;
    const phone = await run(CONTACT_SCRIPT, html, "iphone");
    expect([phone.el("get").hidden, phone.el("invited").hidden]).toEqual([true, false]);
    expect(await (await run(CONTACT_SCRIPT, html, "mac")).tap()).toBe(GET_KITH_URL);
  });
});

describe("GET /download on an iPhone", () => {
  it("shows the store button when set, the words when not, never the Mac's", async () => {
    const unset = await (await SELF.fetch(`${ORIGIN}/download`)).text();
    const set = await (await downloadPage({ env: { ...env, KITH_IOS_URL: TF } } as unknown as Ctx)).text();
    expect(unset).toContain(IOS_INVITE_ONLY);
    expect(unset).not.toContain(TF);
    expect(set).toContain(`<a class="btn" href="${TF}">Get Kith</a>`);
    expect(set).not.toContain(IOS_INVITE_ONLY);
    for (const [device, shown] of [["iphone", "main-ios"], ["ipad", "main-ios"], ["mac", "main-mac"]] as const) {
      const p = await run(DOWNLOAD_SCRIPT, unset, device);
      expect(["main-ios", "main-mac", "main-linux"].filter((id) => !p.el(id).hidden), device).toEqual([shown]);
    }
    expect((await run(DOWNLOAD_SCRIPT, unset, "windows")).el("unavailable").hidden).toBe(false);
  });
});
