// The open-in-Kith page behind https://kithbot.app/i/<computerId>/<inviteId>#t=<token>.
// The token rides in the URL fragment, which the browser never sends: this route only ever sees the two ids.
// And the add-by-code page behind https://kithbot.app/p/<code>: the code's owner's name and face, nothing else of theirs.

import type { Env } from "../index";
import type { Ctx } from "../api";
import { webOrigins } from "../auth";
import { inviteStateOf } from "./invites";

const ID = /^[A-Za-z0-9_-]{1,64}$/;

/** Where "Get Kith" goes on a Mac. An iPhone or iPad goes to iosUrl (an invite page: its invite's link first); anything else to /download, never to a disk image. */
export const GET_KITH_URL = "https://github.com/Ying-Kai-Liao/kith/releases/latest/download/kith-macos.dmg";

/** Only Apple's two store hosts; anything else, and unset, is null. */
const appleStore = (v: string | undefined): string | null => {
  const t = v?.trim() ?? "";
  return /^https:\/\/(testflight|apps)\.apple\.com\//.test(t) ? t : null;
};

/** The one iPhone download address: the KITH_IOS_URL variable (wrangler.toml), a public store page. Anything else, and
 *  unset, is null, and the pages then say IOS_INVITE_ONLY instead of showing a button that can't help. */
export function iosUrl(env: Env): string | null {
  return appleStore(env.KITH_IOS_URL);
}

/** The TestFlight address that only /i/ invite pages show, and only while that invite is live: the KITH_IOS_INVITE_URL
 *  secret. It is never a var, because vars are in this public repo. */
export function iosInviteUrl(env: Env): string | null {
  return appleStore(env.KITH_IOS_INVITE_URL);
}

export const IOS_INVITE_ONLY = "Kith for iPhone is by invitation. Ask the person who invited you to add you.";

/** "ios", "mac", "linux" or "" (anything else). An iPad is "ios" too (the app runs on it), also the one that calls
 *  itself a Mac and has a touch screen. Run by the pages' scripts, so one text decides everywhere. */
export const DEVICE_SRC = `function device(n){
var p=n.userAgent||"";
if(/iPhone|iPad|iPod/i.test(p))return "ios";
if(/Android/i.test(p))return "";
if(/Mac/i.test(p))return n.maxTouchPoints>1?"ios":"mac";
return /Linux|X11/i.test(p)?"linux":"";
}`;

/** "Get Kith" on /i/ and /p/. It copies this very link before it leaves, so the app finds it on the pasteboard after
 *  the install. */
const GET_SRC = `function getKith(d,$){
var k=device(navigator);
var store=k==="ios"?d.ios:k==="mac"?d.store:"/download";
if(!store){$("get").hidden=true;$("again").hidden=true;$("invited").hidden=false;return;}
$("get").onclick=function(){
var go=function(){location.href=store;};
try{navigator.clipboard.writeText(location.href).then(go,go);}catch(e){go();}
};
}`;

/** Opens the sealed preview (contract InviteSealed): HKDF-SHA256 of the token (salt = inviteId) into an AES-256-GCM key,
 *  AAD "<computerId>/<inviteId>". Its own constant so the tests can run exactly the text the page runs. */
export const DECRYPT_SRC = `function decrypt(t,c,i,p){
var e=new TextEncoder(),s=crypto.subtle;
var b=function(x){return Uint8Array.from(atob(x),function(y){return y.charCodeAt(0);});};
return Promise.resolve().then(function(){return s.importKey("raw",e.encode(t),"HKDF",false,["deriveKey"]);}).then(function(k){
return s.deriveKey({name:"HKDF",hash:"SHA-256",salt:e.encode(i),info:e.encode("kith invite preview v1")},k,{name:"AES-GCM",length:256},false,["decrypt"]);
}).then(function(k){
return s.decrypt({name:"AES-GCM",iv:b(p.nonce),additionalData:e.encode(c+"/"+i)},k,b(p.ct));
}).then(function(x){return JSON.parse(new TextDecoder().decode(x));});
}`;

/** The footer line, from the invite's own sealed expiresAt (ms epoch) and never a number of our own: the host sets the
 *  lifetime per kind of invite. Same wording rule as the Mac's InviteSheet inviteLife. No usable expiry: no duration. */
export const LIFE_SRC = `function life(x,now){
var tail=" Keep it to yourself until you have used it.";
if(typeof x!=="number"||!isFinite(x)||x<=now)return "The link works once and for one person."+tail;
var h=Math.max(1,Math.round((x-now)/3600000));
var span=h>=48?Math.round(h/24)+" days":h+(h===1?" hour":" hours");
return "The link works once, for "+span+", and for one person."+tail;
}`;

/** Static, so one CSP hash covers it; the ids and store URL reach it as data attributes, never interpolated into code.
 *  It never leaves the page by itself: kith:// opens only from the "Open in Kith" tap, because Safari shows an error
 *  for it when the app is not installed. The token stays in the fragment: no request, cookie or log has it. The one
 *  request it makes (the preview) carries the two ids only; the owner's words reach the page by textContent alone. */
export const INVITE_SCRIPT = `(function(){
${DECRYPT_SRC}
${LIFE_SRC}
${DEVICE_SRC}
${GET_SRC}
var d=document.body.dataset;
var $=function(id){return document.getElementById(id);};
var t=new URLSearchParams(location.hash.slice(1)).get("t");
if(!t||!/^[A-Za-z0-9_-]{8,512}$/.test(t)){$("bad").hidden=false;return;}
$("open").href="kith://invite?c="+encodeURIComponent(d.c)+"&i="+encodeURIComponent(d.i)+"&t="+encodeURIComponent(t);
getKith(d,$);
// Only a cloud that serves the web client renders the link. The token goes back into a fragment, so no request has it.
var web=$("web");
if(web){web.href="/join#c="+encodeURIComponent(d.c)+"&i="+encodeURIComponent(d.i)+"&t="+encodeURIComponent(t);web.hidden=false;}
$("ok").hidden=false;
var stop=function(id,text){
if(text)$(id).textContent=text;
$("ok").hidden=true;$("intro").hidden=true;$("fine").hidden=true;$(id).hidden=false;
};
var el=function(tag,cls,text){
var n=document.createElement(tag);
n.className=cls;
n.textContent=text;
return n;
};
var tags={ask:"Can ask",work:"Can work"};
var fill=function(v){
var owner=v.ownerName;
if(typeof owner!=="string"||!owner||!Array.isArray(v.items))throw new Error("shape");
var list=document.createDocumentFragment();
v.items.forEach(function(it){
if(typeof it.name!=="string"||typeof it.line!=="string")throw new Error("shape");
var row=el("li","item","");
var top=el("div","top","");
top.appendChild(el("span","name",it.name));
top.appendChild(el("span","tag",it.kind==="group"?"Group":tags[it.level]||""));
row.appendChild(top);
row.appendChild(el("p","line",it.line));
list.appendChild(row);
});
if(typeof v.note==="string"&&v.note)$("lead").appendChild(el("p","quote",v.note));
$("title").textContent=owner+" invited you";
$("intro").hidden=true;
$("items").appendChild(list);
$("trust").textContent="Your chats with these agents are kept on "+owner+"'s Mac. Only join if you know "+owner+".";
$("trust").hidden=false;
$("fine").textContent=life(v.expiresAt,Date.now());
};
fetch("/v1/invites/"+encodeURIComponent(d.c)+"/"+encodeURIComponent(d.i)+"/preview",{credentials:"omit",cache:"no-store",referrerPolicy:"no-referrer"}).then(function(r){
if(r.status===404){stop("bad");return null;}
return r.ok?r.json():null;
}).then(function(a){
if(!a)return;
if(a.state==="expired"||a.state==="used"||a.state==="cancelled"){
stop("gone",{expired:"This invite has expired. Ask for a new one.",used:"This invite was already used. Ask for a new one.",cancelled:"This invite was cancelled. Ask for a new one."}[a.state]);
return;
}
if(!a.preview)return;
return decrypt(t,d.c,d.i,a.preview).then(fill,function(){stop("bad");});
}).catch(function(){});
})();`;

const escapeHtml = (s: string) =>
  s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);

// The site's own type, mark and colours (routes/site.ts), copied here so this page stays on its own tight CSP.
const STYLE = `
@font-face{font-family:Inter;font-style:normal;font-weight:400 600;font-display:swap;src:url(/fonts/inter-latin.woff2) format("woff2")}
@font-face{font-family:Nunito;font-style:normal;font-weight:800;font-display:swap;src:url(/fonts/nunito-800-latin.woff2) format("woff2")}
:root{--bg:#FFFFFF;--fg:#14161B;--muted:#5F6472;--soft:#4B5160;--line:#E6E7EE;--btn:#14161B;--btn-fg:#FFFFFF;--focus:#6A45F2;--sky:url(/img/sky-day.jpg);
  --display:Nunito,"SF Pro Rounded",ui-rounded,system-ui,sans-serif;--body:Inter,system-ui,-apple-system,"Segoe UI",sans-serif;color-scheme:light}
@media (prefers-color-scheme:dark){:root{--bg:#14161B;--fg:#F2F3F7;--muted:#A3A8B6;--soft:#C3C7D2;--line:#2A2D36;--btn:#F2F3F7;--btn-fg:#14161B;--focus:#B49CFF;
  --sky:url(/img/sky-night.jpg);color-scheme:dark}}
*{box-sizing:border-box}
[hidden]{display:none!important}
body{margin:0;min-height:100vh;min-height:100dvh;display:flex;align-items:center;justify-content:center;position:relative;
  background:var(--bg);color:var(--fg);font:400 16px/1.6 var(--body);-webkit-font-smoothing:antialiased;padding:24px 20px}
.sky{position:absolute;inset:0 0 auto 0;height:300px;background:var(--sky) top center/cover no-repeat;pointer-events:none}
.sky::after{content:"";position:absolute;inset:0;background:linear-gradient(transparent 10%,var(--bg))}
main{position:relative;max-width:24rem;text-align:center;display:flex;flex-direction:column;align-items:center;gap:16px}
.brand{display:flex;align-items:center;gap:8px;font:800 24px/1 var(--display);letter-spacing:-.03em;margin-bottom:12px}
.brand img{width:32px;height:32px}
h1{margin:0;font:800 clamp(30px,8vw,38px)/1.1 var(--display);letter-spacing:-.035em;text-wrap:balance}
p{margin:0;color:var(--soft);text-wrap:pretty}
#ok{display:flex;flex-direction:column;align-items:center;gap:10px}
a,button{display:inline-flex;align-items:center;justify-content:center;min-height:48px;padding:0 26px;margin-top:6px;border-radius:24px;border:0;cursor:pointer;
  background:var(--btn);color:var(--btn-fg);font:600 16px var(--body);text-decoration:none}
a.alt{background:none;color:var(--soft);min-height:40px;margin-top:0;font-weight:500}
.quiet{font-size:14px;color:var(--muted)}
:focus-visible{outline:2px solid var(--focus);outline-offset:3px}
.lead{display:flex;flex-direction:column;align-items:center;gap:12px}
.quote{background:var(--line);color:var(--fg);border-radius:18px;padding:10px 16px;text-align:left;white-space:pre-wrap;overflow-wrap:anywhere}
.items{list-style:none;margin:0;padding:0;width:100%;display:flex;flex-direction:column;gap:12px;text-align:left}
.item{border:1px solid var(--line);border-radius:16px;padding:12px 16px}
.item .top{display:flex;align-items:center;justify-content:space-between;gap:12px}
.item .name{font-weight:600;overflow-wrap:anywhere}
.item .tag{font-size:13px;color:var(--muted);white-space:nowrap}
.item .line{font-size:14px;color:var(--muted);margin-top:2px}
#trust{font-size:14px;color:var(--muted)}
.fine{font-size:14px;color:var(--muted);border-top:1px solid var(--line);padding-top:16px;margin-top:8px}
`;

const scriptHashes = new Map<string, Promise<string>>();
const hashOf = (src: string) => {
  let h = scriptHashes.get(src);
  if (!h) {
    h = crypto.subtle.digest("SHA-256", new TextEncoder().encode(src)).then((d) => "sha256-" + btoa(String.fromCharCode(...new Uint8Array(d))));
    scriptHashes.set(src, h);
  }
  return h;
};
const hashOfScript = () => hashOf(INVITE_SCRIPT);

/** The addresses "Get Kith" reads, as data attributes on <body>. */
const storeAttrs = (ios: string | null) => `data-store="${escapeHtml(GET_KITH_URL)}"${ios ? ` data-ios="${escapeHtml(ios)}"` : ""}`;

/** The iPhone address an /i/ page shows: the invite's own link while that invite is live, else KITH_IOS_URL. A failed
 *  lookup shows the page without the invite's link, as if it were not live. */
async function invitePhoneUrl(env: Env, computerId: string, inviteId: string): Promise<string | null> {
  const invite = iosInviteUrl(env);
  if (invite) {
    try {
      if ((await inviteStateOf(env, computerId, inviteId, Date.now()))?.state === "live") return invite;
    } catch {
      // The page still loads; it falls back to KITH_IOS_URL below.
    }
  }
  return iosUrl(env);
}
const invitedOnly = `<p id="invited" hidden>${IOS_INVITE_ONLY}</p>`;

export async function invitePage(c: Ctx, [cid, iid]: string[]): Promise<Response> {
  // The route regex already limits these; the check stays so the page never trusts its caller.
  if (!ID.test(cid ?? "") || !ID.test(iid ?? "")) return new Response("Not found", { status: 404 });
  const hash = await hashOfScript();
  const web = webOrigins(c.env).includes(c.url.origin) ? `\n<a id="web" class="alt" hidden>Continue in browser</a>` : "";
  const html = `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="robots" content="noindex"><title>Open in Kith</title><link rel="icon" href="/img/mark.png"><style>${STYLE}</style></head>
<body data-c="${escapeHtml(cid)}" data-i="${escapeHtml(iid)}" ${storeAttrs(await invitePhoneUrl(c.env, cid!, iid!))}><div class="sky" aria-hidden="true"></div><main>
<div class="brand"><img src="/img/mark.png" width="32" height="32" alt="">kith</div>
<h1 id="title">You're invited to Kith</h1>
<div class="lead" id="lead"><p id="intro">Someone invited you to talk to an agent. An agent is a helper that runs on a Mac, and Kith is the app where you talk to it.</p></div>
<ul id="items" class="items"></ul>
<p id="trust" hidden></p>
<div id="ok" hidden>
<button id="get" type="button">Get Kith</button>
<p id="again" class="quiet">Then tap the link in Messages again</p>
${invitedOnly}
<a id="open" class="alt">Open in Kith</a>${web}
</div>
<p id="bad" hidden>This invite link is incomplete. Ask for a new one.</p>
<p id="gone" hidden></p>
<noscript><p>Open this link in a browser with JavaScript on.</p></noscript>
<p id="fine" class="fine">The link works once and for one person. Keep it to yourself until you have used it.</p>
</main><script>${INVITE_SCRIPT}</script></body></html>`;
  return new Response(html, {
    headers: {
      "Content-Type": "text/html; charset=utf-8",
      "Cache-Control": "no-store",
      "Referrer-Policy": "no-referrer",
      "X-Content-Type-Options": "nosniff",
      "Content-Security-Policy": `default-src 'none'; script-src '${hash}'; style-src 'unsafe-inline'; img-src 'self'; font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`,
    },
  });
}

/** The page for an /i/ link that was cut off or has extra parts. Static, so no script and no CSP hash. */
export function incompleteInvitePage(): Response {
  const html = `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="robots" content="noindex"><title>Open in Kith</title><link rel="icon" href="/img/mark.png"><style>${STYLE}</style></head>
<body><div class="sky" aria-hidden="true"></div><main>
<div class="brand"><img src="/img/mark.png" width="32" height="32" alt="">kith</div>
<h1>This link doesn't work</h1>
<p>This invite link is incomplete. Ask for a new one.</p>
</main></body></html>`;
  return new Response(html, {
    status: 404,
    headers: {
      "Content-Type": "text/html; charset=utf-8",
      "Cache-Control": "no-store",
      "Referrer-Policy": "no-referrer",
      "X-Content-Type-Options": "nosniff",
      "Content-Security-Policy": "default-src 'none'; style-src 'unsafe-inline'; img-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
    },
  });
}

// ---- /p/<code>: add someone by their code ----

const CODE = /^[A-Za-z0-9_-]{1,64}$/;

/** Static, so one CSP hash covers it; the code and the store URL reach it as data attributes. Like the invite page it
 *  opens kith:// only from the "Open in Kith" tap, and "Get Kith" copies this very link first, so the app finds the
 *  code on the pasteboard after the install (the /i/ handoff). */
export const CONTACT_SCRIPT = `(function(){
${DEVICE_SRC}
${GET_SRC}
var d=document.body.dataset;
var $=function(id){return document.getElementById(id);};
$("open").href="kith://contact?code="+encodeURIComponent(d.code);
getKith(d,$);
})();`;

const CONTACT_STYLE = `
.face{width:84px;height:84px;border-radius:50%;display:flex;align-items:center;justify-content:center;background:var(--line);color:var(--fg);
  font:800 36px/1 var(--display);margin-bottom:4px}
`;

/** `GET /p/<code>`: the owner's name and an initial for a face, never an email. An unknown or reset code is the same 404 page. */
export async function contactPage(c: Ctx, [code]: string[]): Promise<Response> {
  if (c.env.HOOK_LIMITER) {
    const ip = c.req.headers.get("CF-Connecting-IP") ?? "unknown";
    if (!(await c.env.HOOK_LIMITER.limit({ key: `contact-page|${ip}` })).success) return new Response("Too many requests", { status: 429 });
  }
  const owner = CODE.test(code ?? "")
    ? await c.env.DB.prepare(
        "SELECT a.name FROM contact_codes cc JOIN accounts a ON a.user_id = cc.user_id WHERE cc.code = ? AND a.status = 'active'",
      )
        .bind(code)
        .first<{ name: string | null }>()
    : null;
  const headers = {
    "Content-Type": "text/html; charset=utf-8",
    "Cache-Control": "no-store",
    "Referrer-Policy": "no-referrer",
    "X-Content-Type-Options": "nosniff",
  };
  const head = `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="robots" content="noindex"><title>Add on Kith</title><link rel="icon" href="/img/mark.png"><style>${STYLE}${CONTACT_STYLE}</style></head>`;
  if (!owner) {
    const html = `${head}
<body><div class="sky" aria-hidden="true"></div><main>
<div class="brand"><img src="/img/mark.png" width="32" height="32" alt="">kith</div>
<h1>This link doesn't work</h1>
<p>It may have been reset. Ask for a new one.</p>
</main></body></html>`;
    return new Response(html, { status: 404, headers: { ...headers, "Content-Security-Policy": "default-src 'none'; style-src 'unsafe-inline'; img-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'" } });
  }
  // Never a word that reads as a stranger: an account without a name is still a Kith user with this code.
  const name = owner.name?.trim() || "A Kith user";
  const initial = escapeHtml(Array.from(name)[0]!.toUpperCase());
  const hash = await hashOf(CONTACT_SCRIPT);
  const html = `${head}
<body data-code="${escapeHtml(code!)}" ${storeAttrs(iosUrl(c.env))}><div class="sky" aria-hidden="true"></div><main>
<div class="brand"><img src="/img/mark.png" width="32" height="32" alt="">kith</div>
<div class="face" aria-hidden="true">${initial}</div>
<h1>${escapeHtml(name)}</h1>
<p>wants to be your contact on Kith. Adding someone shares nothing: you choose later what, if anything, to share.</p>
<div id="ok">
<button id="get" type="button">Get Kith</button>
<p id="again" class="quiet">Then tap the link again</p>
${invitedOnly}
<a id="open" class="alt">Open in Kith</a>
</div>
<noscript><p>Open this link in a browser with JavaScript on.</p></noscript>
</main><script>${CONTACT_SCRIPT}</script></body></html>`;
  return new Response(html, {
    headers: {
      ...headers,
      "Content-Security-Policy": `default-src 'none'; script-src '${hash}'; style-src 'unsafe-inline'; img-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`,
    },
  });
}
